// SPDX-License-Identifier: MPL-2.0
//! Installed locales, the persisted language preference and negotiation.

use crate::catalog;

/// The source catalogue's tag. Every other catalogue translates it.
pub const SOURCE_LOCALE: &str = "en-US";
/// The pseudo-locale's tag (see quirk 4 in the crate documentation).
pub const PSEUDO_LOCALE: &str = "en-XA";

/// How far a catalogue has been checked by a fluent speaker.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ReviewStatus {
    /// The source catalogue, written in English by the developers.
    Source,
    /// A complete translation reviewed by a fluent speaker.
    Reviewed,
    /// Machine-assisted or partial; the picker marks it with a badge.
    Preview,
}

/// A catalogue built into this binary.
#[derive(Debug, Eq, Hash, PartialEq)]
pub struct InstalledLocale {
    /// BCP 47 tag, such as `en-US` or `pt-BR`.
    pub tag: &'static str,
    /// The language's own name for itself. Never translated.
    pub endonym: &'static str,
    pub review_status: ReviewStatus,
    /// The catalogue files: `(file name, Fluent source)`.
    pub(crate) files: &'static [(&'static str, &'static str)],
}

/// Catalogues offered in the picker, source first.
static INSTALLED: &[InstalledLocale] = &[
    InstalledLocale {
        tag: SOURCE_LOCALE,
        endonym: "English",
        review_status: ReviewStatus::Source,
        files: catalog::EN_US,
    },
    InstalledLocale {
        tag: "pt-BR",
        endonym: "Português (Brasil)",
        review_status: ReviewStatus::Preview,
        files: catalog::PT_BR,
    },
    InstalledLocale {
        tag: "es",
        endonym: "Español",
        review_status: ReviewStatus::Preview,
        files: catalog::ES,
    },
    InstalledLocale {
        tag: "ja",
        endonym: "日本語",
        review_status: ReviewStatus::Preview,
        files: catalog::JA,
    },
    InstalledLocale {
        tag: "de",
        endonym: "Deutsch",
        review_status: ReviewStatus::Preview,
        files: catalog::DE,
    },
];

/// The pseudo-locale: the source text, transformed when formatted.
static PSEUDO: InstalledLocale = InstalledLocale {
    tag: PSEUDO_LOCALE,
    endonym: "Pseudo-English (en-XA)",
    review_status: ReviewStatus::Preview,
    files: catalog::EN_US,
};

/// The catalogues the Language picker offers, source first. The
/// pseudo-locale is not among them.
#[must_use]
pub fn installed() -> &'static [InstalledLocale] {
    INSTALLED
}

fn every_locale() -> impl Iterator<Item = &'static InstalledLocale> {
    INSTALLED.iter().chain(core::iter::once(&PSEUDO))
}

/// One installed locale (or the pseudo-locale), by its canonical tag.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LocaleId(&'static str);

impl LocaleId {
    /// The source locale, `en-US`.
    pub const SOURCE: Self = Self(SOURCE_LOCALE);
    /// The pseudo-locale, `en-XA`.
    pub const PSEUDO: Self = Self(PSEUDO_LOCALE);

    /// The locale with exactly this tag (ignoring ASCII case, and `_` for
    /// `-`), if it is installed or is the pseudo-locale.
    #[must_use]
    pub fn from_tag(tag: &str) -> Option<Self> {
        let tag = normalize(tag);
        every_locale()
            .find(|locale| locale.tag.eq_ignore_ascii_case(&tag))
            .map(|locale| Self(locale.tag))
    }

    /// The canonical BCP 47 tag.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        self.0
    }

    /// Endonym, review status and catalogue of this locale.
    #[must_use]
    pub fn info(self) -> &'static InstalledLocale {
        every_locale()
            .find(|locale| locale.tag == self.0)
            .unwrap_or(&INSTALLED[0])
    }
}

/// The persisted interface language preference.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LanguageSetting {
    /// Follow the system's preferred language.
    #[default]
    Auto,
    /// One installed locale (or the pseudo-locale).
    Locale(LocaleId),
}

impl LanguageSetting {
    /// Read the config value: empty or `auto` is Auto, an installed tag is
    /// that locale, and anything else (a locale this build does not have)
    /// is Auto.
    #[must_use]
    pub fn from_config(value: &str) -> Self {
        let value = value.trim();
        if value.is_empty() || value.eq_ignore_ascii_case("auto") {
            return Self::Auto;
        }
        LocaleId::from_tag(value).map_or(Self::Auto, Self::Locale)
    }

    /// The config value: empty for Auto, else the locale's tag.
    #[must_use]
    pub const fn config_value(self) -> &'static str {
        match self {
            Self::Auto => "",
            Self::Locale(locale) => locale.tag(),
        }
    }
}

/// `requested` as a BCP 47 tag: a POSIX name such as `pt_BR.UTF-8@euro`
/// becomes `pt-BR`.
fn normalize(requested: &str) -> String {
    let end = requested.find(['.', '@']).unwrap_or(requested.len());
    requested[..end].trim().replace('_', "-")
}

/// The language subtag of a tag: `pt` for `pt-BR`.
pub(crate) fn language_of(tag: &str) -> &str {
    tag.split('-').next().unwrap_or(tag)
}

/// The installed locale `Auto` picks for `requested` (a BCP 47 tag or a
/// POSIX locale name): the exact tag, else the first installed locale with
/// the same language subtag, else `en-US`. Only `Source` and `Reviewed`
/// catalogues take part: a `Preview` translation is opt-in and never chosen
/// on the player's behalf (quirk 6). Never the pseudo-locale.
#[must_use]
pub fn negotiate(requested: &str) -> LocaleId {
    negotiate_among(requested, |locale| {
        locale.review_status != ReviewStatus::Preview
    })
}

/// Like [`negotiate`], over every installed locale, `Preview` ones
/// included: what an explicitly requested tag resolves to.
pub(crate) fn negotiate_any(requested: &str) -> LocaleId {
    negotiate_among(requested, |_| true)
}

fn negotiate_among(requested: &str, eligible: fn(&InstalledLocale) -> bool) -> LocaleId {
    let requested = normalize(requested);
    let candidates = || INSTALLED.iter().filter(move |locale| eligible(locale));
    if let Some(locale) = candidates().find(|locale| locale.tag.eq_ignore_ascii_case(&requested)) {
        return LocaleId(locale.tag);
    }
    let language = language_of(&requested);
    if language.is_empty() {
        return LocaleId::SOURCE;
    }
    candidates()
        .find(|locale| language_of(locale.tag).eq_ignore_ascii_case(language))
        .map_or(LocaleId::SOURCE, |locale| LocaleId(locale.tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiation_prefers_exact_then_language_then_source() {
        assert_eq!(negotiate("en-US"), LocaleId::SOURCE);
        assert_eq!(negotiate("en_GB.UTF-8"), LocaleId::SOURCE);
        assert_eq!(negotiate("en"), LocaleId::SOURCE);
        assert_eq!(negotiate("xx-YY"), LocaleId::SOURCE);
        assert_eq!(negotiate(""), LocaleId::SOURCE);
        assert_eq!(negotiate("C"), LocaleId::SOURCE);
        // Auto never lands on the pseudo-locale.
        assert_eq!(negotiate("en-XA"), LocaleId::SOURCE);
        // Nor on a Preview translation, whose choice is the player's.
        assert_eq!(negotiate("pt-BR"), LocaleId::SOURCE);
        assert_eq!(negotiate("pt_BR.UTF-8"), LocaleId::SOURCE);
        assert_eq!(negotiate("pt"), LocaleId::SOURCE);
        // An explicit tag still finds it, by tag or by language.
        let portuguese = LocaleId::from_tag("pt_br").expect("pt-BR is installed");
        assert_eq!(portuguese.tag(), "pt-BR");
        assert_eq!(negotiate_any("pt-PT"), portuguese);
        assert_eq!(negotiate_any("xx-YY"), LocaleId::SOURCE);
        // The UX-B5 previews: opt-in too, reachable by tag or language.
        for (requested, tag) in [
            ("es-MX", "es"),
            ("es_ES.UTF-8", "es"),
            ("ja_JP.UTF-8", "ja"),
            ("de-AT", "de"),
            ("de_CH", "de"),
        ] {
            assert_eq!(negotiate(requested), LocaleId::SOURCE, "{requested}");
            assert_eq!(negotiate_any(requested).tag(), tag, "{requested}");
        }
    }

    #[test]
    fn config_round_trip() {
        assert_eq!(LanguageSetting::from_config(""), LanguageSetting::Auto);
        assert_eq!(LanguageSetting::from_config("AUTO"), LanguageSetting::Auto);
        assert_eq!(
            LanguageSetting::from_config("tlh-KX"),
            LanguageSetting::Auto
        );
        let source = LanguageSetting::from_config("en_us");
        assert_eq!(source, LanguageSetting::Locale(LocaleId::SOURCE));
        assert_eq!(source.config_value(), "en-US");
        let pseudo = LanguageSetting::from_config("en-XA");
        assert_eq!(pseudo, LanguageSetting::Locale(LocaleId::PSEUDO));
        assert_eq!(LanguageSetting::Auto.config_value(), "");
    }

    #[test]
    fn picker_lists_installed_locales_only() {
        assert_eq!(installed()[0].tag, SOURCE_LOCALE);
        assert_eq!(installed()[0].review_status, ReviewStatus::Source);
        assert!(installed().iter().all(|locale| locale.tag != PSEUDO_LOCALE));
        assert_eq!(LocaleId::PSEUDO.info().tag, PSEUDO_LOCALE);
        let portuguese = installed()
            .iter()
            .find(|locale| locale.tag == "pt-BR")
            .expect("pt-BR is offered");
        assert_eq!(portuguese.review_status, ReviewStatus::Preview);
        assert_eq!(portuguese.endonym, "Português (Brasil)");
        assert_eq!(
            LanguageSetting::from_config("pt-BR").config_value(),
            "pt-BR"
        );
        let tags: Vec<&str> = installed().iter().map(|locale| locale.tag).collect();
        assert_eq!(tags, ["en-US", "pt-BR", "es", "ja", "de"]);
        for (tag, endonym) in [("es", "Español"), ("ja", "日本語"), ("de", "Deutsch")] {
            let locale = LocaleId::from_tag(tag).expect("installed").info();
            assert_eq!(locale.endonym, endonym);
            assert_eq!(locale.review_status, ReviewStatus::Preview);
            assert_eq!(LanguageSetting::from_config(tag).config_value(), tag);
        }
    }
}
