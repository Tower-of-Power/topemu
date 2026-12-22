// SPDX-License-Identifier: MPL-2.0

use top_probe::a7800::A7800Symbols;

#[test]
fn dasm_basic_lines_and_labels_distinguish_two_banks_at_the_same_pc() {
    let labels = "--- Symbol List (sorted by symbol)\n\
        First 8000\nSecond 8000\n--- End of Symbol List.\n";
    let listing = "------- FILE game.bas.asm LEVEL 1 PASS 1\n\
        1  8000\t\t      org $8000\n\
        2  8000\t\t   First\n\
        3  8000\t\t   .L0 ;;line 10;;\n\
        4  8000\t\t       ea\t      nop\n\
        5  c000\t\t      org $c000\n\
        6  c000\t\t      rorg $8000\n\
        7  c000\t\t   Second\n\
        8  c000\t\t   .L1 ;;line 20;;\n\
        9  c000\t\t       60\t      rts\n";
    let mut symbols = A7800Symbols::default();
    let warnings = symbols
        .add_dasm(
            "game.bas.symbol.txt",
            labels,
            Some(("game.bas.list.txt", listing)),
        )
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(symbols.lookup("First").unwrap().image, Some(0));
    assert_eq!(symbols.lookup("Second").unwrap().address, 0x8000);
    assert_eq!(symbols.lookup("Second").unwrap().image, Some(0x4000));
    assert_eq!(symbols.resolve(0x8000, Some(0)), Some(("First", 0)));
    assert_eq!(symbols.resolve(0x8000, Some(0x4000)), Some(("Second", 0)));
    assert_eq!(symbols.resolve(0x8000, None), None);
    assert_eq!(
        symbols.source().line_for(0x8000, Some(0)),
        Some(("game.bas", 10))
    );
    assert_eq!(
        symbols.source().line_for(0x8000, Some(0x4000)),
        Some(("game.bas", 20))
    );
    assert_eq!(symbols.source().line_for(0xc000, Some(0x4000)), None);
}

#[test]
fn ld65_target_offsets_exclude_the_optional_a78_envelope() {
    let dbg = "version\tmajor=2,minor=0\n\
        seg\tid=0,name=\"EXEHDR\",start=0,size=128,ooffs=0\n\
        seg\tid=1,name=\"CODE\",start=0x4000,size=16,ooffs=128\n\
        file\tid=0,name=\"game.c\"\n\
        span\tid=0,seg=1,start=3,size=2\n\
        line\tid=0,file=0,line=12,span=0,type=1\n\
        sym\tid=0,name=\"_main\",val=0x4003,seg=1,type=lab\n";
    let mut symbols = A7800Symbols::default();
    symbols.add_ld65("game.dbg", dbg).unwrap();
    let place = symbols.lookup("_main").unwrap();
    assert_eq!(place.address, 0x4003);
    assert_eq!(place.image, Some(3));
    assert_eq!(
        symbols.source().line_for(0x4004, Some(4)),
        Some(("game.c", 12))
    );
}

#[test]
fn acme_and_tass_keep_all_sally_address_bits() {
    let mut symbols = A7800Symbols::default();
    symbols
        .add_labels("game.lbl", "Start = $c000\n", None)
        .unwrap();
    symbols
        .add_labels("game.vice", "al C:8000 .Other\n", None)
        .unwrap();
    assert_eq!(symbols.lookup("Start").unwrap().address, 0xc000);
    assert_eq!(symbols.lookup("Other").unwrap().address, 0x8000);
    assert_eq!(symbols.resolve(0x8000, None), Some(("Other", 0)));
    assert_eq!(symbols.resolve(0xc000, None), Some(("Start", 0)));
}
