// SPDX-License-Identifier: MPL-2.0
//! Interface translation helpers (ADR-0023).
//!
//! * [`language_picker`]: the Language control of the Settings footer and the
//!   first-run screen.
//! * [`paint_text`]: `Painter::text` for product text. Painted text has no
//!   `AccessKit` node, so the pseudo-locale report could not see a literal
//!   left in it; this helper records what it paints while
//!   [`record_painted`] is active.
//!
//! The locale itself is bound per pass by [`UiBridge::run`](crate::UiBridge),
//! which the host feeds with [`UiBridge::set_locale`](crate::UiBridge).
use std::cell::RefCell;

use egui::{Align2, Color32, ComboBox, FontId, Painter, Pos2, Rect, Ui};
use top_i18n::{LanguageSetting, LocaleId, ReviewStatus, installed, t};

pub use top_i18n::LocaleSnapshot;

/// What the picker shows for one choice. Auto names the language it
/// resolves to; a preview translation carries its badge.
pub(crate) fn choice_name(choice: LanguageSetting, auto: LocaleId) -> String {
    match choice {
        LanguageSetting::Auto => t!("settings-language-auto", language = auto.info().endonym),
        LanguageSetting::Locale(locale) => {
            let info = locale.info();
            if info.review_status == ReviewStatus::Preview && locale != LocaleId::PSEUDO {
                format!("{} · {}", info.endonym, t!("settings-language-preview"))
            } else {
                info.endonym.to_owned()
            }
        }
    }
}

/// The line explaining a preview translation, while `locale` is one: a
/// machine-assisted draft no fluent speaker has reviewed yet. `None` for
/// source and reviewed catalogues and for the pseudo-locale.
pub(crate) fn preview_note(locale: LocaleId) -> Option<String> {
    (locale.info().review_status == ReviewStatus::Preview && locale != LocaleId::PSEUDO)
        .then(|| t!("settings-language-preview-note"))
}

/// The Language control: its label and a combo box with Auto and every
/// installed locale. The current choice is the active snapshot's setting.
/// Returns the new setting when the player picks a different one; the host
/// saves it and hands the bridge a new snapshot, so the next pass draws in
/// the new language.
///
/// `id_salt` keeps the combo box's state apart from other pickers; the id
/// never depends on the (translated) label.
pub fn language_picker(ui: &mut Ui, id_salt: &str) -> Option<LanguageSetting> {
    let active = top_i18n::active();
    let current = active.setting();
    let auto = active.auto_locale();
    let mut choices = vec![LanguageSetting::Auto];
    choices.extend(
        installed()
            .iter()
            .filter_map(|locale| LocaleId::from_tag(locale.tag))
            .map(LanguageSetting::Locale),
    );
    // A locale chosen in the config but not offered (the pseudo-locale)
    // still shows as the current choice.
    if !choices.contains(&current) {
        choices.push(current);
    }
    let mut chosen = current;
    // While a preview translation is active, the tooltip says what that is.
    let mut tooltip = t!("settings-language-label.tooltip");
    if let Some(note) = preview_note(active.locale()) {
        tooltip.push('\n');
        tooltip.push_str(&note);
    }
    // Laid out like the View selector beside it (UX-A1): a quiet label,
    // then the combo box it names.
    let label = ui.label(crate::design::text::help(t!("settings-language-label")));
    let response = ComboBox::from_id_salt(("language picker", id_salt))
        .selected_text(choice_name(current, auto))
        .show_ui(ui, |ui| {
            for choice in choices {
                ui.selectable_value(&mut chosen, choice, choice_name(choice, auto));
            }
        })
        .response
        .labelled_by(label.id)
        .on_hover_text(tooltip);
    crate::design::focus_ring(ui, &response);
    (chosen != current).then_some(chosen)
}

thread_local! {
    static PAINTED: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// [`Painter::text`] for product text: paints exactly as it does, and
/// records the string while [`record_painted`] is active on this thread.
#[allow(
    clippy::must_use_candidate,
    reason = "painting return rect is often ignored by callers"
)]
pub fn paint_text(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    text: impl Into<String>,
    font_id: FontId,
    color: Color32,
) -> Rect {
    let text = text.into();
    PAINTED.with(|painted| {
        if let Some(log) = painted.borrow_mut().as_mut() {
            log.push(text.clone());
        }
    });
    painter.text(pos, anchor, text, font_id, color)
}

/// Run `f` and return what it painted through [`paint_text`], in order.
/// Nested recordings each see their own strings.
#[must_use]
pub fn record_painted<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
    struct Restore(Option<Vec<String>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let outer = self.0.take();
            let _ = PAINTED.try_with(|painted| *painted.borrow_mut() = outer);
        }
    }
    let outer = PAINTED.with(|painted| painted.replace(Some(Vec::new())));
    let restore = Restore(outer);
    let result = f();
    let painted = PAINTED
        .with(|painted| painted.borrow_mut().take())
        .unwrap_or_default();
    drop(restore);
    (result, painted)
}

/// Whether `text` looks like `en-XA` pseudo-locale output: bracketed, with
/// the padding the pseudo-locale adds. Text that came from a catalogue
/// passes in `en-XA`; an English literal does not.
#[must_use]
pub fn is_pseudo_text(text: &str) -> bool {
    let text = text.trim();
    text.starts_with('[') && text.ends_with("~]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pseudo_text_detection() {
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        assert!(is_pseudo_text(&pseudo.t("settings-done")));
        assert!(!is_pseudo_text("Done"));
        assert!(!is_pseudo_text("[1]"));
    }

    #[test]
    fn painted_text_is_recorded_only_while_recording() {
        let mut bridge = crate::UiBridge::default();
        let input = || crate::UiInput {
            size: [64, 32],
            scale: 1.,
            time: 0.,
            focused: true,
        };
        let paint = |ui: &mut Ui, text: &str| {
            paint_text(
                ui.painter(),
                Pos2::ZERO,
                Align2::LEFT_TOP,
                text,
                FontId::default(),
                Color32::WHITE,
            );
        };
        let ((), painted) = record_painted(|| {
            bridge
                .run(input(), [], |ui| paint(ui, "Painted"))
                .textures
                .clear();
        });
        let ((), nested) = record_painted(|| {
            let ((), inner) = record_painted(|| {
                bridge
                    .run(input(), [], |ui| paint(ui, "Inner"))
                    .textures
                    .clear();
            });
            assert!(inner.iter().all(|text| text == "Inner"));
        });
        bridge
            .run(input(), [], |ui| paint(ui, "Unrecorded"))
            .textures
            .clear();
        // egui may run a pass more than once; every run paints the string.
        assert!(!painted.is_empty());
        assert!(painted.iter().all(|text| text == "Painted"));
        assert!(nested.is_empty());
    }
}
