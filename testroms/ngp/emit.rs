// SPDX-License-Identifier: MPL-2.0
//! Encodings for fixture forms rejected by AS. See the qualification README.

/// Transfer WA between the current bank and the low word of the previous bank.
/// Toshiba CPU900H-42, -45 and -158 specify the extended word prefix, the
/// previous-bank register code, and the two LD directions respectively.
pub const fn ld_wa_previous(to_previous: bool) -> [u8; 3] {
    let direction = if to_previous { 0x98 } else { 0x88 };
    [0xd7, 0xd0, direction]
}

#[cfg(test)]
mod tests {
    use super::ld_wa_previous;

    #[test]
    fn previous_bank_low_word_matches_toshiba_vectors() {
        // Compare whole instructions. D2 would select the upper word (QWA').
        assert_eq!(ld_wa_previous(true), [215, 208, 152]);
        assert_eq!(ld_wa_previous(false), [215, 208, 136]);
    }
}
