// SPDX-License-Identifier: MPL-2.0
//! Option text at the drawing boundary (ADR-0023 §6, UX-B3).
//!
//! # Overview
//!
//! The core's option schemas stay English and their keys never change. The
//! settings window translates labels where it draws them, looking each one
//! up by key in `locales/<tag>/options.ftl`, and falls back to the schema's
//! own English text when the catalogue has no entry (a libretro core's
//! option, a row a newer build added). A missing id never reaches the
//! screen.
//!
//! # Message ids
//!
//! Schema keys become id parts: ASCII letters and digits are kept
//! (lowercased), anything else becomes `-` (`ngp.lcd.grid` reads
//! `ngp-lcd-grid`, `HACK-0011` reads `hack-0011`).
//!
//! | Text                      | Id                                     |
//! |---------------------------|----------------------------------------|
//! | option label              | `option-<key>`                         |
//! | option help               | `option-<key>.help`                    |
//! | choice label              | `option-<key>-<value>`                 |
//! | label in a context        | `option-<key>-for-<context>`           |
//! | choice in a context       | `option-<key>-<value>-for-<context>`   |
//! | off/on choice of any key  | `option-toggle-off`, `option-toggle-on`|
//! | start of a clock          | `option-clock-start`, `-host`, `-fixed`|
//! | category (tab, fold)      | `option-category-<key>`                |
//! | any keyed row             | `<prefix>-<key>` ([`keyed`])           |
//!
//! # Quirks
//!
//! 1. A context comes from [`OptionSet::label_context`]: the schema's owner
//!    says which wording a key has, so the lookup never reads the English
//!    label. A contextual id that is missing falls back to the schema's
//!    English label, never to the context-free translation, whose meaning
//!    differs ("Automatic (Europe)" names the region of one game, and
//!    "Automatic" does not).
//! 2. The generic off/on ids apply only to a two-choice option whose keys
//!    are exactly `off` and `on`; a key-specific id still wins.
//! 3. When an option applies is typed ([`ApplyTiming`]), not read from its
//!    help text. The help line is one whole message per timing
//!    (`settings-option-help`), so a translation orders the sentences.
//! 4. Fallback English descriptions keep their own wording, which may
//!    already name a timing ("Applies at the next start."); a catalogued
//!    `.help` attribute leaves the timing to the help line.
//!
//! # Known unknowns
//!
//! * Ids built from two keys can collide in principle (`option-a-b-c` from
//!   key `a-b` and value `c`, or key `a` and value `b-c`). A unit test checks
//!   the shipped Mega Drive schema for collisions; other schemas are checked
//!   only by review.
//!
//! # References
//!
//! * ADR-0023 §6, `docs/adr/0023-i18n-fluent.md`.
//! * Plan r3 §4.1 (UX-B3), issue #1041.
use top_host_api::{EnhancementClass, OptionDef, OptionSet, OptionValue};

/// When a change to an option takes effect, as the help line says it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplyTiming {
    /// Read when the game starts.
    NextStart,
    /// Sent to the session's video output now.
    VideoOutput,
    /// Sent to the running session now.
    Immediately,
}

impl ApplyTiming {
    /// The timing of a schema option, from its typed fields.
    #[must_use]
    pub fn of(option: &OptionDef) -> Self {
        if option.takes_effect_on_load {
            Self::NextStart
        } else if option.enhancement == Some(EnhancementClass::FinalPresentation) {
            Self::VideoOutput
        } else {
            Self::Immediately
        }
    }

    /// The selector key of the timing messages.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::NextStart => "next-start",
            Self::VideoOutput => "video-output",
            Self::Immediately => "immediately",
        }
    }

    /// The timing alone, as one sentence in the interface language.
    #[must_use]
    pub fn sentence(self) -> String {
        top_i18n::t!("settings-option-timing", timing = self.key())
    }
}

/// A schema key as an id part (see the module notes).
#[must_use]
pub fn id_part(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// `id` in the interface language, or `None` when no catalogue has it.
#[must_use]
pub fn lookup(id: &str) -> Option<String> {
    let locale = top_i18n::active();
    locale.has_message(id).then(|| locale.t(id))
}

/// A keyed row's text: `<prefix>-<key>` from the catalogue, else `english`.
#[must_use]
pub fn keyed(prefix: &str, key: &str, english: &str) -> String {
    lookup(&format!("{prefix}-{}", id_part(key))).unwrap_or_else(|| english.to_owned())
}

/// The key that an option has in the catalogue. The start of a clock is the same
/// choice on every system with a clock (ADR-0069 §8), so its text is there once.
fn text_key(option: &OptionDef) -> &str {
    if top_host_api::clock::is_start_key(&option.key) {
        "clock-start"
    } else {
        &option.key
    }
}

/// The message id of an option's label, with its context when it has one.
#[must_use]
pub fn label_id(option: &str, context: Option<&str>) -> String {
    match context {
        Some(context) => format!("option-{}-for-{}", id_part(option), id_part(context)),
        None => format!("option-{}", id_part(option)),
    }
}

/// The message id of a choice's label, with its context when it has one.
#[must_use]
pub fn value_id(option: &str, value: &str, context: Option<&str>) -> String {
    match context {
        Some(context) => format!(
            "option-{}-{}-for-{}",
            id_part(option),
            id_part(value),
            id_part(context)
        ),
        None => format!("option-{}-{}", id_part(option), id_part(value)),
    }
}

/// The message id of a category's label.
#[must_use]
pub fn category_id(category: &str) -> String {
    format!("option-category-{}", id_part(category))
}

fn context<'a>(
    options: Option<&'a dyn OptionSet>,
    key: &str,
    value: Option<&str>,
) -> Option<&'a str> {
    options.and_then(|options| options.label_context(key, value))
}

/// An option's label in the interface language; the schema's English label
/// when the catalogue has none.
#[must_use]
pub fn option_label(options: Option<&dyn OptionSet>, option: &OptionDef) -> String {
    let context = context(options, &option.key, None);
    lookup(&label_id(text_key(option), context)).unwrap_or_else(|| option.label.clone())
}

/// What an option does, in the interface language: its catalogued `.help`,
/// else the schema's description. `None` when the schema has no help of its
/// own (an empty description, or one that repeats the label).
#[must_use]
pub fn option_help(options: Option<&dyn OptionSet>, option: &OptionDef) -> Option<String> {
    let context = context(options, &option.key, None);
    lookup(&format!("{}.help", label_id(text_key(option), context))).or_else(|| {
        let description = option.description.trim_end();
        (!description.is_empty() && description != option.label).then(|| {
            let mut help = description.to_owned();
            // Schema English only: a catalogued help has its own punctuation.
            if !help.ends_with('.') {
                help.push('.');
            }
            help
        })
    })
}

/// A choice's label in the interface language; the schema's English label
/// when the catalogue has none.
#[must_use]
pub fn value_label(
    options: Option<&dyn OptionSet>,
    option: &OptionDef,
    value: &OptionValue,
) -> String {
    // The date differs from system to system, and the schema's label has it.
    if top_host_api::clock::is_start_key(&option.key)
        && let Some((_, date)) = value.label.split_once('(')
    {
        let date = date.trim_end_matches(')');
        return top_i18n::t!("option-clock-start-fixed", date = date);
    }
    let context = context(options, &option.key, Some(&value.key));
    if let Some(text) = lookup(&value_id(text_key(option), &value.key, context)) {
        return text;
    }
    if context.is_none() && is_off_on(option) {
        let generic = if value.key == "on" {
            "option-toggle-on"
        } else {
            "option-toggle-off"
        };
        if let Some(text) = lookup(generic) {
            return text;
        }
    }
    value.label.clone()
}

/// A category's label (a tab or a fold) in the interface language, else
/// `english`.
#[must_use]
pub fn category_label(category: &str, english: &str) -> String {
    lookup(&category_id(category)).unwrap_or_else(|| english.to_owned())
}

/// Whether the option's two choices are exactly `off` and `on` (quirk 2).
fn is_off_on(option: &OptionDef) -> bool {
    let [a, b] = option.values.as_slice() else {
        return false;
    };
    matches!(
        (a.key.as_str(), b.key.as_str()),
        ("off", "on") | ("on", "off")
    )
}

/// The quiet line under an option: what it does and when it applies, as one
/// message, then the global value a game override replaces.
#[must_use]
pub fn help_line(
    options: Option<&dyn OptionSet>,
    option: &OptionDef,
    global: Option<&OptionValue>,
) -> String {
    let timing = ApplyTiming::of(option).key();
    let help = if let Some(description) = option_help(options, option) {
        top_i18n::t!(
            "settings-option-help",
            timing = timing,
            description = description
        )
    } else {
        top_i18n::t!("settings-option-timing", timing = timing)
    };
    match global {
        Some(global) => top_i18n::t!(
            "settings-option-help-global",
            help = help,
            value = value_label(options, option, global)
        ),
        None => help,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::OptionCategory;
    use top_i18n::{LocaleSnapshot, with_locale};

    fn def(key: &str, label: &str, values: &[(&str, &str)]) -> OptionDef {
        OptionDef {
            key: key.into(),
            label: label.into(),
            description: String::new(),
            category: Some("general".into()),
            values: values
                .iter()
                .map(|&(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: values[0].0.into(),
            takes_effect_on_load: true,
            enhancement: None,
        }
    }

    struct Schema(Vec<OptionDef>);

    impl OptionSet for Schema {
        fn categories(&self) -> &[OptionCategory] {
            &[]
        }
        fn schema(&self) -> &[OptionDef] {
            &self.0
        }
        fn value(&self, _key: &str) -> Option<&str> {
            None
        }
    }

    #[test]
    fn ids_are_built_from_keys() {
        assert_eq!(id_part("ngp.lcd.grid"), "ngp-lcd-grid");
        assert_eq!(id_part("HACK-0011"), "hack-0011");
        assert_eq!(label_id("md_board", None), "option-md-board");
        assert_eq!(label_id("shader", Some("ngp")), "option-shader-for-ngp");
        assert_eq!(
            value_id("md_region", "auto", Some("japan")),
            "option-md-region-auto-for-japan"
        );
        assert_eq!(category_id("hacks"), "option-category-hacks");
    }

    #[test]
    fn the_fixed_start_of_a_clock_names_the_date_of_its_system() {
        let rows = [
            (top_session::ngp_option_schema().1, "Fixed (2000-01-01)"),
            (top_session::neogeo_option_schema().1, "Fixed (2026-01-01)"),
        ];
        for (rows, fixed) in rows {
            let row = rows
                .iter()
                .find(|row| top_host_api::clock::is_start_key(&row.key))
                .unwrap();
            let texts = with_locale(&LocaleSnapshot::source(), || {
                let values = row.values.iter().map(|value| value_label(None, row, value));
                std::iter::once(option_label(None, row))
                    .chain(values)
                    .map(|text| text.replace(['\u{2068}', '\u{2069}'], ""))
                    .collect::<Vec<_>>()
            });
            assert_eq!(texts, ["Clock start time", "Host time", fixed]);
        }
    }

    /// Automatic names the region it gave the game, one message per region.
    #[test]
    fn automatic_region_translates_by_its_context() {
        let source = LocaleSnapshot::source();
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let mut settings = top_session::MdSettings::default();
        for (region, context, english) in [
            (None, None, "Automatic"),
            (
                Some(top_core::CdRegion::Japan),
                Some("japan"),
                "Automatic (Japan)",
            ),
            (
                Some(top_core::CdRegion::Usa),
                Some("usa"),
                "Automatic (USA)",
            ),
            (
                Some(top_core::CdRegion::Europe),
                Some("europe"),
                "Automatic (Europe)",
            ),
        ] {
            settings.detect_region(region);
            let options: &dyn OptionSet = &settings;
            let option = settings
                .schema()
                .iter()
                .find(|option| option.key == "md_region")
                .unwrap();
            let id = value_id("md_region", "auto", context);
            let label = |locale| {
                with_locale(locale, || {
                    value_label(Some(options), option, &option.values[0])
                })
            };
            assert_eq!(label(&source), english);
            assert_eq!(label(&pseudo), pseudo.t(&id));
        }
    }

    #[test]
    fn mega_cd_scaling_detail_and_all_choices_use_the_catalogue() {
        let settings = top_session::MdSettings::default();
        let option = settings
            .schema()
            .iter()
            .find(|option| option.key == top_session::MCD_RESOLUTION_KEY)
            .unwrap();
        assert_eq!(option.default, "native");
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let (label, help, choices) = with_locale(&pseudo, || {
            let options: Option<&dyn OptionSet> = Some(&settings);
            (
                option_label(options, option),
                option_help(options, option),
                option
                    .values
                    .iter()
                    .map(|choice| value_label(options, option, choice))
                    .collect::<Vec<_>>(),
            )
        });
        let id = "option-mcd-internal-resolution";
        assert_eq!(label, pseudo.t(id));
        assert_eq!(help, Some(pseudo.t(&format!("{id}.help"))));
        assert_eq!(choices.len(), 3);
        for ((choice, text), key) in option
            .values
            .iter()
            .zip(choices)
            .zip(["native", "2x", "4x"])
        {
            assert_eq!(choice.key, key);
            assert_eq!(text, pseudo.t(&format!("{id}-{key}")));
        }
    }

    /// The Mega Drive schema's option and value ids never collide.
    #[test]
    fn md_schema_ids_are_distinct() {
        for board in [
            top_core::Board::EARLY_NTSC,
            top_core::Board {
                overseas: false,
                ..top_core::Board::EARLY_NTSC
            },
        ] {
            let settings = top_session::MdSettings::new(board, top_core::MdOptions::default());
            let options: &dyn OptionSet = &settings;
            let mut ids = std::collections::BTreeSet::new();
            for option in settings.schema() {
                let context = options.label_context(&option.key, None);
                assert!(ids.insert(label_id(&option.key, context)), "{}", option.key);
                for value in &option.values {
                    let context = options.label_context(&option.key, Some(&value.key));
                    let id = value_id(&option.key, &value.key, context);
                    assert!(ids.insert(id), "{} = {}", option.key, value.key);
                }
            }
        }
    }

    /// A libretro core's option, or any row the catalogue does not know,
    /// shows the schema's English text in every locale, never an id.
    #[test]
    fn unknown_options_fall_back_to_the_schema_text() {
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let mut option = def(
            "core_future_mode",
            "Future mode",
            &[("fast", "Fast path"), ("exact", "Exact path")],
        );
        option.description = "Picks a path".into();
        let schema = Schema(vec![option.clone()]);
        let options: &dyn OptionSet = &schema;
        let shown = with_locale(&pseudo, || {
            (
                option_label(Some(options), &option),
                value_label(Some(options), &option, &option.values[1]),
                option_help(Some(options), &option),
                keyed("settings-bios-slot", "future_slot", "Future BIOS"),
                category_label("future", "Future"),
            )
        });
        assert_eq!(
            shown,
            (
                "Future mode".to_owned(),
                "Exact path".to_owned(),
                Some("Picks a path.".to_owned()),
                "Future BIOS".to_owned(),
                "Future".to_owned(),
            )
        );
    }

    #[test]
    fn known_options_and_generic_toggles_translate() {
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let toggle = def(
            "core_future_toggle",
            "Future toggle",
            &[("off", "Off"), ("on", "On")],
        );
        let region = def(
            "sms_tv",
            "Video standard",
            &[("ntsc", "NTSC"), ("pal", "PAL")],
        );
        assert_eq!(value_label(None, &toggle, &toggle.values[1]), "On");
        let (off, standard, own) = with_locale(&pseudo, || {
            (
                value_label(None, &toggle, &toggle.values[0]),
                option_label(None, &region),
                option_label(None, &toggle),
            )
        });
        assert!(crate::i18n::is_pseudo_text(&off), "{off}");
        assert!(crate::i18n::is_pseudo_text(&standard), "{standard}");
        // The toggle's own label is not catalogued: its English stays.
        assert_eq!(own, "Future toggle");
    }

    /// The help line is one whole message chosen by the typed timing, never
    /// by matching the English help text.
    #[test]
    fn help_line_is_one_message_per_typed_timing() {
        let source = LocaleSnapshot::source();
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let mut option = def("core_future_mode", "Future mode", &[("a", "A"), ("b", "B")]);
        option.description = "Changes apply at the next start.".into();
        // The typed fields say when, whatever the description says.
        option.takes_effect_on_load = false;
        option.enhancement = Some(EnhancementClass::FinalPresentation);
        assert_eq!(ApplyTiming::of(&option), ApplyTiming::VideoOutput);
        let line = with_locale(&source, || help_line(None, &option, None));
        assert_eq!(
            line,
            "Changes apply at the next start. Updates video output."
        );
        option.enhancement = None;
        assert_eq!(ApplyTiming::of(&option), ApplyTiming::Immediately);
        option.description.clear();
        let line = with_locale(&source, || {
            help_line(None, &option, Some(&option.values[1]))
        });
        assert_eq!(line, "Applies immediately. Global: B.");
        option.takes_effect_on_load = true;
        assert_eq!(ApplyTiming::of(&option), ApplyTiming::NextStart);
        assert_eq!(
            with_locale(&source, || ApplyTiming::NextStart.sentence()),
            "Applies at next start."
        );
        // A catalogued option's help and timing come from the catalogue.
        let mut dac = def(
            "dac_profile",
            "DAC profile",
            &[("measured", "Measured"), ("placeholder", "Placeholder")],
        );
        dac.takes_effect_on_load = false;
        dac.enhancement = Some(EnhancementClass::FinalPresentation);
        let english = with_locale(&source, || help_line(None, &dac, None));
        assert_eq!(
            english,
            "Selects the colour table used for video output. Updates video output."
        );
        let shown = with_locale(&pseudo, || help_line(None, &dac, None));
        assert!(crate::i18n::is_pseudo_text(&shown), "{shown}");
        assert!(!shown.contains("Updates video output"), "{shown}");
    }
}
