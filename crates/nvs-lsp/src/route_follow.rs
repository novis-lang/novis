//! A rename keeps each derived route path in step
//! (`rule:routing/a-quick-fix-writes-a-derived-path`).
//!
//! A class rename, a method rename and a class move change what the file's
//! `routePath` template derives. [`followed`] reads each `#[Route]` of the
//! affected methods off the route table of a program that reads the class's
//! file. A path equal to the expansion under the **old** names and the
//! **old** folder's template is derived, and is rewritten to the expansion
//! under the new names and the new folder's template. Any other path is an
//! override and is left alone. When the rewritten path has another shape than
//! the old one, the same edit adds `#[Core\Route\Moved(from: '<old path>')]`
//! above the method's first `#[Route]`, so the old URL redirects.
//!
//! [`captures_renamed`] is the parameter rename's half: a parameter a path
//! captures is written again in every path and every moved path of its
//! method, derived or not, since the route would not compile otherwise. The
//! shape stays the same, so it adds no moved line.
//!
//! The captures a path is expanded with are the method's parameters the path
//! captures, in declaration order. A derived path captures exactly the
//! parameters the quick fix would place, so the comparison is exact for a
//! derived path and fails for any path whose captures are in another order.
//!
//! # What it spends
//!
//! Nothing at runtime, since it only edits source. A rename of a class or a
//! method with no route reads the index alone. Otherwise each program that
//! reads the class's file is analysed until one has its routes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nvs_diagnostics::{BytePos, canonical_key};
use nvs_hir::QName;
use nvs_hir::autoload::FolderTemplate;
use nvs_hir::route_path::{Names, Template};
use nvs_types::ParamIn;

use crate::document::{Analysed, Documents, analyse_file};
use crate::index::{DeclKind, Site, SymbolIndex};
use crate::rename::Rewrite;

/// What one rename changes about the routes of one class.
pub(crate) struct Follow<'a> {
    /// The class as the index spells it, before the rename.
    pub class: &'a str,
    /// The class's full name after the rename.
    pub new_class: &'a str,
    /// The method renamed, as `(old, new)`, or `None` for a class rename or
    /// move, which keeps every method name.
    pub method: Option<(&'a str, &'a str)>,
    /// The file the class is declared in now.
    pub file: &'a Path,
    /// The file the class is declared in after the rename.
    pub new_file: &'a Path,
}

/// Every edit that keeps the derived paths of `follow` in step, in no order.
pub(crate) fn followed(
    documents: &Documents,
    index: &SymbolIndex,
    follow: &Follow<'_>,
) -> Vec<Rewrite> {
    let handlers: BTreeSet<String> = index
        .declarations_in(follow.file)
        .iter()
        .filter(|declared| declared.kind == DeclKind::Method && !declared.routes.is_empty())
        .filter_map(|declared| {
            let (class, method) = declared.symbol.rsplit_once("::")?;
            let wanted =
                class == follow.class && follow.method.is_none_or(|(old, _)| old == method);
            wanted.then(|| declared.symbol.to_string())
        })
        .collect();
    if handlers.is_empty() {
        return Vec::new();
    }
    let Some(analysed) = with_routes(documents, index, follow.file, &handlers) else {
        return Vec::new();
    };
    let old_class = QName::parse(follow.class);
    let new_class = QName::parse(follow.new_class);
    let old_folder = analysed.autoload.route_path_at(follow.file);
    let new_folder = analysed.autoload.route_path_at(follow.new_file);
    let default = Template::default_template();

    let mut rewrites = Vec::new();
    for handler in &handlers {
        let Some((_, method)) = handler.rsplit_once("::") else {
            continue;
        };
        let new_method = follow.method.map_or(method, |(_, new)| new);
        let params = captured(index, handler, &analysed);
        let params: Vec<&str> = params.iter().map(String::as_str).collect();
        let expand = |folder: &Option<FolderTemplate>, class: &QName, method: &str| {
            let namespace = folder
                .as_ref()
                .map_or_else(Vec::new, |folder| folder.namespace_of(class));
            let names = Names {
                class: class.short_name(),
                namespace: &namespace,
                method,
                params: &params,
            };
            folder
                .as_ref()
                .map_or(&default, |folder| &folder.template)
                .expand(&names)
        };
        let old_path = expand(&old_folder, &old_class, method);
        let new_path = expand(&new_folder, &new_class, new_method);
        if old_path == new_path {
            continue;
        }
        let rows: Vec<_> = analysed
            .exprs
            .routes()
            .rows()
            .iter()
            .filter(|row| row.handler == *handler)
            .collect();
        let Some(first) = rows
            .iter()
            .map(|row| row.span)
            .min_by_key(|span| span.start)
        else {
            continue;
        };
        let file = analysed.map.file(first.file);
        let Some(path) = file.path().map(canonical_key) else {
            continue;
        };
        let text = file.text();
        let mut quote = '"';
        let mut rewritten = false;
        let mut seen: BTreeSet<BytePos> = BTreeSet::new();
        for row in rows.iter().filter(|row| row.path == old_path) {
            let Some((start, end, written)) =
                literal(text, row.span.start, row.span.end, &row.path)
            else {
                continue;
            };
            if !seen.insert(start) {
                continue;
            }
            quote = written;
            rewritten = true;
            rewrites.push(rewrite(&path, start, end, new_path.clone()));
        }
        if !rewritten || shape(&old_path) == shape(&new_path) {
            continue;
        }
        let line_start = text[..first.start as usize]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let indent: String = text[line_start..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let name = if imports_moved(text) {
            "Moved"
        } else {
            "Core\\Route\\Moved"
        };
        let at = pos(line_start);
        rewrites.push(rewrite(
            &path,
            at,
            at,
            format!("{indent}#[{name}(from: {quote}{old_path}{quote})]{newline}"),
        ));
    }
    rewrites
}

/// Every edit that writes the capture `{old}` of `method`'s paths and moved
/// paths as `{new}`, keeping a `?` or a `...` after the name, in no order.
pub(crate) fn captures_renamed(
    documents: &Documents,
    index: &SymbolIndex,
    method: &str,
    old: &str,
    new: &str,
) -> Vec<Rewrite> {
    let Some(declared) = index.declaration(method) else {
        return Vec::new();
    };
    if declared.routes.is_empty() {
        return Vec::new();
    }
    let file = declared.site.path.to_path_buf();
    let handlers = BTreeSet::from([method.to_owned()]);
    let Some(analysed) = with_routes(documents, index, &file, &handlers) else {
        return Vec::new();
    };
    let table = analysed.exprs.routes();
    let written = table
        .rows()
        .iter()
        .filter(|row| row.handler == method)
        .map(|row| (row.span, &row.path))
        .chain(
            table
                .moved()
                .iter()
                .filter(|row| row.handler == method)
                .map(|row| (row.span, &row.from)),
        );
    let mut seen: BTreeSet<(PathBuf, BytePos)> = BTreeSet::new();
    let mut rewrites = Vec::new();
    for (span, path_text) in written {
        let renamed = renamed_capture(path_text, old, new);
        if renamed == *path_text {
            continue;
        }
        let source = analysed.map.file(span.file);
        let Some(path) = source.path().map(canonical_key) else {
            continue;
        };
        let Some((start, end, _)) = literal(source.text(), span.start, span.end, path_text) else {
            continue;
        };
        if seen.insert((path.clone(), start)) {
            rewrites.push(rewrite(&path, start, end, renamed));
        }
    }
    rewrites
}

/// The analysis of the first program reading `file` whose route table has a
/// row for one of `handlers`.
fn with_routes(
    documents: &Documents,
    index: &SymbolIndex,
    file: &Path,
    handlers: &BTreeSet<String>,
) -> Option<Analysed> {
    index.readers(file).into_iter().find_map(|entry| {
        let analysed = analyse_file(documents, &entry, 0)?;
        let has = analysed
            .exprs
            .routes()
            .rows()
            .iter()
            .any(|row| handlers.contains(&row.handler));
        has.then_some(analysed)
    })
}

/// The names of `handler`'s parameters its route paths capture, in
/// declaration order.
fn captured(index: &SymbolIndex, handler: &str, analysed: &Analysed) -> Vec<String> {
    let captures: BTreeSet<&str> = analysed
        .exprs
        .routes()
        .rows()
        .iter()
        .filter(|row| row.handler == handler)
        .flat_map(|row| &row.params)
        .filter(|param| param.source == ParamIn::Path)
        .map(|param| param.name.as_str())
        .collect();
    index
        .declaration(handler)
        .map_or_else(Vec::new, |declared| {
            declared
                .parameters
                .iter()
                .map(|param| param.name.trim_start_matches('$'))
                .filter(|name| captures.contains(name))
                .map(str::to_owned)
                .collect()
        })
}

/// The bytes between the quotes of the string literal that writes `value`
/// inside `start..end` of `text`, and its quote.
fn literal(
    text: &str,
    start: BytePos,
    end: BytePos,
    value: &str,
) -> Option<(BytePos, BytePos, char)> {
    let inside = text.get(start as usize..end as usize)?;
    ['"', '\''].into_iter().find_map(|quote| {
        let at = inside.find(&format!("{quote}{value}{quote}"))?;
        let from = start as usize + at + 1;
        Some((pos(from), pos(from + value.len()), quote))
    })
}

/// `path` with each capture replaced by its form alone, so two paths that
/// differ only in capture names compare equal.
fn shape(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            match segment
                .strip_prefix('{')
                .and_then(|it| it.strip_suffix('}'))
            {
                Some(inner) if inner.ends_with("...") => "{...}".to_owned(),
                Some(inner) if inner.ends_with('?') => "{?}".to_owned(),
                Some(_) => "{}".to_owned(),
                None => segment.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// `path` with the capture `old` named `new`, in each of its three forms.
fn renamed_capture(path: &str, old: &str, new: &str) -> String {
    path.split('/')
        .map(|segment| {
            let Some(inner) = segment
                .strip_prefix('{')
                .and_then(|it| it.strip_suffix('}'))
            else {
                return segment.to_owned();
            };
            let (name, form) = inner
                .strip_suffix("...")
                .map(|name| (name, "..."))
                .or_else(|| inner.strip_suffix('?').map(|name| (name, "?")))
                .unwrap_or((inner, ""));
            if name == old {
                format!("{{{new}{form}}}")
            } else {
                segment.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether the file already imports `Core\Route\Moved` by a `use` line.
fn imports_moved(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .any(|line| line == "use Core\\Route\\Moved;" || line == "use \\Core\\Route\\Moved;")
}

/// A rewrite of `start..end` of the file at `path` to `text`.
fn rewrite(path: &Path, start: BytePos, end: BytePos, text: String) -> Rewrite {
    Rewrite {
        site: Site {
            path: path.into(),
            start,
            end,
        },
        text,
    }
}

/// `at` as a byte position.
fn pos(at: usize) -> BytePos {
    BytePos::try_from(at).unwrap_or(BytePos::MAX)
}
