// SPDX-License-Identifier: MPL-2.0
//! The embedded catalogues and their static checks.

use std::collections::BTreeSet;

use fluent_syntax::ast::Entry;
use fluent_syntax::parser;

use crate::locale::{InstalledLocale, installed};

/// The source catalogue, one file per surface (ADR-0023 §3).
pub(crate) const EN_US: &[(&str, &str)] = &[
    (
        "shell.ftl",
        include_str!("../../../locales/en-US/shell.ftl"),
    ),
    (
        "library.ftl",
        include_str!("../../../locales/en-US/library.ftl"),
    ),
    (
        "settings.ftl",
        include_str!("../../../locales/en-US/settings.ftl"),
    ),
    (
        "dialogs.ftl",
        include_str!("../../../locales/en-US/dialogs.ftl"),
    ),
    (
        "options.ftl",
        include_str!("../../../locales/en-US/options.ftl"),
    ),
    (
        "errors.ftl",
        include_str!("../../../locales/en-US/errors.ftl"),
    ),
    (
        "living_room.ftl",
        include_str!("../../../locales/en-US/living_room.ftl"),
    ),
];

/// The Brazilian Portuguese catalogue (a `Preview` translation, UX-B4).
pub(crate) const PT_BR: &[(&str, &str)] = &[
    (
        "shell.ftl",
        include_str!("../../../locales/pt-BR/shell.ftl"),
    ),
    (
        "library.ftl",
        include_str!("../../../locales/pt-BR/library.ftl"),
    ),
    (
        "settings.ftl",
        include_str!("../../../locales/pt-BR/settings.ftl"),
    ),
    (
        "dialogs.ftl",
        include_str!("../../../locales/pt-BR/dialogs.ftl"),
    ),
    (
        "options.ftl",
        include_str!("../../../locales/pt-BR/options.ftl"),
    ),
    (
        "errors.ftl",
        include_str!("../../../locales/pt-BR/errors.ftl"),
    ),
    (
        "living_room.ftl",
        include_str!("../../../locales/pt-BR/living_room.ftl"),
    ),
];

/// The Spanish catalogue (a `Preview` translation, UX-B5).
pub(crate) const ES: &[(&str, &str)] = &[
    ("shell.ftl", include_str!("../../../locales/es/shell.ftl")),
    (
        "library.ftl",
        include_str!("../../../locales/es/library.ftl"),
    ),
    (
        "settings.ftl",
        include_str!("../../../locales/es/settings.ftl"),
    ),
    (
        "dialogs.ftl",
        include_str!("../../../locales/es/dialogs.ftl"),
    ),
    (
        "options.ftl",
        include_str!("../../../locales/es/options.ftl"),
    ),
    ("errors.ftl", include_str!("../../../locales/es/errors.ftl")),
    (
        "living_room.ftl",
        include_str!("../../../locales/es/living_room.ftl"),
    ),
];

/// The Japanese catalogue (a `Preview` translation, UX-B5).
pub(crate) const JA: &[(&str, &str)] = &[
    ("shell.ftl", include_str!("../../../locales/ja/shell.ftl")),
    (
        "library.ftl",
        include_str!("../../../locales/ja/library.ftl"),
    ),
    (
        "settings.ftl",
        include_str!("../../../locales/ja/settings.ftl"),
    ),
    (
        "dialogs.ftl",
        include_str!("../../../locales/ja/dialogs.ftl"),
    ),
    (
        "options.ftl",
        include_str!("../../../locales/ja/options.ftl"),
    ),
    ("errors.ftl", include_str!("../../../locales/ja/errors.ftl")),
    (
        "living_room.ftl",
        include_str!("../../../locales/ja/living_room.ftl"),
    ),
];

/// The German catalogue (a `Preview` translation, UX-B5).
pub(crate) const DE: &[(&str, &str)] = &[
    ("shell.ftl", include_str!("../../../locales/de/shell.ftl")),
    (
        "library.ftl",
        include_str!("../../../locales/de/library.ftl"),
    ),
    (
        "settings.ftl",
        include_str!("../../../locales/de/settings.ftl"),
    ),
    (
        "dialogs.ftl",
        include_str!("../../../locales/de/dialogs.ftl"),
    ),
    (
        "options.ftl",
        include_str!("../../../locales/de/options.ftl"),
    ),
    ("errors.ftl", include_str!("../../../locales/de/errors.ftl")),
    (
        "living_room.ftl",
        include_str!("../../../locales/de/living_room.ftl"),
    ),
];

/// Problems in one catalogue: parse errors, junk, ids defined twice, and
/// messages without a `# Context:` comment (ADR-0023 §4).
fn problems(locale: &InstalledLocale, out: &mut Vec<String>) {
    // Terms (`-x`) and messages (`x`) live in separate namespaces.
    let mut seen_messages = BTreeSet::new();
    let mut seen_terms = BTreeSet::new();
    for (file, source) in locale.files {
        let resource = match parser::parse(*source) {
            Ok(resource) => resource,
            Err((resource, errors)) => {
                for error in errors {
                    out.push(format!("{}/{file}: {error}", locale.tag));
                }
                resource
            }
        };
        for entry in &resource.body {
            match entry {
                Entry::Message(message) => {
                    let id = message.id.name;
                    if !seen_messages.insert(id) {
                        out.push(format!("{}/{file}: `{id}` is defined twice", locale.tag));
                    }
                    let context = message.comment.as_ref().is_some_and(|comment| {
                        comment
                            .content
                            .iter()
                            .any(|line| line.trim_start().starts_with("Context:"))
                    });
                    if !context {
                        out.push(format!(
                            "{}/{file}: `{id}` has no `# Context:` comment",
                            locale.tag
                        ));
                    }
                }
                Entry::Term(term) => {
                    let id = term.id.name;
                    if !seen_terms.insert(id) {
                        out.push(format!("{}/{file}: `-{id}` is defined twice", locale.tag));
                    }
                }
                Entry::Junk { content } => {
                    out.push(format!("{}/{file}: unparsed text {content:?}", locale.tag));
                }
                Entry::Comment(_) | Entry::GroupComment(_) | Entry::ResourceComment(_) => {}
            }
        }
    }
}

/// Every problem in the installed catalogues, as readable lines. Empty for
/// a clean build; a test keeps it that way.
#[must_use]
pub fn catalogue_problems() -> Vec<String> {
    let mut out = Vec::new();
    for locale in installed() {
        problems(locale, &mut out);
    }
    out
}

/// Every message id in the source catalogue, in file order.
#[must_use]
pub fn source_message_ids() -> Vec<&'static str> {
    let mut ids = Vec::new();
    for (_, source) in EN_US {
        let resource = parser::parse(*source).unwrap_or_else(|(resource, _)| resource);
        for entry in resource.body {
            if let Entry::Message(message) = entry {
                ids.push(message.id.name);
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocaleSnapshot;

    #[test]
    fn shipped_catalogues_are_clean() {
        let problems = catalogue_problems();
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn every_source_message_formats() {
        let source = LocaleSnapshot::source();
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let ids = source_message_ids();
        assert!(ids.contains(&"settings-language-label"));
        for id in ids {
            assert!(source.has_message(id), "{id}");
            assert_ne!(source.t(id), id, "{id} formats as its id");
            assert!(pseudo.t(id).starts_with('['), "{id}");
        }
    }
}
