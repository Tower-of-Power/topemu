// SPDX-License-Identifier: MPL-2.0
//! The resolved catalogues for one language, and the per-pass binding.

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;
use unic_langid::LanguageIdentifier;

use crate::FluentArgs;
use crate::locale::{
    InstalledLocale, LanguageSetting, LocaleId, SOURCE_LOCALE, installed, language_of, negotiate,
    negotiate_any,
};
use crate::pseudo;

/// The concurrent memoizer keeps the snapshot `Send + Sync`.
type Bundle = FluentBundle<FluentResource>;

struct Inner {
    setting: LanguageSetting,
    locale: LocaleId,
    /// What Auto resolves to on this system.
    auto: LocaleId,
    /// The fallback chain, most specific first (quirk 2).
    bundles: Vec<Bundle>,
}

/// Immutable resolved catalogues for one language. Cloning shares them.
///
/// The desktop builds one when the Language setting changes and binds it for
/// every UI pass with [`with_locale`]; tests build one for the locale under
/// test.
#[derive(Clone)]
pub struct LocaleSnapshot(Arc<Inner>);

impl fmt::Debug for LocaleSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocaleSnapshot")
            .field("setting", &self.0.setting)
            .field("locale", &self.0.locale.tag())
            .finish_non_exhaustive()
    }
}

pub(crate) fn bundle(locale: &InstalledLocale, pseudo: bool) -> Bundle {
    // The pseudo-locale keeps English plural rules: it is English text.
    let tag = if pseudo { SOURCE_LOCALE } else { locale.tag };
    let language: LanguageIdentifier = tag.parse().unwrap_or_default();
    let mut bundle = Bundle::new_concurrent(vec![language]);
    // Quirk 1: no FSI/PDI marks around placeables.
    bundle.set_use_isolating(false);
    if pseudo {
        bundle.set_transform(Some(pseudo::accent));
    }
    for (_, source) in locale.files {
        // A broken catalogue still yields what parsed; `catalogue_problems`
        // reports the rest and a test keeps the shipped ones clean.
        let resource =
            FluentResource::try_new((*source).to_owned()).unwrap_or_else(|(partial, _)| partial);
        // Duplicate ids keep the first definition; also reported there.
        let _ = bundle.add_resource(resource);
    }
    bundle
}

impl LocaleSnapshot {
    fn build(setting: LanguageSetting, locale: LocaleId, auto: LocaleId) -> Self {
        let info = locale.info();
        let pseudo = locale == LocaleId::PSEUDO;
        let mut bundles = vec![bundle(info, pseudo)];
        if !pseudo {
            let language = language_of(info.tag);
            if let Some(base) = installed()
                .iter()
                .find(|base| base.tag != info.tag && base.tag.eq_ignore_ascii_case(language))
            {
                bundles.push(bundle(base, false));
            }
            if info.tag != SOURCE_LOCALE {
                bundles.push(bundle(LocaleId::SOURCE.info(), false));
            }
        }
        Self(Arc::new(Inner {
            setting,
            locale,
            auto,
            bundles,
        }))
    }

    /// The source catalogue, `en-US`.
    #[must_use]
    pub fn source() -> Self {
        Self::build(
            LanguageSetting::Locale(LocaleId::SOURCE),
            LocaleId::SOURCE,
            LocaleId::SOURCE,
        )
    }

    /// The catalogue for a tag: `en-XA` for the pseudo-locale, an installed
    /// tag exactly, else the installed locale with its language, `Preview`
    /// translations included (an explicit request, not Auto; quirk 6).
    #[must_use]
    pub fn for_tag(tag: &str) -> Self {
        let locale = LocaleId::from_tag(tag).unwrap_or_else(|| negotiate_any(tag));
        Self::build(LanguageSetting::Locale(locale), locale, LocaleId::SOURCE)
    }

    /// Resolve a setting against the system's preferred locale.
    #[must_use]
    pub fn resolve(setting: LanguageSetting) -> Self {
        Self::resolve_with_system(setting, sys_locale::get_locale().as_deref())
    }

    /// Resolve a setting against a given system locale, for tests and for
    /// hosts that read the system locale themselves.
    #[must_use]
    pub fn resolve_with_system(setting: LanguageSetting, system: Option<&str>) -> Self {
        let auto = system.map_or(LocaleId::SOURCE, negotiate);
        let locale = match setting {
            LanguageSetting::Auto => auto,
            LanguageSetting::Locale(locale) => locale,
        };
        Self::build(setting, locale, auto)
    }

    /// The setting this snapshot was resolved from.
    #[must_use]
    pub fn setting(&self) -> LanguageSetting {
        self.0.setting
    }

    /// The locale the text comes from (Auto already resolved).
    #[must_use]
    pub fn locale(&self) -> LocaleId {
        self.0.locale
    }

    /// The locale Auto resolves to on this system, for the picker's Auto
    /// entry. `en-US` for snapshots not built from the system locale.
    #[must_use]
    pub fn auto_locale(&self) -> LocaleId {
        self.0.auto
    }

    /// Whether this is the `en-XA` pseudo-locale.
    #[must_use]
    pub fn is_pseudo(&self) -> bool {
        self.0.locale == LocaleId::PSEUDO
    }

    /// Whether both handles share the same catalogues (a cheap identity
    /// check, used to skip work when nothing changed).
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Whether any bundle in the chain has `id` (`message` or
    /// `message.attribute`).
    #[must_use]
    pub fn has_message(&self, id: &str) -> bool {
        self.0
            .bundles
            .iter()
            .any(|bundle| pattern(bundle, id).is_some())
    }

    /// Format `id` (`message` or `message.attribute`) with optional
    /// arguments, walking the fallback chain. An unknown id formats as itself
    /// (quirk 3).
    #[must_use]
    pub fn format(&self, id: &str, args: Option<&FluentArgs<'_>>) -> String {
        for bundle in &self.0.bundles {
            if let Some(pattern) = pattern(bundle, id) {
                let mut errors = Vec::new();
                let text = bundle.format_pattern(pattern, args, &mut errors);
                return if self.is_pseudo() {
                    pseudo::wrap(&text)
                } else {
                    text.into_owned()
                };
            }
        }
        id.to_owned()
    }

    /// Format `id` without arguments.
    #[must_use]
    pub fn t(&self, id: &str) -> String {
        self.format(id, None)
    }
}

fn pattern<'b>(bundle: &'b Bundle, id: &str) -> Option<&'b fluent_syntax::ast::Pattern<&'b str>> {
    let (message, attribute) = match id.split_once('.') {
        Some((message, attribute)) => (message, Some(attribute)),
        None => (id, None),
    };
    let message = bundle.get_message(message)?;
    match attribute {
        None => message.value(),
        Some(attribute) => message
            .get_attribute(attribute)
            .map(|attribute| attribute.value()),
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<LocaleSnapshot>> = const { RefCell::new(None) };
    static SOURCE: LocaleSnapshot = LocaleSnapshot::source();
}

/// Run `f` with `locale` bound to this thread, restoring the previous
/// binding afterwards (also when `f` panics). The desktop wraps each UI
/// pass in it, so every [`t!`](crate::t) in the pass sees one language.
#[must_use]
pub fn with_locale<R>(locale: &LocaleSnapshot, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<LocaleSnapshot>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            let _ = ACTIVE.try_with(|active| *active.borrow_mut() = previous);
        }
    }
    let previous = ACTIVE.with(|active| active.replace(Some(locale.clone())));
    let _restore = Restore(previous);
    f()
}

/// The snapshot bound by [`with_locale`], or `en-US` when none is.
#[must_use]
pub fn active() -> LocaleSnapshot {
    ACTIVE
        .with(|active| active.borrow().clone())
        .unwrap_or_else(|| SOURCE.with(LocaleSnapshot::clone))
}

fn with_active<R>(f: impl FnOnce(&LocaleSnapshot) -> R) -> R {
    ACTIVE.with(|active| match &*active.borrow() {
        Some(locale) => f(locale),
        None => SOURCE.with(f),
    })
}

/// Format `id` in the active locale. [`t!`](crate::t) expands to this.
#[must_use]
pub fn tr(id: &str) -> String {
    with_active(|locale| locale.format(id, None))
}

/// Format `id` with arguments in the active locale.
#[must_use]
pub fn tr_args(id: &str, args: &FluentArgs<'_>) -> String {
    with_active(|locale| locale.format(id, Some(args)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send_sync<T: Send + Sync>() {}

    #[test]
    fn snapshot_is_shareable() {
        send_sync::<LocaleSnapshot>();
    }

    #[test]
    fn auto_resolves_against_the_system() {
        let auto = LocaleSnapshot::resolve_with_system(LanguageSetting::Auto, Some("pt_BR.UTF-8"));
        assert_eq!(auto.setting(), LanguageSetting::Auto);
        // pt-BR is installed but a Preview: Auto falls back to en-US.
        assert_eq!(auto.locale(), LocaleId::SOURCE);
        let none = LocaleSnapshot::resolve_with_system(LanguageSetting::Auto, None);
        assert_eq!(none.locale(), LocaleId::SOURCE);
    }

    #[test]
    fn auto_skips_preview_locales_but_an_explicit_choice_selects_them() {
        let portuguese = LocaleId::from_tag("pt-BR").expect("pt-BR is installed");
        assert_eq!(
            portuguese.info().review_status,
            crate::ReviewStatus::Preview
        );
        let auto = LocaleSnapshot::resolve_with_system(LanguageSetting::Auto, Some("pt_BR.UTF-8"));
        assert_eq!(auto.locale(), LocaleId::SOURCE);
        assert_eq!(auto.auto_locale(), LocaleId::SOURCE);
        assert_eq!(auto.t("settings-language-label"), "Language");

        let chosen = LocaleSnapshot::resolve_with_system(
            LanguageSetting::Locale(portuguese),
            Some("pt_BR.UTF-8"),
        );
        assert_eq!(chosen.locale(), portuguese);
        assert_eq!(chosen.auto_locale(), LocaleId::SOURCE);
        assert_eq!(chosen.t("settings-language-label"), "Idioma");
        assert_eq!(
            crate::t!(chosen => "shell-chip-game-count", count = 0),
            "Nenhum jogo"
        );
        assert_eq!(
            crate::t!(chosen => "shell-chip-game-count", count = 1),
            "1 jogo"
        );
        assert_eq!(
            crate::t!(chosen => "shell-chip-game-count", count = 5),
            "5 jogos"
        );
        // The product name is a term shared with the source.
        assert_eq!(chosen.t("dialog-about-title"), "Sobre o TopEmu");

        // An explicit tag picks the Preview catalogue, by tag or language.
        assert_eq!(LocaleSnapshot::for_tag("pt-BR").locale(), portuguese);
        assert_eq!(LocaleSnapshot::for_tag("pt_PT").locale(), portuguese);
        assert_eq!(
            LocaleSnapshot::resolve_with_system(
                LanguageSetting::from_config("pt-BR"),
                Some("en_US.UTF-8")
            )
            .locale(),
            portuguese
        );
    }

    #[test]
    fn formats_messages_attributes_and_arguments() {
        let source = LocaleSnapshot::source();
        assert_eq!(source.t("settings-language-label"), "Language");
        assert_eq!(
            crate::t!(source => "settings-language-auto", language = "English"),
            "Auto (English)"
        );
        assert!(source.has_message("settings-language-label.tooltip"));
        assert!(!source.t("settings-language-label.tooltip").is_empty());
        // Quirk 3: a missing id shows itself.
        assert_eq!(source.t("no-such-message"), "no-such-message");
        // Quirk 1: no bidi isolation marks.
        let auto = crate::t!(source => "settings-language-auto", language = "English");
        assert!(!auto.contains(['\u{2068}', '\u{2069}']));
    }

    #[test]
    fn binding_is_scoped_and_restored() {
        assert_eq!(crate::t!("settings-language-label"), "Language");
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let inside = with_locale(&pseudo, || {
            assert!(active().is_pseudo());
            crate::t!("settings-language-label")
        });
        assert_ne!(inside, "Language");
        assert!(inside.starts_with('[') && inside.ends_with(']'));
        assert!(!active().is_pseudo());
        assert_eq!(crate::t!("settings-language-label"), "Language");
    }

    #[test]
    fn binding_is_restored_after_a_panic() {
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = with_locale(&pseudo, || -> u8 { panic!("in a pass") });
        }));
        assert!(result.is_err());
        assert!(!active().is_pseudo());
    }
}
