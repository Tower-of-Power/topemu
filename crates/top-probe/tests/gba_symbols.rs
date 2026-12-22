// SPDX-License-Identifier: MPL-2.0
//! Synthetic ARM ELF and DWARF import through the shared ELF fixture generator.

extern crate alloc;

mod v810_elf;

use top_probe::symbols::gba::GbaSymbols;
use v810_elf::Fixture;

#[test]
fn arm_elf_imports_linked_wram_lines_and_only_strips_thumb_function_bit() {
    let vma = 0x0300_0010_u32;
    let mut image = Fixture {
        machine: 40,
        text: vma,
        ..Fixture::default()
    }
    .build();
    let even = vma.to_le_bytes();
    let function = image
        .windows(8)
        .position(|bytes| bytes[..4] == [1, 0, 0, 0] && bytes[4..] == even)
        .expect("fixture function symbol");
    image[function + 4] |= 1;
    let mut symbols = GbaSymbols::default();
    assert!(symbols.import(&image).unwrap().is_empty());
    assert_eq!(symbols.lookup("_start"), Some(vma));
    assert_eq!(symbols.lookup("dwarf_only"), Some(vma + 8));
    assert_eq!(
        symbols.source().line_for(vma + 4),
        Some(("testroms/pcfx/mailbox.s", 11))
    );
}
