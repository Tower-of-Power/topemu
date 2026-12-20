// SPDX-License-Identifier: MPL-2.0
//! The `en-XA` pseudo-locale (quirk 4 in the crate documentation).
//!
//! Accented letters show text that bypasses the catalogues; brackets show
//! truncation; the padding shows layouts that cannot take a longer
//! translation. Only Latin-1 and Latin Extended-A letters are used, so the
//! bundled UI fonts cover every glyph. The transform runs on Fluent text
//! elements only: placeables (`{ $count }`) and their values stay intact.
use std::borrow::Cow;

/// How much longer than the source a pseudo string is, in percent. Real
/// translations from English run 30% to 40% longer on short labels.
const LENGTHEN_PERCENT: usize = 35;

/// Accent every ASCII letter that has a covered accented form.
pub(crate) fn accent(text: &str) -> Cow<'_, str> {
    Cow::Owned(text.chars().map(accent_char).collect())
}

fn accent_char(c: char) -> char {
    match c {
        'A' => 'Å',
        'C' => 'Ç',
        'D' => 'Đ',
        'E' => 'É',
        'G' => 'Ĝ',
        'H' => 'Ĥ',
        'I' => 'Î',
        'J' => 'Ĵ',
        'K' => 'Ķ',
        'L' => 'Ļ',
        'N' => 'Ñ',
        'O' => 'Ö',
        'R' => 'Ŕ',
        'S' => 'Š',
        'T' => 'Ţ',
        'U' => 'Û',
        'W' => 'Ŵ',
        'Y' => 'Ý',
        'Z' => 'Ž',
        'a' => 'å',
        'c' => 'ç',
        'd' => 'đ',
        'e' => 'é',
        'g' => 'ĝ',
        'h' => 'ĥ',
        'i' => 'î',
        'j' => 'ĵ',
        'k' => 'ķ',
        'l' => 'ļ',
        'n' => 'ñ',
        'o' => 'ö',
        'r' => 'ŕ',
        's' => 'š',
        't' => 'ţ',
        'u' => 'û',
        'w' => 'ŵ',
        'y' => 'ý',
        'z' => 'ž',
        _ => c,
    }
}

/// Bracket a formatted message and pad it to about 135% of its length.
pub(crate) fn wrap(text: &str) -> String {
    let length = text.chars().count();
    let pad = (length * LENGTHEN_PERCENT).div_ceil(100).max(1);
    let mut out = String::with_capacity(text.len() + pad + 3);
    out.push('[');
    out.push_str(text);
    out.push(' ');
    out.extend(core::iter::repeat_n('~', pad));
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use crate::{LocaleSnapshot, t};

    #[test]
    fn pseudo_text_is_accented_bracketed_and_longer() {
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        assert!(pseudo.is_pseudo());
        assert_eq!(pseudo.t("settings-language-label"), "[Ļåñĝûåĝé ~~~]");
        let source = LocaleSnapshot::source().t("settings-language-label");
        let text = pseudo.t("settings-language-label");
        assert!(text.chars().count() * 100 >= source.chars().count() * 130);
    }

    #[test]
    fn pseudo_keeps_placeables_intact() {
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let text = t!(pseudo => "settings-language-auto", language = "English");
        // The argument is not accented; the surrounding text is.
        assert!(text.contains("English"), "{text}");
        assert!(text.starts_with("[Åûţö"), "{text}");
    }

    #[test]
    fn pseudo_is_deterministic() {
        let a = LocaleSnapshot::for_tag("en-XA").t("settings-done");
        let b = LocaleSnapshot::for_tag("en-XA").t("settings-done");
        assert_eq!(a, b);
    }
}
