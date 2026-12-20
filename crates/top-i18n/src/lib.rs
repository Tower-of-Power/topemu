// SPDX-License-Identifier: MPL-2.0
//! Interface translation for the desktop host (ADR-0023).
//!
//! # Overview
//!
//! Product text lives in Project Fluent catalogues under `locales/<tag>/`,
//! one file per surface (`shell.ftl`, `library.ftl`, `settings.ftl`, ...).
//! `en-US` is the source of truth: every other catalogue translates it, and
//! a message missing from a translation falls back to it. The catalogues are
//! embedded at build time, so a build always carries the text it shows.
//!
//! The crate is host-only. `top-core`, `top-runtime` and every crate below
//! them never depend on it (`tools/arch_lint.py`); option schemas from the
//! core stay English and are translated where the UI draws them.
//!
//! # API
//!
//! * [`LanguageSetting`] is the persisted preference: `Auto` (follow the
//!   system) or one installed [`LocaleId`].
//! * [`LocaleSnapshot`] is an immutable, cheaply cloned handle on the
//!   resolved catalogues. The desktop owns one and rebuilds it only when the
//!   setting changes, so switching language needs no restart.
//! * [`with_locale`] binds a snapshot to the current thread for one UI pass;
//!   [`t!`] (and [`tr`] / [`tr_args`]) formats against the bound snapshot,
//!   or against `en-US` when none is bound. `t!(locale => "id")` formats
//!   against an explicit snapshot instead.
//!
//! # Quirks
//!
//! 1. Bidi isolation is off (`set_use_isolating(false)`). egui 0.37 has no
//!    bidirectional layout, and the FSI/PDI marks Fluent puts around
//!    placeables would reach `AccessKit` names and glyph coverage checks as
//!    invisible characters. Revisit when a right-to-left locale ships.
//! 2. The fallback chain is walked bundle by bundle: the selected locale,
//!    then an installed locale named by its bare language subtag (when it
//!    differs), then `en-US`. A message is taken whole from the first bundle
//!    that has it; a translation never mixes with the source within one
//!    message.
//! 3. An id found in no bundle formats as the id itself, so a missing
//!    message is visible in every locale instead of rendering empty.
//! 4. `en-XA` is a deterministic pseudo-locale built from `en-US`: letters
//!    are accented and the text is bracketed and lengthened by about 35%
//!    (`[Šéţţîñĝš ~~~]`). Placeables such as `{ $count }` are left intact.
//!    It is selectable through the config (`language = "en-XA"`) and
//!    [`LocaleSnapshot::for_tag`], never offered in the picker.
//! 5. Fluent variable names must be Rust identifiers (`$game_title`, not
//!    `$game-title`), because [`t!`] takes them as `key = value` pairs.
//! 6. `Auto` negotiates the first system locale against the installed set:
//!    exact tag first, then the language subtag (`pt` and `pt-PT` pick
//!    `pt-BR` when it is the only Portuguese catalogue), then `en-US`.
//!
//! # Known unknowns
//!
//! * The plural and number formatting of Fluent's built-in `NUMBER` for
//!   locales other than `en-US` is untested until the first translation
//!   lands (UX-B3).
//!
//! # References
//!
//! * ADR-0023, `docs/adr/0023-i18n-fluent.md`.
//! * Project Fluent syntax guide, <https://projectfluent.org/fluent/guide/>.
//! * `fluent-bundle` 0.16 API: `concurrent::FluentBundle::new_concurrent`,
//!   `set_use_isolating`, `set_transform`, `format_pattern`.
//! * `sys-locale` 0.3 `get_locale`.

mod catalog;
mod locale;
mod pseudo;
mod snapshot;

pub use catalog::{catalogue_problems, source_message_ids};
pub use fluent_bundle::{FluentArgs, FluentValue};
pub use locale::{
    InstalledLocale, LanguageSetting, LocaleId, PSEUDO_LOCALE, ReviewStatus, SOURCE_LOCALE,
    installed, negotiate,
};
pub use snapshot::{LocaleSnapshot, active, tr, tr_args, with_locale};

/// Format a message from the catalogues.
///
/// * `t!("id")` and `t!("id", key = value, ...)` use the snapshot bound by
///   [`with_locale`] (or `en-US`).
/// * `t!(locale => "id")` and `t!(locale => "id", key = value, ...)` use an
///   explicit [`LocaleSnapshot`].
///
/// `"id.attribute"` selects a message attribute. Keys are Fluent variable
/// names; values are anything that converts into a [`FluentValue`]
/// (strings and numbers). The result is an owned `String`, ready for egui.
#[macro_export]
macro_rules! t {
    ($locale:expr => $id:expr $(,)?) => {
        $locale.format($id, ::core::option::Option::None)
    };
    ($locale:expr => $id:expr, $($key:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::FluentArgs::new();
        $(args.set(::core::stringify!($key), $value);)+
        $locale.format($id, ::core::option::Option::Some(&args))
    }};
    ($id:expr $(,)?) => {
        $crate::tr($id)
    };
    ($id:expr, $($key:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::FluentArgs::new();
        $(args.set(::core::stringify!($key), $value);)+
        $crate::tr_args($id, &args)
    }};
}
