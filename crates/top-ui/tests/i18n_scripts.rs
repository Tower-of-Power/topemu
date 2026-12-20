// SPDX-License-Identifier: MPL-2.0
//! Script coverage with the fixed font set (UX-B5, #1043; ADR-0023).
//!
//! `top-ui` draws with a fixed set of faces: IBM Plex Sans (regular and
//! semibold) and IBM Plex Mono, each followed by IBM Plex Sans JP for kana
//! and kanji. These tests install exactly that set, with no system font,
//! and lay out every message of every installed locale in each face:
//!
//! * the formatted text never holds U+FFFD, every visible character has a
//!   glyph in the face or its Japanese fallback, and the galley is not empty;
//! * each locale really draws its own catalogue, not the English fallback;
//! * what the fixed set lacks (Hangul, Simplified Chinese, Arabic) is what
//!   the desktop's CJK fallbacks and font packs cover, and RTL stays out of
//!   scope (U-3220);
//! * control, format, replacement and unsupported characters lay out and
//!   format without a panic.
//!
//! German layout bounds share the scene fixtures of `i18n_pseudo.rs` and
//! live there, beside the pseudo-locale bounds.
use egui::{Color32, FontId};
use top_i18n::{FluentArgs, LocaleSnapshot, installed, source_message_ids};
use top_ui::design::text;

/// Every installed locale, in picker order.
const LOCALES: [&str; 5] = ["en-US", "pt-BR", "es", "ja", "de"];

/// Message attributes: `source_message_ids` lists message values only.
const ATTRIBUTES: [&str; 1] = ["settings-language-label.tooltip"];

/// Wrapped layouts use a narrow column, so long words and CJK runs wrap.
const COLUMN: f32 = 160.;

/// The three text faces, at body size.
fn faces() -> [(&'static str, FontId); 3] {
    [
        ("regular", text::regular(text::BASE)),
        ("semibold", text::semibold(text::BASE)),
        ("mono", FontId::monospace(text::BASE)),
    ]
}

/// Runs `draw` in an egui pass with the fixed font set and nothing else.
fn with_fonts(draw: impl FnMut(&mut egui::Ui)) {
    let ctx = egui::Context::default();
    top_ui::install_fonts(&ctx);
    // `set_fonts` takes effect at the start of the next pass.
    ctx.run_ui(egui::RawInput::default(), |_| {})
        .drop_without_applying_deltas();
    ctx.run_ui(egui::RawInput::default(), draw)
        .drop_without_applying_deltas();
}

/// Every id the catalogues format: message values, then attributes.
fn ids() -> Vec<&'static str> {
    let mut ids = source_message_ids();
    ids.extend(ATTRIBUTES);
    ids
}

/// The problems of one formatted string in one face.
fn check_text(painter: &egui::Painter, what: &str, words: &str, out: &mut Vec<String>) {
    if words.contains('\u{FFFD}') {
        out.push(format!("{what}: U+FFFD in {words:?}"));
    }
    if words.trim().is_empty() {
        out.push(format!("{what}: empty"));
        return;
    }
    for (face, font) in faces() {
        let missing: String = words
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control())
            .filter(|&c| !painter.fonts_mut(|fonts| fonts.has_glyph(&font, c)))
            .collect();
        if !missing.is_empty() {
            out.push(format!("{what} ({face}): no glyph for {missing:?}"));
        }
        let line = painter.layout_no_wrap(words.to_owned(), font.clone(), Color32::WHITE);
        if line.rows.is_empty() || line.size().x <= 0. {
            out.push(format!("{what} ({face}): empty galley for {words:?}"));
        }
        let wrapped = painter.layout(words.to_owned(), font, Color32::WHITE, COLUMN);
        if wrapped.rows.is_empty() || wrapped.size().y < line.size().y - 0.5 {
            out.push(format!("{what} ({face}): wrapping lost rows of {words:?}"));
        }
    }
}

#[test]
fn the_installed_locales_are_the_ones_checked_here() {
    let tags: Vec<&str> = installed().iter().map(|locale| locale.tag).collect();
    assert_eq!(tags, LOCALES, "add a new locale to LOCALES");
}

#[test]
fn every_message_lays_out_in_every_locale_with_the_fixed_fonts() {
    let ids = ids();
    assert!(ids.len() > 1000, "{} ids", ids.len());
    let mut problems = Vec::new();
    with_fonts(|ui| {
        let painter = ui.painter();
        for tag in LOCALES {
            let locale = LocaleSnapshot::for_tag(tag);
            assert_eq!(locale.locale().tag(), tag);
            for id in &ids {
                assert!(locale.has_message(id), "{tag}: {id}");
                let what = format!("{tag} {id}");
                check_text(painter, &what, &locale.t(id), &mut problems);
            }
        }
    });
    let shown: Vec<&String> = problems.iter().take(40).collect();
    assert!(
        problems.is_empty(),
        "{} problems: {shown:#?}",
        problems.len()
    );
}

#[test]
fn each_locale_draws_its_own_catalogue() {
    for (tag, title, done) in [
        ("en-US", "Settings", "Done"),
        ("pt-BR", "Configurações", "Concluído"),
        ("es", "Ajustes", "Hecho"),
        ("ja", "設定", "完了"),
        ("de", "Einstellungen", "Fertig"),
    ] {
        let locale = LocaleSnapshot::for_tag(tag);
        assert_eq!(locale.t("settings-title"), title, "{tag}");
        assert_eq!(locale.t("settings-done"), done, "{tag}");
    }
    // Arguments and plural selectors format in each language's own words.
    let mut args = FluentArgs::new();
    args.set("number", 2);
    for (tag, player) in [
        ("en-US", "Player 2"),
        ("es", "Jugador 2"),
        ("ja", "プレイヤー2"),
        ("de", "Spieler 2"),
    ] {
        let locale = LocaleSnapshot::for_tag(tag);
        assert_eq!(
            locale.format("controls-player-title", Some(&args)),
            player,
            "{tag}"
        );
    }
}

/// Japanese draws from the bundled JP face in every text family; what the
/// fixed set does not cover is left to the desktop's CJK fallbacks and
/// verified font packs (Korean, Simplified Chinese) or is out of scope
/// (Arabic, U-3220).
#[test]
fn the_fixed_set_covers_kana_and_kanji_but_not_hangul_hanzi_or_arabic() {
    with_fonts(|ui| {
        let painter = ui.painter();
        for (face, font) in faces() {
            let has = |c: char| painter.fonts_mut(|fonts| fonts.has_glyph(&font, c));
            for c in ['あ', 'ア', '設', '定', 'ー', '「', '（', 'ß', 'ñ', '¿', '„'] {
                assert!(has(c), "{face}: {c:?}");
            }
            // Hangul, a Simplified-only hanzi and Arabic.
            for c in ['한', '设', 'ا'] {
                assert!(!has(c), "{face}: {c:?} is in the fixed set now");
            }
        }
    });
}

/// Strings no catalogue holds but data can: control and format
/// characters, the replacement character, scripts the fixed set lacks,
/// emoji, combining marks, private use and the last code point.
const HOSTILE: [&str; 14] = [
    "",
    "\u{0}\u{7}\u{8}\u{1b}[0m\u{7f}",
    "\t\r\n\u{b}\u{c}\u{85}",
    "\u{FFFD}",
    "\u{2068}isolated\u{2069}",
    "\u{202E}overridden\u{202C}",
    "\u{200B}\u{200D}\u{FEFF}",
    "e\u{301}\u{301}\u{301}",
    "한국어 设置 العربية עברית",
    "🎮👾",
    "\u{E000}\u{F8FF}",
    "\u{10FFFF}",
    "設定設定設定設定設定設定設定設定設定設定設定設定設定設定設定設定",
    "Donaudampfschifffahrtsgesellschaftskapitänsmützenabzeichen",
];

#[test]
fn control_and_fallback_characters_never_panic() {
    with_fonts(|ui| {
        for words in HOSTILE {
            for (_, font) in faces() {
                let painter = ui.painter();
                let line = painter.layout_no_wrap(words.to_owned(), font.clone(), Color32::WHITE);
                let wrapped =
                    painter.layout(words.to_owned(), font.clone(), Color32::WHITE, COLUMN);
                if !words.is_empty() {
                    assert!(!line.rows.is_empty(), "{words:?}");
                    assert!(!wrapped.rows.is_empty(), "{words:?}");
                }
                assert!(line.size().x.is_finite() && wrapped.size().y.is_finite());
                ui.label(egui::RichText::new(words).font(font));
            }
        }
    });
    // Data passed into a message comes out whole in every locale.
    for tag in LOCALES {
        let locale = LocaleSnapshot::for_tag(tag);
        for words in HOSTILE {
            let mut args = FluentArgs::new();
            args.set("player", words);
            args.set("other", words);
            let text = locale.format("controls-swap-for", Some(&args));
            assert!(text.contains(words), "{tag}: {words:?} in {text:?}");
        }
    }
}
