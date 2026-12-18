//! The route path template of `rule:programs/autoload`'s `routePath` key, and
//! the one expansion every tool writes a route's path with
//! (`rule:routing/a-quick-fix-writes-a-derived-path`).
//!
//! A template is written on an `autoload` line, such as
//! `routePath: '/admin/{namespace}/{class:snake}/{params}/{method}'`. It changes
//! no compiled output: the `E0747` quick fix, `nvs code fill-paths` and a
//! rename read it to write the text of a `path`. So `nvs_types` (the quick fix)
//! and `nvs_lsp` (the fill command and the rename) both call [`Template::expand`],
//! and two tools never derive two strings.
//!
//! **The grammar.** A template starts with `/`. Every segment is a literal
//! route segment or exactly one placeholder, never a placeholder inside a
//! literal:
//!
//! | Placeholder | Expands to |
//! |---|---|
//! | `{class}` | the class's short name, a trailing `Controller` removed |
//! | `{namespace}` | the class's namespace segments below the line's prefix, each a segment |
//! | `{method}` | the method's name, nothing for `index` |
//! | `{params}` | one `{name}` per capture parameter, in declaration order |
//!
//! A name placeholder takes an optional transform: `:kebab` (the default),
//! `:snake` and `:lower` (lowercase, no separator). `{params}` takes none. A
//! placeholder that expands to nothing removes the `/` before it. A template
//! that does not place `{params}` gets the captures appended at its end.
//!
//! A literal segment is held to what `rule:routing/path-grammar` asks of a
//! fixed segment: it is not empty and has no brace. That is the whole of the
//! path grammar's check of fixed text, written here because `nvs_hir` cannot
//! call `nvs_types`' path parser, and the expanded path is parsed by it again
//! once a developer accepts it.
//!
//! [`Template::DEFAULT`]'s text, `/{class}/{method}/{params}`, is today's
//! derivation, for a folder whose lines write no `routePath` and for a file
//! reached by `require`.
//!
//! What it spends: one parsed template per line that writes one, while
//! compiling, and nothing at run time.

use std::fmt;

/// How a name placeholder writes its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    /// `AdminUser` as `admin-user`, the default.
    Kebab,
    /// `AdminUser` as `admin_user`.
    Snake,
    /// `AdminUser` as `adminuser`.
    Lower,
}

impl Case {
    /// Each transform's word and its case, in the order completion offers
    /// them.
    pub const ALL: [(&'static str, Self); 3] = [
        ("kebab", Self::Kebab),
        ("snake", Self::Snake),
        ("lower", Self::Lower),
    ];

    /// `name`, a `PascalCase` or `camelCase` identifier, written this way.
    #[must_use]
    pub fn apply(self, name: &str) -> String {
        match self {
            Self::Kebab => separated(name, '-'),
            Self::Snake => separated(name, '_'),
            Self::Lower => name.to_ascii_lowercase(),
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Kebab => "kebab",
            Self::Snake => "snake",
            Self::Lower => "lower",
        }
    }
}

/// `PascalCase` or `camelCase` as kebab-case: `AdminUser` is `admin-user`,
/// and `listPending` is `list-pending`.
#[must_use]
pub fn kebab(name: &str) -> String {
    Case::Kebab.apply(name)
}

/// `name` lowercased, with `sep` before each uppercase letter but the first.
fn separated(name: &str, sep: char) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push(sep);
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// One segment of a [`Template`].
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Literal(String),
    Class(Case),
    Namespace(Case),
    Method(Case),
    Params,
}

/// A parsed `routePath` template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    parts: Vec<Part>,
}

/// What a template is expanded for: one method of one class.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    /// The class's short name, such as `UserController`.
    pub class: &'a str,
    /// The class's namespace segments below the prefix of the line that wrote
    /// the template. Empty for a file with no such line.
    pub namespace: &'a [&'a str],
    /// The method's name, such as `listPending`.
    pub method: &'a str,
    /// The name of each capture parameter, in declaration order, without `$`.
    pub params: &'a [&'a str],
}

/// Why a template text does not parse, and the closest text that does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// What is wrong, as the end of a sentence about the template.
    pub what: String,
    /// The whole template with every fault repaired.
    pub closest: String,
}

/// The placeholder names, in the order a near miss is matched against and
/// completion offers them.
pub const PLACEHOLDERS: [&str; 4] = ["class", "namespace", "method", "params"];

impl Template {
    /// The template of a folder whose lines write no `routePath`:
    /// `/{class}/{method}/{params}`.
    pub const DEFAULT: &'static str = "/{class}/{method}/{params}";

    /// [`Self::DEFAULT`], parsed.
    #[must_use]
    pub fn default_template() -> Self {
        Self {
            parts: vec![
                Part::Class(Case::Kebab),
                Part::Method(Case::Kebab),
                Part::Params,
            ],
        }
    }

    /// Parses `text`, or says what is wrong with it and the closest template
    /// that parses. The first fault is the one named.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let mut faults: Vec<String> = Vec::new();
        let body = match text.strip_prefix('/') {
            Some(body) => body,
            None => {
                faults.push("does not start with `/`".to_owned());
                text
            }
        };
        let mut parts = Vec::new();
        let mut repaired: Vec<String> = Vec::new();
        let segments: Vec<&str> = if body.is_empty() {
            Vec::new()
        } else {
            body.split('/').collect()
        };
        for segment in segments {
            let part = match read_segment(segment) {
                Ok(part) => part,
                Err((what, fixed)) => {
                    faults.push(what);
                    match fixed {
                        Some(fixed) => fixed,
                        None => continue,
                    }
                }
            };
            if part == Part::Params && parts.contains(&Part::Params) {
                faults.push("places `{params}` twice".to_owned());
                continue;
            }
            repaired.push(written(&part));
            parts.push(part);
        }
        match faults.into_iter().next() {
            None => Ok(Self { parts }),
            Some(what) => Err(Refusal {
                what,
                closest: format!("/{}", repaired.join("/")),
            }),
        }
    }

    /// The path this template gives the method `names` describes. A
    /// placeholder that gives nothing takes its `/` with it, the captures go
    /// at the end when no `{params}` places them, and a template that gives
    /// nothing at all gives `/`.
    #[must_use]
    pub fn expand(&self, names: &Names<'_>) -> String {
        let mut path = String::new();
        let mut push = |segment: &str| {
            path.push('/');
            path.push_str(segment);
        };
        let params = |push: &mut dyn FnMut(&str)| {
            for param in names.params {
                push(&format!("{{{param}}}"));
            }
        };
        for part in &self.parts {
            match part {
                Part::Literal(text) => push(text),
                Part::Class(case) => {
                    let short = names
                        .class
                        .strip_suffix("Controller")
                        .unwrap_or(names.class);
                    if !short.is_empty() {
                        push(&case.apply(short));
                    }
                }
                Part::Namespace(case) => {
                    for segment in names.namespace {
                        push(&case.apply(segment));
                    }
                }
                Part::Method(case) => {
                    if names.method != "index" {
                        push(&case.apply(names.method));
                    }
                }
                Part::Params => params(&mut push),
            }
        }
        if !self.parts.contains(&Part::Params) {
            params(&mut push);
        }
        if path.is_empty() {
            path.push('/');
        }
        path
    }
}

/// The template the way it is written with every transform that is not the
/// default, as `nvs check --autoload-map` prints it.
impl fmt::Display for Template {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.parts.is_empty() {
            return f.write_str("/");
        }
        for part in &self.parts {
            write!(f, "/{}", written(part))?;
        }
        Ok(())
    }
}

/// One part written as a segment.
fn written(part: &Part) -> String {
    let named = |name: &str, case: Case| match case {
        Case::Kebab => format!("{{{name}}}"),
        _ => format!("{{{name}:{}}}", case.word()),
    };
    match part {
        Part::Literal(text) => text.clone(),
        Part::Class(case) => named("class", *case),
        Part::Namespace(case) => named("namespace", *case),
        Part::Method(case) => named("method", *case),
        Part::Params => "{params}".to_owned(),
    }
}

/// One segment as a part, or what is wrong with it and the part that
/// replaces it, `None` where the segment is deleted.
fn read_segment(segment: &str) -> Result<Part, (String, Option<Part>)> {
    if segment.is_empty() {
        return Err(("has an empty segment, `//`".to_owned(), None));
    }
    let has_brace = segment.contains(['{', '}']);
    if !has_brace {
        return Ok(Part::Literal(segment.to_owned()));
    }
    let Some(inner) = segment
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .filter(|inner| !inner.contains(['{', '}']))
    else {
        // A placeholder inside a literal: keep the placeholder alone.
        let inner: String = segment
            .split_once('{')
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(inner, _)| inner.to_owned())
            .unwrap_or_default();
        let fixed = read_segment(&format!("{{{inner}}}")).ok();
        return Err((
            format!("has the segment `{segment}`, which is not a literal or one placeholder"),
            fixed,
        ));
    };
    let (name, transform) = match inner.split_once(':') {
        Some((name, transform)) => (name, Some(transform)),
        None => (inner, None),
    };
    let known = PLACEHOLDERS.contains(&name);
    let closest_name = if known {
        name
    } else {
        closest(name, PLACEHOLDERS.iter().copied())
    };
    let case = match transform {
        None => Ok(Case::Kebab),
        Some(word) => Case::ALL
            .iter()
            .find(|(known, _)| *known == word)
            .map(|(_, case)| *case)
            .ok_or_else(|| closest(word, Case::ALL.iter().map(|(word, _)| *word))),
    };
    let part = |case: Case| match closest_name {
        "class" => Part::Class(case),
        "namespace" => Part::Namespace(case),
        "method" => Part::Method(case),
        _ => Part::Params,
    };
    if !known {
        return Err((
            format!(
                "has the placeholder `{{{name}}}`, which is not one of `{{class}}`, `{{namespace}}`, `{{method}}` and `{{params}}`"
            ),
            Some(part(case.unwrap_or(Case::Kebab))),
        ));
    }
    if name == "params" {
        return match transform {
            None => Ok(Part::Params),
            Some(_) => Err((
                format!("writes `{segment}`, and `{{params}}` takes no transform"),
                Some(Part::Params),
            )),
        };
    }
    match case {
        Ok(case) => Ok(part(case)),
        Err(near) => {
            let word = transform.unwrap_or_default();
            let fixed = Case::ALL
                .iter()
                .find(|(known, _)| *known == near)
                .map_or(Case::Kebab, |(_, case)| *case);
            Err((
                format!(
                    "writes the transform `:{word}`, which is not one of `:kebab`, `:snake` and `:lower`"
                ),
                Some(part(fixed)),
            ))
        }
    }
}

/// The candidate nearest to `word`.
fn closest<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> &'a str {
    candidates
        .min_by_key(|known| crate::members::edit_distance(word, known))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names<'a>(
        class: &'a str,
        namespace: &'a [&'a str],
        method: &'a str,
        params: &'a [&'a str],
    ) -> Names<'a> {
        Names {
            class,
            namespace,
            method,
            params,
        }
    }

    fn expand(template: &str, names: &Names<'_>) -> String {
        Template::parse(template)
            .unwrap_or_else(|refusal| panic!("{template}: {refusal:?}"))
            .expand(names)
    }

    /// The default template gives the path the quick fix has always offered.
    #[test]
    fn the_default_template_derives_todays_path() {
        let default = Template::parse(Template::DEFAULT).expect("the default parses");
        assert_eq!(default, Template::default_template());
        assert_eq!(
            default.expand(&names("UserController", &[], "show", &["id"])),
            "/user/show/{id}"
        );
        assert_eq!(
            default.expand(&names("UserController", &[], "index", &[])),
            "/user"
        );
        assert_eq!(
            default.expand(&names("AdminUserController", &[], "listPending", &[])),
            "/admin-user/list-pending"
        );
        assert_eq!(default.expand(&names("Controller", &[], "index", &[])), "/");
        assert_eq!(default.to_string(), Template::DEFAULT);
    }

    /// Every placeholder expands, under each transform.
    #[test]
    fn every_placeholder_and_transform_expands() {
        let n = names(
            "AdminUserController",
            &["Billing", "OpenItems"],
            "listPending",
            &["id", "page"],
        );
        assert_eq!(
            expand("/admin/{namespace}/{class:snake}/{params}/{method}", &n),
            "/admin/billing/open-items/admin_user/{id}/{page}/list-pending"
        );
        assert_eq!(
            expand("/{namespace:lower}/{class:lower}/{method:snake}", &n),
            "/billing/openitems/adminuser/list_pending/{id}/{page}"
        );
        assert_eq!(
            expand("/{class:kebab}/{method:kebab}/{params}", &n),
            "/admin-user/list-pending/{id}/{page}"
        );
        let parsed = Template::parse("/x/{class:snake}/{method:kebab}").expect("parses");
        assert_eq!(parsed.to_string(), "/x/{class:snake}/{method}");
    }

    /// A placeholder that gives nothing takes the `/` before it with it.
    #[test]
    fn an_empty_placeholder_takes_its_slash_with_it() {
        let n = names("UserController", &[], "index", &[]);
        assert_eq!(
            expand("/admin/{namespace}/{class}/{params}/{method}", &n),
            "/admin/user"
        );
        assert_eq!(
            expand(
                "/{namespace}/{method}",
                &names("Controller", &[], "index", &[])
            ),
            "/"
        );
    }

    /// A template that does not place `{params}` gets the captures at its end.
    #[test]
    fn params_are_appended_when_the_template_does_not_place_them() {
        let n = names("PostController", &[], "edit", &["slug"]);
        assert_eq!(
            expand("/blog/{class}/{method}", &n),
            "/blog/post/edit/{slug}"
        );
        assert_eq!(expand("/", &n), "/{slug}");
        assert_eq!(
            expand("/{params}/{class}/{method}", &n),
            "/{slug}/post/edit"
        );
    }

    /// Each way a template is not whole segments is refused, and names the
    /// closest template that parses.
    #[test]
    fn a_template_that_is_not_whole_segments_is_refused() {
        let cases = [
            ("admin/{class}", "/admin/{class}"),
            ("/admin/u{class}", "/admin/{class}"),
            ("/{class}.json", "/{class}"),
            ("/{klass}/{method}", "/{class}/{method}"),
            ("/{class:snak}", "/{class:snake}"),
            ("/{params:kebab}", "/{params}"),
            ("/{params}/{class}/{params}", "/{params}/{class}"),
            ("/admin//{class}", "/admin/{class}"),
            ("/admin/{class}/", "/admin/{class}"),
        ];
        for (text, closest) in cases {
            let refusal = Template::parse(text).expect_err(text);
            assert_eq!(refusal.closest, closest, "{text}: {refusal:?}");
            assert!(Template::parse(&refusal.closest).is_ok(), "{text}");
        }
    }
}
