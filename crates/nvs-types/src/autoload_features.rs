//! What each key of an `autoload` line's options bag does, in the words an
//! editor and `nvs help` show (`rule:programs/autoload`).
//!
//! [`FEATURE_DOCS`] has one row per [`Feature`], in the order of the rule's
//! table, and [`PATH_DOC`] and [`PREFIX_DOC`] say what the path and `prefix`
//! are. [`ROUTE_PATH_DOC`] says what `routePath` is, and [`PLACEHOLDER_DOCS`]
//! and [`TRANSFORM_DOCS`] what each part of its template writes. Hover, completion inside the bag and signature help on the call read
//! these rows and write no text of their own, like `#[Test]`'s roster in
//! [`crate::testing`] and [`crate::derive::ATTRIBUTE_DOCS`].
//!
//! The checks of the bag are `nvs_hir::autoload`'s, because the map needs the
//! features before any type is checked, and `nvs-hir` cannot read this crate.
//! What a feature needs is therefore not written here a second time: a row's
//! [`FeatureDoc::needs`] reads [`Feature::needs_code`], the function the
//! check reads, so the editor and the compiler never disagree on it.
//!
//! What it spends: nothing at run time, and a few hundred bytes of static
//! text in the binary.

use nvs_hir::autoload::Feature;

/// One feature's row: the key and the sentences that say what it adds.
#[derive(Clone, Copy, Debug)]
pub struct FeatureDoc {
    /// The feature the row documents.
    pub feature: Feature,
    /// What the feature adds to each folder the line reaches. Plain text with
    /// code in backticks, as an editor shows it.
    pub adds: &'static str,
}

impl FeatureDoc {
    /// The key the bag writes, such as `routes`.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        self.feature.key()
    }

    /// The feature the folder must also have, from the check's own function.
    #[must_use]
    pub const fn needs(&self) -> Option<Feature> {
        if self.feature.needs_code() {
            Some(Feature::Code)
        } else {
            None
        }
    }

    /// The sentence that says what the feature needs, or `None` when it needs
    /// nothing.
    #[must_use]
    pub fn needs_sentence(&self) -> Option<String> {
        self.needs().map(|needed| {
            format!(
                "It needs `{}: true` for the same folder. This line or another `autoload` line \
                 can add it.",
                needed.key()
            )
        })
    }

    /// The whole text an editor shows for the key: what it adds, then what
    /// it needs.
    #[must_use]
    pub fn text(&self) -> String {
        match self.needs_sentence() {
            Some(needs) => format!("{}\n\n{needs}", self.adds),
            None => self.adds.to_owned(),
        }
    }
}

/// The value every feature takes. `false` does not compile, because a line
/// only adds features.
pub const FEATURE_VALUE: &str = "true";

/// What the first argument of `autoload` is.
pub const PATH_DOC: &str = "The folder to load classes from, relative to this file. A list of \
    folders is searched in the order written. A path with one `*` matches every folder at that \
    place, and the name of each folder is its namespace.";

/// What the `prefix` key is.
pub const PREFIX_DOC: &str = "The namespace of the classes in the folder, such as `'App'`. A \
    path with a `*` puts it in front of the name of each folder. A path without a `*` needs it.";

/// What the `routePath` key is.
pub const ROUTE_PATH_DOC: &str = "The path the editor writes for a `#[Route]` that has no `path`, \
    such as `'/admin/{class}/{method}/{params}'`. It does not change the paths your program \
    serves.\n\nIt needs `routes: true` for the same folder. A file takes the `routePath` of the \
    deepest folder that has one. Without one, the path is `/{class}/{method}/{params}`.";

/// One placeholder of a `routePath` template, or one transform after its
/// `:`, and what it writes.
#[derive(Clone, Copy, Debug)]
pub struct TemplateDoc {
    /// The placeholder's name, such as `class`, or the transform's word,
    /// such as `snake`.
    pub word: &'static str,
    /// What it writes.
    pub writes: &'static str,
}

/// One row per placeholder, in [`nvs_hir::route_path::PLACEHOLDERS`]'
/// order.
pub const PLACEHOLDER_DOCS: &[TemplateDoc] = &[
    TemplateDoc {
        word: "class",
        writes: "The class name, without a `Controller` at its end. `AdminUserController` gives \
                 `admin-user`.",
    },
    TemplateDoc {
        word: "namespace",
        writes: "The namespace of the class after the line's `prefix`. Each part of the \
                 namespace is one segment of the path.",
    },
    TemplateDoc {
        word: "method",
        writes: "The method name. A method named `index` gives nothing, and the `/` before it \
                 is removed.",
    },
    TemplateDoc {
        word: "params",
        writes: "One `{name}` for each route parameter, in the order they are declared. A \
                 template without `{params}` gets them at its end.",
    },
];

/// One row per transform, in [`nvs_hir::route_path::Case::ALL`]'s order.
/// `params` takes none.
pub const TRANSFORM_DOCS: &[TemplateDoc] = &[
    TemplateDoc {
        word: "kebab",
        writes: "Joins the words with `-`. `AdminUser` gives `admin-user`. This is the default.",
    },
    TemplateDoc {
        word: "snake",
        writes: "Joins the words with `_`. `AdminUser` gives `admin_user`.",
    },
    TemplateDoc {
        word: "lower",
        writes: "Writes the name in lowercase with no separator. `AdminUser` gives `adminuser`.",
    },
];

/// One row per [`Feature`], in [`Feature::ALL`]'s order.
pub const FEATURE_DOCS: &[FeatureDoc] = &[
    FeatureDoc {
        feature: Feature::Code,
        adds: "Classes in the folder load by their name. Each class is compiled where your code \
               uses it.",
    },
    FeatureDoc {
        feature: Feature::Routes,
        adds: "This program serves the `#[Route]` methods of the classes in the folder.",
    },
    FeatureDoc {
        feature: Feature::Commands,
        adds: "The `#[Command]` methods of the classes in the folder are commands of this \
               program.",
    },
    FeatureDoc {
        feature: Feature::Tests,
        adds: "`nvs test` runs the `#[Test]` methods of the classes in the folder.",
    },
    FeatureDoc {
        feature: Feature::Discoverable,
        adds: "`Core\\Program::classes<T>()` lists the classes in the folder.",
    },
    FeatureDoc {
        feature: Feature::Links,
        adds: "`Core\\Router` can link to the routes of the folder. If the folder has no \
               `routes`, the link goes to the program that serves them.",
    },
];

/// The row of `feature`. The rows are in [`Feature::ALL`]'s order, which is
/// the order the enum declares, and the test below pins it.
#[must_use]
pub const fn feature_doc(feature: Feature) -> &'static FeatureDoc {
    &FEATURE_DOCS[feature as usize]
}

/// The row of the feature a bag's key names, if it names one.
#[must_use]
pub fn doc_of_key(key: &str) -> Option<&'static FeatureDoc> {
    Feature::from_key(key).map(feature_doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every feature has exactly one row, in the rule's order, so no key is
    /// left without a text.
    #[test]
    fn every_feature_has_one_row_in_order() {
        let keys: Vec<&str> = FEATURE_DOCS.iter().map(FeatureDoc::key).collect();
        let all: Vec<&str> = Feature::ALL.into_iter().map(Feature::key).collect();
        assert_eq!(keys, all);
    }

    /// Every placeholder and transform the template parser takes has one
    /// row, in its order, so completion offers exactly what compiles.
    #[test]
    fn every_placeholder_and_transform_has_one_row_in_order() {
        let placeholders: Vec<&str> = PLACEHOLDER_DOCS.iter().map(|doc| doc.word).collect();
        assert_eq!(placeholders, nvs_hir::route_path::PLACEHOLDERS);
        let transforms: Vec<&str> = TRANSFORM_DOCS.iter().map(|doc| doc.word).collect();
        let words: Vec<&str> = nvs_hir::route_path::Case::ALL
            .into_iter()
            .map(|(word, _)| word)
            .collect();
        assert_eq!(transforms, words);
    }
}
