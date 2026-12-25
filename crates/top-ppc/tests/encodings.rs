// SPDX-License-Identifier: MPL-2.0
//! Every mnemonic against words from an independent assembler. The table
//! is made by `generate_encodings.py`.

use std::collections::HashSet;

use top_ppc::{Op, decode, disassemble_base};

fn text(word: u32) -> String {
    let mut text = String::new();
    disassemble_base(word, 0, &mut text).expect("a String takes any text");
    text
}

fn rows() -> impl Iterator<Item = (u32, &'static str)> {
    include_str!("encodings.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (word, source) = line.split_once(' ').expect("word and source");
            (u32::from_str_radix(word, 16).expect("hex word"), source)
        })
}

#[test]
fn assembled_words_disassemble_to_their_source() {
    let wrong: Vec<_> = rows()
        .filter(|&(word, source)| text(word) != source)
        .map(|(word, source)| format!("{word:08x}: {source} != {}", text(word)))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The table above reaches every entry of the decoder, so no opcode number
/// is left unchecked. All extended opcodes under each primary opcode are
/// tried.
#[test]
fn no_decoded_mnemonic_is_missing_from_the_table() {
    let pinned: HashSet<Op> = rows().map(|(word, _)| decode(word)).collect();
    let mut missing = HashSet::new();
    for primary in 0..64_u32 {
        for extended in 0..1024_u32 {
            let op = decode(primary << 26 | extended << 1);
            if op != Op::Illegal && !pinned.contains(&op) {
                missing.insert(op);
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}
