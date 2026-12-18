//! Which package each file of a program is in, and the two refusals that keep a package inside
//! itself: `rule:packaging/a-package-file-stays-under-its-declared-prefix` and
//! `rule:packaging/a-package-cannot-reach-its-host`.
//!
//! **A file is in a package when a directory between it and the entry's directory holds a
//! `package.toml` with a `[package] name`.** The outermost such file below the entry's directory
//! wins, and a manifest with no name ends nothing. So a manifest inside a package's directory,
//! named or not, makes no second package: every file under the package's directory stays under
//! its namespace check, and a manifest below the package's is never read. The walk is over the
//! file's canonical path, so an autoloaded file, a file an `autoload` glob found and a file a
//! `require` loaded are placed by one rule, and nothing has to remember how a file was reached.
//! The walk stops at the entry's directory: a `package.toml` there or above is the application's
//! own, which `nvs_config::grants` reads for `[grants]`. A file with no named manifest between it
//! and the entry's directory is in no package and gets no file check (hand-copied code).
//! `nvs_config::package` reads the manifest.
//!
//! **A package file declares the package's namespace or one below it.** Every `namespace`
//! declaration at the top of the file is compared to the package's name exactly, and a file
//! that declares none is in the global namespace, which no package owns. Either is
//! [`code::E_PACKAGE_NAMESPACE_OUTSIDE`]. Authority is looked up by the enclosing namespace
//! (`rule:security/authority-is-the-enclosing-namespace`), so this is what keeps a package from
//! writing `namespace App;` to hold the application's grants.
//!
//! **A path a package writes stays in the package.** Each `require` edge the walk resolved, and
//! each existing root of an `autoload` declaration written in a package file, is canonicalized
//! and then compared to the package's directory component by component
//! (`rule:security/path-scope-canonicalise-then-prefix`). `..`, an absolute path and a symlink
//! all resolve before the comparison, so each one that leaves the directory is
//! [`code::E_PACKAGE_PATH_ESCAPES`].
//!
//! Cost: one `stat` of `package.toml` per distinct directory between a loaded file and the
//! entry, the directories between a package's and the entry's included, each missing one noted in
//! the `SourceMap` so a server sees a manifest created there. One read of each package's
//! manifest, and of each manifest with no name above it. A program that loads only its entry pays
//! nothing. All of it is compile time; nothing is held per request.

use std::path::{Path, PathBuf};

use nvs_config::package::{self, Package};
use nvs_diagnostics::{Diagnostic, Diagnostics, SourceFile, SourceId, SourceMap, Span, code};
use nvs_hir::autoload::{Feature, Site, SiteKind};
use nvs_hir::{AutoloadMap, Loaded};
use nvs_syntax::ast::{NamespaceDecl, Stmt, StmtKind};
use rustc_hash::FxHashMap;

/// The packages of a program, and which of them each file is in.
#[derive(Clone, Debug, Default)]
pub struct Packages {
    /// Every package a loaded file is in, each once, its directory canonical.
    packages: Vec<Package>,
    /// The index into [`Self::packages`] of each file that is in a package.
    by_file: FxHashMap<SourceId, usize>,
}

impl Packages {
    /// The package `file` is in, or `None` for a file of the application.
    #[must_use]
    pub fn of(&self, file: SourceId) -> Option<&Package> {
        self.by_file.get(&file).map(|&at| &self.packages[at])
    }

    /// Every package a loaded file is in.
    #[must_use]
    pub fn all(&self) -> &[Package] {
        &self.packages
    }
}

/// Places each file of `loaded` in its package, and reports every package file that declares a
/// namespace outside its package and every path a package writes that leaves it.
///
/// `entry` is the program's entry file. A program whose entry has no path on disk has no
/// packages. A relative entry path, as `nvs run main.nvs` writes it, is made absolute first, so
/// its directory is never the empty path.
pub fn check(
    entry: SourceId,
    loaded: &[Loaded],
    autoload: &AutoloadMap,
    map: &mut SourceMap,
    diags: &mut Diagnostics,
) -> Packages {
    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Packages);
    let mut packages = Packages::default();
    if loaded.len() < 2 {
        return packages;
    }
    let Some(stop) = map
        .file(entry)
        .path()
        .and_then(|path| std::path::absolute(path).ok())
        .as_deref()
        .and_then(Path::parent)
        .and_then(nvs_hir::requires::canonicalize)
    else {
        return packages;
    };
    let mut finder = Finder {
        stop,
        dirs: FxHashMap::default(),
    };
    // The entry is never in a package: its directory is where the walk stops.
    for file in loaded.iter().filter(|file| file.id != entry) {
        let Some(dir) = map.file(file.id).path().and_then(Path::parent) else {
            continue;
        };
        let dir = dir.to_path_buf();
        if let Some(at) = finder.package_of(&dir, &mut packages.packages, map, diags) {
            packages.by_file.insert(file.id, at);
        }
    }
    if packages.packages.is_empty() {
        return packages;
    }

    for file in loaded {
        let Some(package) = packages.of(file.id) else {
            continue;
        };
        check_namespaces(&file.stmts, map.file(file.id), package, diags);
        for &(span, target) in &file.requires {
            let Some(path) = map.file(target).path() else {
                continue;
            };
            if !within(package.dir(), path, nvs_hir::requires::canonicalize) {
                diags.report(escapes(span, path, package, "this `require` path"));
            }
        }
    }

    for site in autoload.sites() {
        let Some(base) = nvs_hir::requires::canonicalize(&site.base_dir) else {
            continue;
        };
        // No package's directory is inside another's, so at most one holds the site.
        let Some(package) = packages
            .packages
            .iter()
            .find(|package| base.starts_with(package.dir()))
        else {
            continue;
        };
        for refused in program_features(site, package.name()) {
            diags.report(refused);
        }
        let reached: Vec<(Span, PathBuf)> = match &site.kind {
            SiteKind::Prefix { .. } => site
                .roots()
                .into_iter()
                .filter(|root| root.exists)
                .map(|root| (root.literal, root.dir))
                .collect(),
            SiteKind::Discover { .. } => site.directories(),
            SiteKind::NoPrefix { .. } => Vec::new(),
        };
        for (span, dir) in reached {
            if !within(package.dir(), &dir, nvs_hir::requires::canonicalize) {
                diags.report(escapes(span, &dir, package, "this `autoload` path"));
            }
        }
    }
    packages
}

/// [`code::E_PACKAGE_AUTOLOAD_FEATURE`] for each key of `site`, a line written in the package
/// `package`, that adds a feature only the program's own lines may add (`rule:programs/autoload`).
/// A package offers its classes with `code` and its routes to links with `links`, and the program
/// decides what it serves, runs and lists. A key set to `false` or unknown is reported by
/// `nvs_hir::autoload` already, and is skipped here.
fn program_features(site: &Site, package: &str) -> Vec<Diagnostic> {
    let route_path = site.route_path.as_ref().map(|key| {
        Diagnostic::error(
            code::E_PACKAGE_AUTOLOAD_FEATURE,
            format!("an `autoload` line in the package `{package}` cannot write `routePath`"),
        )
        .with_primary(
            key.span,
            "only the program's own `autoload` line may write this",
        )
        .with_help(
            "delete `routePath`. The program writes the paths of the routes it serves, on its \
             own `autoload` line for the package's folder",
        )
        .with_fix(key.removal, "", "delete `routePath`")
    });
    site.keys
        .iter()
        .filter(|key| key.value)
        .filter_map(|key| Feature::from_key(&key.name).map(|feature| (key, feature)))
        .filter(|(_, feature)| !feature.a_package_may_add())
        .map(|(key, feature)| {
            Diagnostic::error(
                code::E_PACKAGE_AUTOLOAD_FEATURE,
                format!(
                    "an `autoload` line in the package `{package}` cannot add `{}`",
                    feature.key()
                ),
            )
            .with_primary(
                key.span,
                "only the program's own `autoload` line may add this",
            )
            .with_help(format!(
                "delete `{}: true`. A package's line adds `code` and `links`. To use the feature, \
                 write it on an `autoload` line of your program for the package's folder",
                feature.key()
            ))
            .with_fix(key.removal, "", format!("delete `{}: true`", feature.key()))
        })
        .chain(route_path)
        .collect()
}

/// Whether `target` is in `dir` once `canonicalize` has resolved every `..` and symlink in it.
/// `dir` is canonical already. A path that does not resolve is not in it.
///
/// `canonicalize` is a parameter so a test can stand in for a filesystem with a symlink on it.
pub fn within(dir: &Path, target: &Path, canonicalize: impl Fn(&Path) -> Option<PathBuf>) -> bool {
    canonicalize(target).is_some_and(|real| real.starts_with(dir))
}

/// The walk up from a file's directory to the entry's, with each directory's answer kept.
struct Finder {
    /// The entry's canonical directory. A `package.toml` here or above is the application's.
    stop: PathBuf,
    /// Each directory walked, and the package it is in: the one the outermost named manifest
    /// between it and [`Self::stop`] names, if any.
    dirs: FxHashMap<PathBuf, Option<usize>>,
}

impl Finder {
    /// The index in `packages` of the package `dir` is in, read and pushed the first time a
    /// directory of it is walked.
    ///
    /// The walk goes up to [`Self::stop`] or to a directory already answered, noting each
    /// directory that holds a `package.toml`. When no directory above answered with a package,
    /// the noted manifests are read from the outermost inward, and the first that names a
    /// package wins. A manifest with no name is passed over, and one below the winner is never
    /// read, so a manifest inside a package's directory makes no second package.
    fn package_of(
        &mut self,
        dir: &Path,
        packages: &mut Vec<Package>,
        map: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Option<usize> {
        // Innermost first, each with whether it holds a manifest.
        let mut walked: Vec<(PathBuf, bool)> = Vec::new();
        let mut above = None;
        for ancestor in dir.ancestors() {
            if let Some(&known) = self.dirs.get(ancestor) {
                above = known;
                break;
            }
            if self.stop.starts_with(ancestor) {
                break;
            }
            let manifest = ancestor.join(nvs_config::grants::FILE);
            let held = manifest.is_file();
            if !held {
                map.note_missing(&manifest);
            }
            walked.push((ancestor.to_path_buf(), held));
        }
        // How many of `walked`, from the innermost, are at or below the package found here.
        let mut inside = 0;
        let mut found = above;
        if above.is_none() {
            for (at, (folder, held)) in walked.iter().enumerate().rev() {
                if !held {
                    continue;
                }
                match package::read(folder, map) {
                    Ok(Some(read)) => {
                        packages.push(read);
                        found = Some(packages.len() - 1);
                        inside = at + 1;
                        break;
                    }
                    Ok(None) => {}
                    Err(refused) => diags.report(refused),
                }
            }
        } else {
            inside = walked.len();
        }
        for (at, (folder, _)) in walked.into_iter().enumerate() {
            self.dirs
                .insert(folder, if at < inside { found } else { None });
        }
        found
    }
}

/// Reports each `namespace` a package file declares outside `package`, and a file that declares
/// none.
fn check_namespaces(stmts: &[Stmt], src: &SourceFile, package: &Package, diags: &mut Diagnostics) {
    let mut declared = false;
    for stmt in stmts {
        let StmtKind::NamespaceDecl(NamespaceDecl { name, span, .. }) = &stmt.kind else {
            continue;
        };
        declared = true;
        let (at, namespace) = match name {
            Some(name) => {
                let text = src.span_text(name.span).unwrap_or_default();
                (name.span, text.to_owned())
            }
            None => (*span, String::new()),
        };
        if !namespace.is_empty() && package.owns(&namespace) {
            continue;
        }
        diags.report(outside(at, src, &namespace, package));
    }
    if !declared && let Some(first) = stmts.first() {
        diags.report(outside(first.span, src, "", package));
    }
}

/// [`code::E_PACKAGE_NAMESPACE_OUTSIDE`] for `namespace`, empty for the global namespace.
fn outside(at: Span, src: &SourceFile, namespace: &str, package: &Package) -> Diagnostic {
    let file = src
        .path()
        .map_or_else(|| src.name().to_owned(), |path| path.display().to_string());
    let shown = if namespace.is_empty() {
        "the global namespace".to_owned()
    } else {
        format!("the namespace `{namespace}`")
    };
    Diagnostic::error(
        code::E_PACKAGE_NAMESPACE_OUTSIDE,
        format!(
            "`{file}` declares {shown}, outside the package `{}`",
            package.name()
        ),
    )
    .with_primary(at, "this namespace is not the package's")
    .with_note(format!(
        "every file of the package `{name}` declares `namespace {name};` or a namespace below it",
        name = package.name()
    ))
    .with_help(format!(
        "write `namespace {}\\...;` at the top of the file",
        package.name()
    ))
}

/// [`code::E_PACKAGE_PATH_ESCAPES`] for `target`, which `what` at `at` reached.
fn escapes(at: Span, target: &Path, package: &Package, what: &str) -> Diagnostic {
    Diagnostic::error(
        code::E_PACKAGE_PATH_ESCAPES,
        format!(
            "`{}` is outside the package `{}`",
            target.display(),
            package.name()
        ),
    )
    .with_primary(at, format!("{what} leaves the package"))
    .with_note(format!(
        "a package can only load files in its own directory, `{}`",
        package.dir().display()
    ))
    .with_help("change the path, or move the file into the package".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_hir::autoload::Key;

    /// A line written in a package: each key it names set to `true`, one after another.
    fn line(keys: &[&str]) -> Site {
        let file = SourceId::from_raw(0);
        let keys = keys
            .iter()
            .zip(0u32..)
            .map(|(name, at)| Key {
                name: (*name).to_owned(),
                span: Span::new(file, at * 10, at * 10 + 4),
                removal: Span::new(file, at * 10, at * 10 + 6),
                value: true,
            })
            .collect();
        Site {
            base_dir: PathBuf::from("vendor/acme/http"),
            kind: SiteKind::NoPrefix {
                literal: Span::new(file, 0, 1),
            },
            span: Span::new(file, 0, 100),
            keys,
            listed: false,
            route_path: None,
        }
    }

    /// `rule:programs/autoload`: a package's line adds `code` and `links`, and each of the four
    /// features that decide what the program serves, runs and lists is `E0668` at its key.
    // covers: lang:programs/autoload-find-a-class-by-its-namespace
    #[test]
    fn a_package_autoload_line_adds_code_and_links_alone() {
        assert!(program_features(&line(&["code", "links"]), r"Acme\Http").is_empty());

        let refused = program_features(
            &line(&[
                "code",
                "routes",
                "commands",
                "tests",
                "discoverable",
                "links",
            ]),
            r"Acme\Http",
        );
        assert_eq!(refused.len(), 4, "{refused:?}");
        assert!(
            refused
                .iter()
                .all(|d| d.code == Some(code::E_PACKAGE_AUTOLOAD_FEATURE))
        );
        let named: Vec<&str> = ["routes", "commands", "tests", "discoverable"]
            .into_iter()
            .filter(|key| {
                refused.iter().any(|d| {
                    d.message
                        == format!(
                            "an `autoload` line in the package `Acme\\Http` cannot add `{key}`"
                        )
                })
            })
            .collect();
        assert_eq!(named.len(), 4, "{refused:?}");
        let starts: Vec<u32> = refused.iter().map(|d| d.labels[0].span.start).collect();
        assert_eq!(starts, [10, 20, 30, 40]);
    }
}
