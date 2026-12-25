// SPDX-License-Identifier: MPL-2.0
//! Keys of the keyboard \[3]\[4] (quirk 87): the code that each one sends and a
//! stable name for settings.

use top_state::Pod;

/// Control.
pub const CTRL: u8 = 0x52;
/// Shift. The two keys have the same code.
pub const SHIFT: u8 = 0x53;
/// Alt.
pub const ALT: u8 = 0x5c;

/// Every key, as runs: the code of the first key and the names of the keys with
/// the codes that follow.
const RUNS: [(u8, &[&str]); 12] = [
    // The rows of the main part, from the top left.
    (
        0x01,
        &[
            "escape",
            "digit-1",
            "digit-2",
            "digit-3",
            "digit-4",
            "digit-5",
            "digit-6",
            "digit-7",
            "digit-8",
            "digit-9",
            "digit-0",
            "minus",
            "caret",
            "yen",
            "backspace",
        ],
    ),
    (
        0x10,
        &[
            "tab",
            "q",
            "w",
            "e",
            "r",
            "t",
            "y",
            "u",
            "i",
            "o",
            "p",
            "at",
            "bracket-left",
            "return",
        ],
    ),
    (
        0x1e,
        &[
            "a",
            "s",
            "d",
            "f",
            "g",
            "h",
            "j",
            "k",
            "l",
            "semicolon",
            "colon",
            "bracket-right",
        ],
    ),
    (
        0x2a,
        &[
            "z",
            "x",
            "c",
            "v",
            "b",
            "n",
            "m",
            "comma",
            "period",
            "slash",
            "underscore",
            "space",
        ],
    ),
    // The number pad.
    (
        0x36,
        &[
            "pad-times",
            "pad-divide",
            "pad-plus",
            "pad-minus",
            "pad-7",
            "pad-8",
            "pad-9",
            "pad-equals",
            "pad-4",
            "pad-5",
            "pad-6",
        ],
    ),
    (
        0x42,
        &[
            "pad-1",
            "pad-2",
            "pad-3",
            "pad-enter",
            "pad-0",
            "pad-point",
            "insert",
        ],
    ),
    (0x4a, &["pad-000", "delete"]),
    (
        0x4d,
        &["up", "home", "left", "down", "right", "control", "shift"],
    ),
    // The keys around the space bar and the function keys.
    (
        0x55,
        &[
            "capitals",
            "hiragana",
            "no-conversion",
            "conversion",
            "kana-kanji",
            "katakana",
            "pf-12",
            "alt",
            "pf-1",
            "pf-2",
            "pf-3",
            "pf-4",
            "pf-5",
            "pf-6",
            "pf-7",
            "pf-8",
            "pf-9",
            "pf-10",
        ],
    ),
    (0x69, &["pf-11"]),
    (
        0x6b,
        &["dictionary", "word-delete", "word-add", "page-back"],
    ),
    (
        0x70,
        &[
            "page-forward",
            "width",
            "cancel",
            "execute",
            "pf-13",
            "pf-14",
            "pf-15",
            "pf-16",
            "pf-17",
            "pf-18",
            "pf-19",
            "pf-20",
            "break",
            "copy",
        ],
    ),
];

/// One bit for each code that has a key.
const PRESENT: u128 = {
    let mut set = 0;
    let mut run = 0;
    while run < RUNS.len() {
        let (first, names) = RUNS[run];
        set |= ((1 << names.len()) - 1) << first;
        run += 1;
    }
    set
};

/// Every key by its code, with its name.
pub fn keys() -> impl Iterator<Item = (u8, &'static str)> {
    RUNS.into_iter()
        .flat_map(|(first, names)| (first..).zip(names.iter().copied()))
}

/// The keyboard has a key with this code.
#[must_use]
pub const fn is_key(code: u8) -> bool {
    code < 0x80 && PRESENT >> code & 1 != 0
}

/// The keys that the player holds, a bit for each code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Held {
    #[id(1)]
    words: [u64; 2],
}

impl Held {
    pub const NONE: Self = Self { words: [0; 2] };

    pub fn contains(self, code: u8) -> bool {
        let word = self.words.as_slice().get(usize::from(code / 64));
        word.is_some_and(|word| word >> (code % 64) & 1 != 0)
    }

    /// Press or release a key.
    pub fn set(&mut self, code: u8, held: bool) {
        if let Some(word) = self.words.get_mut(usize::from(code / 64)) {
            let bit = 1 << (code % 64);
            *word = if held { *word | bit } else { *word & !bit };
        }
    }

    /// Number of keys.
    pub fn count(self) -> usize {
        self.codes().count()
    }

    /// Their codes, the lowest first.
    pub fn codes(self) -> impl Iterator<Item = u8> {
        (0..0x80).filter(move |&code| self.contains(code))
    }

    /// The keyboard has all of them.
    pub fn is_valid(self) -> bool {
        self.codes().all(is_key)
    }
}
