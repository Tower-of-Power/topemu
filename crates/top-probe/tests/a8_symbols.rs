// SPDX-License-Identifier: MPL-2.0
//! Synthetic XEGS sidecars exercising the shared Atari importers.

use top_probe::a8::{MAX_SIDECAR_BYTES, Symbols, os_variable, register_name};

const DASM: &str = "--- Symbol List (sorted by symbol)\nFlatStart a100 (R )\nOtherPage a100 (R )\n--- End of Symbol List.\n";
const DASM_LISTING: &str = "------- FILE sample.asm LEVEL 1 PASS 1\n      1  a100\t\t\t\t      org\t$a100\n      2  a100\t\t\t\t   FlatStart\n      3  a100\t\t       ea\t      nop\n      4  c100\t\t\t\t      org\t$c100\n      5  c100\t\t\t\t      rorg\t$a100\n      6  c100\t\t\t\t   OtherPage\n      7  c100\t\t       60\t      rts\n";

#[test]
fn the_five_formats_accept_good_files_and_report_malformed_records_by_line() {
    let ld65 = "version\tmajor=2,minor=0\n                seg\tid=0,name=\"CODE\",start=0x8000,ooffs=0x4000\n                sym\tid=0,name=\"SegmentEntry\",val=0x8002,seg=0\n";
    let cases = [
        (
            "mads.lab",
            "mads 2.1.0\nLabel table:\n02 8000 VirtualEntry\n",
            "mads 2.1.0\nLabel table:\n02 8000 VirtualEntry\n02 G000 Invalid\n",
            "VirtualEntry",
            2,
            (0x8000, None),
        ),
        (
            "xasm.lab",
            "Label table:\nn A001 XasmEntry\n",
            "Label table:\nn A001 XasmEntry\nn Oops Invalid\n",
            "XasmEntry",
            0,
            (0xa001, None),
        ),
        (
            "atasm.sym",
            "Symbol table:\nAtasmEntry = $A002\n",
            "Symbol table:\nAtasmEntry = $A002\nInvalid = $WXYZ\n",
            "AtasmEntry",
            0,
            (0xa002, None),
        ),
        (
            "ca65.dbg",
            ld65,
            "version\tmajor=2,minor=0\n             sym\tid=0,name=\"SegmentEntry\",val=0x8002\n             seg\tid=2,start=invalid\n",
            "SegmentEntry",
            0,
            (0x8002, Some(0x4002)),
        ),
        (
            "dasm.sym",
            DASM,
            "--- Symbol List (sorted by symbol)\nFlatStart a100\nInvalid XYZ\n",
            "FlatStart",
            0,
            (0xa100, None),
        ),
    ];
    for (file, good, damaged, name, bank, place) in cases {
        let (symbols, diagnostics) = Symbols::import(&[(file, good.as_bytes())]);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let mut places = symbols.places(name);
        let found = places.next().unwrap();
        assert_eq!(found.bank, bank);
        assert_eq!((found.address, found.image), place);
        assert!(places.next().is_none());

        let (symbols, diagnostics) = Symbols::import(&[(file, damaged.as_bytes())]);
        assert_eq!(diagnostics.len(), 1, "{file}: {diagnostics:?}");
        let line = if file == "mads.lab" { 4 } else { 3 };
        assert!(diagnostics[0].contains(&format!("{file}: line {line}:")));
        assert_eq!(symbols.entries().count(), 0, "{file}");
    }
}

#[test]
fn a_mads_bank_names_an_address_that_no_other_bank_names() {
    let table = "mads 2.1.0\nLabel table:\n\
        01 8000 FirstLevel\n02 8000 SecondLevel\n07 A000 Fixed\n07 A001 Shadowed\n00 A001 Common\n";
    let (symbols, diagnostics) = Symbols::import(&[("game.lab", table.as_bytes())]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(symbols.resolve(0xa000, None, true), Some("Fixed"));
    assert_eq!(symbols.resolve(0xa000, None, false), None);
    assert_eq!(symbols.resolve(0xa001, None, true), Some("Common"));
    assert_eq!(symbols.resolve(0x8000, None, true), None);
    assert_eq!(symbols.plain_bank(0xa002), None);
}

#[test]
fn paired_dasm_labels_follow_their_payload_bytes() {
    let (symbols, diagnostics) = Symbols::import(&[
        ("sample.sym", DASM.as_bytes()),
        ("sample.lst", DASM_LISTING.as_bytes()),
    ]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(symbols.resolve(0xa100, Some(0), false), Some("FlatStart"));
    assert_eq!(
        symbols.resolve(0xa100, Some(0x2000), false),
        Some("OtherPage")
    );
    assert_eq!(symbols.resolve(0xa101, Some(0x2000), false), None);
    assert_eq!(symbols.resolve(0xa100, Some(0x4000), false), None);
}

#[test]
fn ld65_offsets_are_never_combined_across_output_files() {
    let debug = b"version\tmajor=2,minor=0\n\
        seg\tid=0,start=0x8000,oname=\"one.bin\",ooffs=0\n\
        seg\tid=1,start=0x8000,oname=\"two.bin\",ooffs=0\n\
        sym\tid=0,name=\"FirstEntry\",val=0x8000,seg=0\n";
    let (symbols, diagnostics) = Symbols::import(&[("game.dbg", debug)]);
    assert_eq!(symbols.entries().count(), 0);
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("line 3: debug info describes multiple output files"));
}

#[test]
fn oversized_input_is_refused_and_other_files_still_load() {
    let oversized = vec![b' '; MAX_SIDECAR_BYTES + 1];
    let (symbols, diagnostics) =
        Symbols::import(&[("bad.lab", &oversized), ("good.sym", b"Visible = $80\n")]);
    assert!(diagnostics[0].contains("size limit"));
    assert_eq!(symbols.resolve(0x80, None, true), Some("Visible"));
}

#[test]
fn the_xegs_names_respect_mirrors_and_access_direction() {
    assert_eq!(register_name(0xd010, false), Some("TRIG0"));
    assert_eq!(register_name(0xd030, true), Some("GRAFP3"));
    assert_eq!(register_name(0xd21a, false), Some("RANDOM"));
    assert_eq!(register_name(0xd21a, true), Some("SKRES"));
    assert_eq!(register_name(0xd3fd, false), Some("PORTB"));
    assert_eq!(register_name(0xd40b, false), Some("VCOUNT"));
    assert_eq!(register_name(0xd40b, true), None);
    assert_eq!(register_name(0xc010, false), None);
    assert_eq!(os_variable(0x12), Some("RTCLOK"));
    assert_eq!(os_variable(0x230), Some("SDLSTL"));
    assert_eq!(os_variable(0x2f4), Some("CHBAS"));
}
