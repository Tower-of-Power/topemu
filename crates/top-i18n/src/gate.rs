// SPDX-License-Identifier: MPL-2.0
//! The translation gate (quirk 7 in the crate documentation).
//!
//! Test-only. Every installed catalogue other than `en-US` is checked
//! against the source, so a translation is gated as soon as it has a row in
//! the installed-locale table:
//!
//! 1. Parse errors, junk and duplicate ids (`catalogue_problems`).
//! 2. Parity: the same messages, terms and attributes in the same files, the
//!    same `$variable` names in every pattern, references that resolve inside
//!    the translation, and beside each file a lock that lists exactly its
//!    translated ids (`tools/i18n/sync.py` checks the hashes).
//! 3. Selectors: string selectors keep the source's keys; plural selectors
//!    use only categories the target language has (probed through
//!    `fluent-bundle`'s own plural rules) and keep the source's exact-number
//!    variants. Every message and attribute formats without errors for the
//!    plural representatives 0, 1, 2, 3, 5, 11, 21 and 100 and for every
//!    string key plus one no variant names.
//! 4. Glossary: a do-not-translate term in the English stays verbatim, and a
//!    glossary term in the English appears in one of its accepted forms.
//!    The format and the matching rules are written in
//!    `locales/glossary.txt`; `tools/i18n/sync.py` applies the same ones.
//! 5. Glyphs: every character of every installed catalogue, `en-US`
//!    included, is in each bundled text face or its Japanese fallback, the
//!    chain `top-ui` installs (`crates/top-ui/fonts`).
//! 6. Length: a pattern longer than 1.4 times its English (of 8 characters
//!    or more) is printed as a warning, never a failure (plan r3 §4.3: the
//!    real check is the rendered width of constrained controls).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use fluent_syntax::ast::{
    Attribute, CallArguments, Entry, Expression, InlineExpression, Pattern, PatternElement,
    VariantKey,
};
use fluent_syntax::parser;
use unic_langid::LanguageIdentifier;

use crate::catalogue_problems;
use crate::locale::{InstalledLocale, LocaleId, SOURCE_LOCALE, installed};

type Bundle = FluentBundle<FluentResource>;
/// Catalogue text: the embedded sources are `'static`.
type Text = &'static str;

const GLOSSARY: &str = include_str!("../../../locales/glossary.txt");
/// Plural representatives every number selector is formatted with.
const PLURAL_SAMPLES: [u32; 8] = [0, 1, 2, 3, 5, 11, 21, 100];
/// A string selector value no variant names: the default must catch it.
const UNMATCHED_KEY: &str = "gate-unmatched-key";
/// The CLDR plural categories.
const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];
/// One variant per category: formatting it names the category chosen.
const PLURAL_PROBE: &str = "probe = { $n ->
    [zero] zero
    [one] one
    [two] two
    [few] few
    [many] many
   *[other] other
}
";
/// The text faces `top-ui` installs, each followed by the fallback.
const TEXT_FACES: [&str; 3] = [
    "IBMPlexSans-Regular.ttf",
    "IBMPlexSans-SemiBold.ttf",
    "IBMPlexMono-Regular.ttf",
];
const FALLBACK_FACE: &str = "IBMPlexSansJP-Regular.ttf";
/// Shorter English text gets no length warning.
const BUDGET_MIN_CHARS: usize = 8;

/// One message or term: its file, value and attributes.
struct Unit {
    file: Text,
    value: Option<Pattern<Text>>,
    attributes: BTreeMap<Text, Pattern<Text>>,
}

impl Unit {
    /// `(id or id.attribute, pattern)` for the value and each attribute.
    fn patterns(&self, id: &str) -> Vec<(String, &Pattern<Text>)> {
        let mut out = Vec::new();
        if let Some(value) = &self.value {
            out.push((id.to_owned(), value));
        }
        for (name, pattern) in &self.attributes {
            out.push((format!("{id}.{name}"), pattern));
        }
        out
    }
}

fn attributes(list: Vec<Attribute<Text>>) -> BTreeMap<Text, Pattern<Text>> {
    list.into_iter()
        .map(|attribute| (attribute.id.name, attribute.value))
        .collect()
}

/// A catalogue's units by id: `name` for a message, `-name` for a term.
/// The first definition wins, as in the bundles.
fn units(locale: &InstalledLocale) -> BTreeMap<String, Unit> {
    let mut out = BTreeMap::new();
    for &(file, source) in locale.files {
        let resource = parser::parse(source).unwrap_or_else(|(resource, _)| resource);
        for entry in resource.body {
            let (id, unit) = match entry {
                Entry::Message(message) => (
                    message.id.name.to_owned(),
                    Unit {
                        file,
                        value: message.value,
                        attributes: attributes(message.attributes),
                    },
                ),
                Entry::Term(term) => (
                    format!("-{}", term.id.name),
                    Unit {
                        file,
                        value: Some(term.value),
                        attributes: attributes(term.attributes),
                    },
                ),
                Entry::Comment(_)
                | Entry::GroupComment(_)
                | Entry::ResourceComment(_)
                | Entry::Junk { .. } => continue,
            };
            out.entry(id).or_insert(unit);
        }
    }
    out
}

/// A variant key.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Key {
    Name(Text),
    Number(Text),
}

impl Key {
    fn text(self) -> Text {
        match self {
            Self::Name(text) | Self::Number(text) => text,
        }
    }
}

/// One select expression: the variable it selects on (if any) and its keys.
struct Selector {
    variable: Option<Text>,
    keys: Vec<Key>,
}

impl Selector {
    /// Whether every key is a plural category or an exact number.
    fn is_plural(&self) -> bool {
        !self.keys.is_empty()
            && self.keys.iter().all(|key| match key {
                Key::Number(_) => true,
                Key::Name(name) => CATEGORIES.contains(name),
            })
    }
}

/// What a pattern holds, for the parity and glossary checks.
#[derive(Default)]
struct Facts {
    variables: BTreeSet<Text>,
    /// `id`, `id.attribute`, `-term` or `-term.attribute`.
    references: BTreeSet<String>,
    selectors: Vec<Selector>,
    /// The literal text of every element, selector variants included.
    text: String,
}

impl Facts {
    fn of(pattern: &Pattern<Text>) -> Self {
        let mut facts = Self::default();
        facts.pattern(pattern);
        facts
    }

    fn pattern(&mut self, pattern: &Pattern<Text>) {
        for element in &pattern.elements {
            match element {
                PatternElement::TextElement { value } => self.text.push_str(value),
                PatternElement::Placeable { expression } => self.expression(expression),
            }
        }
    }

    fn expression(&mut self, expression: &Expression<Text>) {
        match expression {
            Expression::Select { selector, variants } => {
                self.inline(selector);
                let variable = if let InlineExpression::VariableReference { id } = selector {
                    Some(id.name)
                } else {
                    None
                };
                let keys = variants
                    .iter()
                    .map(|variant| match variant.key {
                        VariantKey::Identifier { name } => Key::Name(name),
                        VariantKey::NumberLiteral { value } => Key::Number(value),
                    })
                    .collect();
                self.selectors.push(Selector { variable, keys });
                for variant in variants {
                    self.text.push(' ');
                    self.pattern(&variant.value);
                }
            }
            Expression::Inline(inline) => self.inline(inline),
        }
    }

    fn inline(&mut self, inline: &InlineExpression<Text>) {
        match inline {
            InlineExpression::StringLiteral { .. } | InlineExpression::NumberLiteral { .. } => {}
            InlineExpression::FunctionReference { arguments, .. } => self.arguments(arguments),
            InlineExpression::MessageReference { id, attribute } => {
                let attribute = attribute.as_ref().map(|attribute| attribute.name);
                self.references.insert(reference(id.name, attribute));
            }
            InlineExpression::TermReference {
                id,
                attribute,
                arguments,
            } => {
                let attribute = attribute.as_ref().map(|attribute| attribute.name);
                self.references
                    .insert(reference(&format!("-{}", id.name), attribute));
                if let Some(arguments) = arguments {
                    self.arguments(arguments);
                }
            }
            InlineExpression::VariableReference { id } => {
                self.variables.insert(id.name);
            }
            InlineExpression::Placeable { expression } => self.expression(expression),
        }
    }

    fn arguments(&mut self, arguments: &CallArguments<Text>) {
        for argument in &arguments.positional {
            self.inline(argument);
        }
        for argument in &arguments.named {
            self.inline(&argument.value);
        }
    }

    /// String selectors' keys by variable.
    fn string_keys(&self) -> BTreeMap<Option<Text>, BTreeSet<Text>> {
        let mut out: BTreeMap<Option<Text>, BTreeSet<Text>> = BTreeMap::new();
        for selector in self
            .selectors
            .iter()
            .filter(|selector| !selector.is_plural())
        {
            out.entry(selector.variable)
                .or_default()
                .extend(selector.keys.iter().map(|key| key.text()));
        }
        out
    }

    /// Plural selectors' exact-number keys, with their variable.
    fn exact_numbers(&self) -> BTreeSet<(Option<Text>, Text)> {
        let mut out = BTreeSet::new();
        for selector in self
            .selectors
            .iter()
            .filter(|selector| selector.is_plural())
        {
            for key in &selector.keys {
                if let Key::Number(number) = key {
                    out.insert((selector.variable, *number));
                }
            }
        }
        out
    }
}

fn reference(id: &str, attribute: Option<Text>) -> String {
    attribute.map_or_else(|| id.to_owned(), |attribute| format!("{id}.{attribute}"))
}

/// `id` or `id.attribute`, split.
fn split(key: &str) -> (&str, Option<&str>) {
    match key.split_once('.') {
        Some((id, attribute)) => (id, Some(attribute)),
        None => (key, None),
    }
}

/// A bundle of one catalogue alone: no fallback, so a gap is an error.
fn bundle(tag: &str, files: &[(Text, Text)]) -> Bundle {
    let language: LanguageIdentifier = tag.parse().expect("an installed tag parses");
    let mut bundle = Bundle::new_concurrent(vec![language]);
    bundle.set_use_isolating(false);
    for &(_, source) in files {
        let resource =
            FluentResource::try_new(source.to_owned()).unwrap_or_else(|(partial, _)| partial);
        // Duplicates are reported by `catalogue_problems`.
        let _ = bundle.add_resource(resource);
    }
    bundle
}

fn lookup<'b>(bundle: &'b Bundle, key: &str) -> Option<&'b Pattern<&'b str>> {
    let (id, attribute) = split(key);
    let message = bundle.get_message(id)?;
    match attribute {
        None => message.value(),
        Some(attribute) => message
            .get_attribute(attribute)
            .map(|attribute| attribute.value()),
    }
}

/// The plural categories `fluent-bundle` selects for `tag`, by formatting
/// a probe with one variant per category over many numbers.
fn plural_categories(tag: &str) -> BTreeSet<String> {
    let language: LanguageIdentifier = tag.parse().expect("an installed tag parses");
    let mut bundle = Bundle::new_concurrent(vec![language]);
    let probe = FluentResource::try_new(PLURAL_PROBE.to_owned()).expect("the probe parses");
    bundle.add_resource(probe).expect("the probe is alone");
    let pattern = bundle
        .get_message("probe")
        .and_then(|message| message.value())
        .expect("the probe has a value");
    let integers = (0..=200_u32).chain([1_000, 10_000, 100_000, 1_000_000, 10_000_000]);
    let mut samples: Vec<FluentValue<'static>> = integers.map(FluentValue::from).collect();
    samples.extend([0.5_f64, 1.5, 2.5, 10.5].map(FluentValue::from));
    let mut out = BTreeSet::new();
    for sample in samples {
        let mut args = FluentArgs::new();
        args.set("n", sample);
        let mut errors = Vec::new();
        out.insert(
            bundle
                .format_pattern(pattern, Some(&args), &mut errors)
                .into_owned(),
        );
        assert!(errors.is_empty(), "{tag} probe: {errors:?}");
    }
    out
}

/// The values each variable of a pattern is formatted with.
fn axes(source: &Facts, facts: &Facts) -> Vec<(Text, Vec<FluentValue<'static>>)> {
    facts
        .variables
        .iter()
        .map(|&variable| {
            let selectors: Vec<&Selector> = source
                .selectors
                .iter()
                .chain(&facts.selectors)
                .filter(|selector| selector.variable == Some(variable))
                .collect();
            let values = if selectors.is_empty() {
                vec![FluentValue::from("x")]
            } else if selectors.iter().all(|selector| selector.is_plural()) {
                PLURAL_SAMPLES.into_iter().map(FluentValue::from).collect()
            } else {
                let mut keys: BTreeSet<Text> = selectors
                    .iter()
                    .flat_map(|selector| selector.keys.iter().map(|key| key.text()))
                    .collect();
                keys.insert(UNMATCHED_KEY);
                keys.into_iter().map(FluentValue::from).collect()
            };
            (variable, values)
        })
        .collect()
}

/// Every combination of the axes' values.
fn combinations(axes: &[(Text, Vec<FluentValue<'static>>)]) -> Vec<FluentArgs<'static>> {
    let total: usize = axes.iter().map(|(_, values)| values.len()).product();
    (0..total)
        .map(|mut index| {
            let mut args = FluentArgs::new();
            for (name, values) in axes {
                args.set(*name, values[index % values.len()].clone());
                index /= values.len();
            }
            args
        })
        .collect()
}

/// Translation glossary and do-not-translate list (`locales/glossary.txt`).
#[derive(Default)]
struct Glossary {
    dnt: Vec<Text>,
    /// Per locale: `(english term, accepted forms)`, the first canonical.
    terms: BTreeMap<Text, Vec<(Text, Vec<Text>)>>,
}

fn glossary() -> Glossary {
    let mut out = Glossary::default();
    let mut section: Option<Text> = None;
    for line in GLOSSARY.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = Some(name.trim());
            continue;
        }
        match section {
            Some("dnt") => out.dnt.push(line),
            Some(tag) => {
                if let Some((english, forms)) = line.split_once('=') {
                    let english = english.trim();
                    let forms: Vec<Text> = forms
                        .split('|')
                        .map(str::trim)
                        .filter(|form| !form.is_empty())
                        .collect();
                    if !english.is_empty() && !forms.is_empty() {
                        out.terms.entry(tag).or_default().push((english, forms));
                    }
                }
            }
            None => {}
        }
    }
    out
}

fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric()
}

/// The next search position after a match at `at`.
fn next_from(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(1, char::len_utf8)
}

/// `term` in `text`, case-sensitive, with no ASCII letter or digit on
/// either side: `CD` is not in `ABCD`.
fn contains_dnt(text: &str, term: &str) -> bool {
    let mut from = 0;
    while let Some(found) = text[from..].find(term) {
        let at = from + found;
        let end = at + term.len();
        let before = text[..at].chars().next_back();
        let after = text[end..].chars().next();
        if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
            return true;
        }
        from = next_from(text, at);
    }
    false
}

/// English glossary `term` in `text`: case-insensitive, a word boundary at
/// its start, and at its end a boundary or a plural `s` / `es`.
fn contains_term(text: &str, term: &str) -> bool {
    let text = text.to_lowercase();
    let term = term.to_lowercase();
    let mut from = 0;
    while let Some(found) = text[from..].find(&term) {
        let at = from + found;
        let end = at + term.len();
        let starts_a_word = !text[..at].chars().next_back().is_some_and(is_word);
        let ends_a_word = ["", "s", "es"].into_iter().any(|suffix| {
            text[end..].starts_with(suffix)
                && !text[end + suffix.len()..]
                    .chars()
                    .next()
                    .is_some_and(is_word)
        });
        if starts_a_word && ends_a_word {
            return true;
        }
        from = next_from(&text, at);
    }
    false
}

/// One of the accepted `forms` in `text`, case-insensitive.
fn contains_form(text: &str, forms: &[Text]) -> bool {
    let text = text.to_lowercase();
    forms.iter().any(|form| text.contains(&form.to_lowercase()))
}

/// Everything the gate finds.
#[derive(Default)]
struct Report {
    problems: Vec<String>,
    warnings: Vec<String>,
}

/// One translation under check.
struct Target<'a> {
    tag: Text,
    files: &'static [(Text, Text)],
    units: BTreeMap<String, Unit>,
    bundle: Bundle,
    categories: BTreeSet<String>,
    dnt: &'a [Text],
    terms: &'a [(Text, Vec<Text>)],
}

impl<'a> Target<'a> {
    fn new(locale: &InstalledLocale, glossary: &'a Glossary) -> Self {
        Self {
            tag: locale.tag,
            files: locale.files,
            units: units(locale),
            bundle: bundle(locale.tag, locale.files),
            categories: plural_categories(locale.tag),
            dnt: &glossary.dnt,
            terms: glossary
                .terms
                .get(locale.tag)
                .map_or(&[][..], Vec::as_slice),
        }
    }

    fn check(&self, source: &BTreeMap<String, Unit>, report: &mut Report) {
        let tag = self.tag;
        for id in source.keys() {
            if !self.units.contains_key(id) {
                report.problems.push(format!("{tag}: `{id}` is missing"));
            }
        }
        for (id, unit) in &self.units {
            let place = format!("{tag}/{}: `{id}`", unit.file);
            let Some(english) = source.get(id) else {
                report
                    .problems
                    .push(format!("{place} is not in {SOURCE_LOCALE}"));
                continue;
            };
            if unit.file != english.file {
                report
                    .problems
                    .push(format!("{place} belongs in {}", english.file));
            }
            if unit.value.is_some() != english.value.is_some() {
                report.problems.push(format!(
                    "{place} has a value where {SOURCE_LOCALE} has none, or the reverse"
                ));
            }
            if !unit.attributes.keys().eq(english.attributes.keys()) {
                report.problems.push(format!(
                    "{place} attributes {:?} differ from {SOURCE_LOCALE} {:?}",
                    unit.attributes.keys().collect::<Vec<_>>(),
                    english.attributes.keys().collect::<Vec<_>>()
                ));
            }
            let originals: BTreeMap<String, &Pattern<Text>> =
                english.patterns(id).into_iter().collect();
            for (key, pattern) in unit.patterns(id) {
                if let Some(original) = originals.get(&key) {
                    self.check_pattern(&key, original, pattern, report);
                }
            }
        }
        self.check_lock(report);
    }

    fn check_pattern(
        &self,
        key: &str,
        english: &Pattern<Text>,
        own: &Pattern<Text>,
        report: &mut Report,
    ) {
        let tag = self.tag;
        let source = Facts::of(english);
        let facts = Facts::of(own);
        if facts.variables != source.variables {
            report.problems.push(format!(
                "{tag}: `{key}` variables {:?} differ from {SOURCE_LOCALE} {:?}",
                facts.variables, source.variables
            ));
        }
        for reference in &facts.references {
            if !self.resolves(reference) {
                report.problems.push(format!(
                    "{tag}: `{key}` references `{reference}`, which this catalogue lacks"
                ));
            }
        }
        self.check_selectors(key, &source, &facts, report);
        self.check_glossary(key, &source, &facts, report);
        if !key.starts_with('-') {
            self.check_formatting(key, &source, &facts, report);
        }
        let english_length = source.text.trim().chars().count();
        let own_length = facts.text.trim().chars().count();
        if english_length >= BUDGET_MIN_CHARS && own_length * 10 > english_length * 14 {
            report.warnings.push(format!(
                "{tag}: `{key}` is {own_length} characters for {english_length} in English"
            ));
        }
    }

    fn resolves(&self, reference: &str) -> bool {
        let (id, attribute) = split(reference);
        self.units.get(id).is_some_and(|unit| match attribute {
            Some(attribute) => unit.attributes.contains_key(attribute),
            None => unit.value.is_some(),
        })
    }

    fn check_selectors(&self, key: &str, source: &Facts, facts: &Facts, report: &mut Report) {
        let tag = self.tag;
        let (own_keys, source_keys) = (facts.string_keys(), source.string_keys());
        if own_keys != source_keys {
            report.problems.push(format!(
                "{tag}: `{key}` selector keys {own_keys:?} differ from {SOURCE_LOCALE} {source_keys:?}"
            ));
        }
        let unknown = facts
            .selectors
            .iter()
            .filter(|selector| selector.is_plural())
            .flat_map(|selector| selector.keys.iter())
            .filter_map(|key| match key {
                Key::Name(name) => Some(*name),
                Key::Number(_) => None,
            })
            .filter(|name| !self.categories.contains(*name));
        for name in unknown {
            report.problems.push(format!(
                "{tag}: `{key}` variant [{name}] is not a plural category here (only {:?})",
                self.categories
            ));
        }
        let numbers = source.exact_numbers();
        let kept = facts.exact_numbers();
        let dropped: Vec<_> = numbers.difference(&kept).collect();
        if !dropped.is_empty() {
            report.problems.push(format!(
                "{tag}: `{key}` drops the exact-number variants {dropped:?}"
            ));
        }
    }

    fn check_glossary(&self, key: &str, source: &Facts, facts: &Facts, report: &mut Report) {
        let tag = self.tag;
        for term in self.dnt {
            if contains_dnt(&source.text, term) && !contains_dnt(&facts.text, term) {
                report.problems.push(format!(
                    "{tag}: `{key}` drops the do-not-translate term {term:?}"
                ));
            }
        }
        for (english, forms) in self.terms {
            if contains_term(&source.text, english) && !contains_form(&facts.text, forms) {
                report.problems.push(format!(
                    "{tag}: `{key}` has {english:?} in English but none of {forms:?}"
                ));
            }
        }
    }

    fn check_formatting(&self, key: &str, source: &Facts, facts: &Facts, report: &mut Report) {
        let tag = self.tag;
        let Some(pattern) = lookup(&self.bundle, key) else {
            report
                .problems
                .push(format!("{tag}: `{key}` does not resolve in its bundle"));
            return;
        };
        for args in combinations(&axes(source, facts)) {
            let mut errors = Vec::new();
            let _ = self
                .bundle
                .format_pattern(pattern, Some(&args), &mut errors);
            if !errors.is_empty() {
                report.problems.push(format!(
                    "{tag}: `{key}` does not format with {args:?}: {errors:?}"
                ));
                return;
            }
        }
    }

    /// Each `locales/<tag>/<name>.lock` lists exactly the ids translated in
    /// `<name>.ftl`, and no lock is left without its catalogue file.
    fn check_lock(&self, report: &mut Report) {
        let tag = self.tag;
        let directory = repository().join("locales").join(tag);
        let mut translated: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for (file, _) in self.files {
            translated.insert(lock_name(file), BTreeSet::new());
        }
        for (id, unit) in &self.units {
            translated
                .entry(lock_name(unit.file))
                .or_default()
                .insert(id);
        }
        for (name, translated) in &translated {
            let Ok(lock) = std::fs::read_to_string(directory.join(name)) else {
                report.problems.push(format!(
                    "{tag}/{name} is missing; run tools/i18n/sync.py lock"
                ));
                continue;
            };
            let locked: BTreeSet<&str> = lock
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .filter_map(|line| line.split_whitespace().next())
                .collect();
            if locked != *translated {
                let stale: Vec<_> = locked.symmetric_difference(translated).collect();
                report.problems.push(format!(
                    "{tag}/{name} is out of date for {stale:?}; run tools/i18n/sync.py lock"
                ));
            }
        }
        let entries = std::fs::read_dir(&directory).expect("the locale directory");
        for name in entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok()) {
            if Path::new(&name)
                .extension()
                .is_some_and(|ext| ext == "lock")
                && !translated.contains_key(&name)
            {
                report.problems.push(format!(
                    "{tag}/{name} has no .ftl file; run tools/i18n/sync.py lock"
                ));
            }
        }
    }
}

/// The lock beside a catalogue file: `shell.lock` for `shell.ftl`.
fn lock_name(file: &str) -> String {
    format!("{}.lock", file.strip_suffix(".ftl").unwrap_or(file))
}

/// The repository root, from this crate's manifest directory.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_u16(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn offset(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(read_u32(data, at)?).ok()
}

/// Code points with a glyph in a font's Unicode `cmap` subtables (formats
/// 4 and 12). `None` when the font is malformed.
fn cmap(font: &[u8]) -> Option<BTreeSet<u32>> {
    let mut table = None;
    for index in 0..usize::from(read_u16(font, 4)?) {
        let record = 12 + index * 16;
        if font.get(record..record + 4)? == b"cmap" {
            table = Some(offset(font, record + 8)?);
        }
    }
    let cmap = table?;
    let mut out = BTreeSet::new();
    for index in 0..usize::from(read_u16(font, cmap + 2)?) {
        let record = cmap + 4 + index * 8;
        let platform = read_u16(font, record)?;
        let encoding = read_u16(font, record + 2)?;
        let unicode = platform == 0 || (platform == 3 && matches!(encoding, 1 | 10));
        if !unicode {
            continue;
        }
        let subtable = cmap + offset(font, record + 4)?;
        match read_u16(font, subtable)? {
            4 => format4(font, subtable, &mut out)?,
            12 => format12(font, subtable, &mut out)?,
            _ => {}
        }
    }
    Some(out)
}

/// `cmap` format 4: segments of 16-bit code points.
fn format4(font: &[u8], table: usize, out: &mut BTreeSet<u32>) -> Option<()> {
    let segments = usize::from(read_u16(font, table + 6)? / 2);
    let ends = table + 14;
    let starts = ends + segments * 2 + 2;
    let deltas = starts + segments * 2;
    let ranges = deltas + segments * 2;
    for segment in 0..segments {
        let end = read_u16(font, ends + segment * 2)?;
        let start = read_u16(font, starts + segment * 2)?;
        let delta = read_u16(font, deltas + segment * 2)?;
        let range = usize::from(read_u16(font, ranges + segment * 2)?);
        for code in start..=end {
            if code == 0xFFFF {
                continue;
            }
            let glyph = if range == 0 {
                code.wrapping_add(delta)
            } else {
                let at = ranges + segment * 2 + range + usize::from(code - start) * 2;
                match read_u16(font, at)? {
                    0 => 0,
                    glyph => glyph.wrapping_add(delta),
                }
            };
            if glyph != 0 {
                out.insert(u32::from(code));
            }
        }
    }
    Some(())
}

/// `cmap` format 12: groups of 32-bit code points.
fn format12(font: &[u8], table: usize, out: &mut BTreeSet<u32>) -> Option<()> {
    let groups = offset(font, table + 12)?;
    for group in 0..groups {
        let record = table + 16 + group * 12;
        let start = read_u32(font, record)?;
        let end = read_u32(font, record + 4)?;
        let glyph = read_u32(font, record + 8)?;
        if end > 0x0010_FFFF {
            return None;
        }
        for code in start..=end {
            if glyph.wrapping_add(code - start) != 0 {
                out.insert(code);
            }
        }
    }
    Some(())
}

/// The code points of one bundled `top-ui` font.
fn font(name: &str) -> BTreeSet<u32> {
    let path = repository().join("crates/top-ui/fonts").join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    cmap(&bytes).unwrap_or_else(|| panic!("{}: unreadable cmap", path.display()))
}

/// Check 5: every character of every installed catalogue has a glyph.
fn check_glyphs(report: &mut Report) {
    let fallback = font(FALLBACK_FACE);
    let faces: Vec<(Text, BTreeSet<u32>)> =
        TEXT_FACES.iter().map(|&face| (face, font(face))).collect();
    for locale in installed() {
        let mut characters = BTreeSet::new();
        for unit in units(locale).values() {
            for (_, pattern) in unit.patterns("") {
                characters.extend(
                    Facts::of(pattern)
                        .text
                        .chars()
                        .filter(|character| !character.is_whitespace() && !character.is_control()),
                );
            }
        }
        for (face, covered) in &faces {
            let missing: String = characters
                .iter()
                .filter(|&&character| {
                    let code = u32::from(character);
                    !covered.contains(&code) && !fallback.contains(&code)
                })
                .collect();
            if !missing.is_empty() {
                report.problems.push(format!(
                    "{}: {face} and {FALLBACK_FACE} have no glyph for {missing:?}",
                    locale.tag
                ));
            }
        }
    }
}

/// The whole gate over the installed catalogues.
fn run() -> Report {
    let mut report = Report {
        problems: catalogue_problems(),
        warnings: Vec::new(),
    };
    let glossary = glossary();
    let source = units(LocaleId::SOURCE.info());
    for locale in installed()
        .iter()
        .filter(|locale| locale.tag != SOURCE_LOCALE)
    {
        Target::new(locale, &glossary).check(&source, &mut report);
    }
    check_glyphs(&mut report);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_installed_translation_passes_the_gate() {
        assert!(
            installed().iter().any(|locale| locale.tag != SOURCE_LOCALE),
            "no translation to gate"
        );
        let report = run();
        for warning in &report.warnings {
            eprintln!("length warning: {warning}");
        }
        assert!(
            report.problems.is_empty(),
            "{} catalogue gate problems:\n{}",
            report.problems.len(),
            report.problems.join("\n")
        );
    }

    #[test]
    fn dnt_and_glossary_terms_match_on_word_boundaries() {
        assert!(contains_dnt("The Mega CD BIOS", "Mega CD"));
        assert!(contains_dnt("32X CD", "32X"));
        assert!(!contains_dnt("ABCD", "CD"));
        assert!(!contains_dnt("Game Gears", "Game Gear"));
        assert!(contains_dnt("ABCD CD", "CD"));
        assert!(contains_term("Two controllers", "controller"));
        assert!(contains_term("Controller 1", "controller"));
        assert!(contains_term("Fast-forwards", "fast-forward"));
        assert!(!contains_term("Rewinding", "rewind"));
        assert!(!contains_term("uncontroller", "controller"));
        assert!(contains_form("Abrir Configurações", &["configurações"]));
        assert!(!contains_form(
            "Abrir opções",
            &["configurações", "configurar"]
        ));
    }

    #[test]
    fn glossary_file_parses() {
        let glossary = glossary();
        assert!(glossary.dnt.contains(&"TopEmu"));
        assert!(glossary.dnt.contains(&"Mega Drive"));
        let portuguese = glossary.terms.get("pt-BR").expect("a pt-BR section");
        let (_, forms) = portuguese
            .iter()
            .find(|(english, _)| *english == "settings")
            .expect("a settings entry");
        assert_eq!(forms[0], "configurações");
    }

    #[test]
    fn plural_probe_finds_the_cldr_categories() {
        let expected: BTreeSet<String> = ["one", "other"].map(str::to_owned).into_iter().collect();
        assert_eq!(plural_categories("en-US"), expected);
        let portuguese = plural_categories("pt-BR");
        assert!(portuguese.contains("one") && portuguese.contains("other"));
        assert!(!portuguese.contains("few"));
        let japanese: BTreeSet<String> = ["other"].map(str::to_owned).into_iter().collect();
        assert_eq!(plural_categories("ja"), japanese);
        assert_eq!(plural_categories("de"), expected);
        let spanish = plural_categories("es");
        assert!(spanish.contains("one") && spanish.contains("other"));
        assert!(!spanish.contains("few"));
    }

    #[test]
    fn facts_collect_variables_references_selectors_and_text() {
        let resource = parser::parse(
            "m = Hi { -brand } { $n ->\n    [0] none\n    [one] one { other.help }\n   *[other] { $n } { $x }\n}\n",
        )
        .expect("the sample parses");
        let Some(Entry::Message(message)) = resource.body.first() else {
            panic!("the sample is a message");
        };
        let facts = Facts::of(message.value.as_ref().expect("a value"));
        let variables: BTreeSet<Text> = ["n", "x"].into_iter().collect();
        assert_eq!(facts.variables, variables);
        let references: BTreeSet<String> = ["-brand", "other.help"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        assert_eq!(facts.references, references);
        assert_eq!(facts.selectors.len(), 1);
        assert!(facts.selectors[0].is_plural());
        let numbers: BTreeSet<(Option<Text>, Text)> = [(Some("n"), "0")].into_iter().collect();
        assert_eq!(facts.exact_numbers(), numbers);
        assert!(facts.string_keys().is_empty());
        assert!(facts.text.contains("Hi") && facts.text.contains("none"));
        let axes = axes(&facts, &facts);
        assert_eq!(combinations(&axes).len(), PLURAL_SAMPLES.len());
    }

    #[test]
    fn bundled_fonts_cover_portuguese_letters() {
        let regular = font(TEXT_FACES[0]);
        for character in ['A', 'ç', 'ã', 'õ', 'É', '…', '·'] {
            assert!(regular.contains(&u32::from(character)), "{character}");
        }
        assert!(cmap(&[0; 8]).is_none());
    }

    #[test]
    fn bundled_fonts_cover_spanish_german_and_japanese() {
        let regular = font(TEXT_FACES[0]);
        for character in ['ñ', 'Ñ', '¿', '¡', 'á', 'ü', 'Ü', 'ö', 'ä', 'ß', '„', '“']
        {
            assert!(regular.contains(&u32::from(character)), "{character}");
        }
        let japanese = font(FALLBACK_FACE);
        for character in ['あ', 'ア', 'ー', '設', '定', '。', '、', '（', '）'] {
            assert!(japanese.contains(&u32::from(character)), "{character}");
        }
    }
}
