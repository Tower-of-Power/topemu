// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx 65SC02 symbol importers (`cc65`/`ca65` `.dbg`, `lyxass`/BLL,
//! `newcc65` `.map`), `listing::Cpu::M65sc02` decoding, and expression symbol
//! resolution (`#434`).

use core::num::NonZeroU64;
use top_core::{
    System,
    lynx::{LynxConfig, LynxExt},
};
use top_probe::{
    expression::{
        ParseError,
        lynx::{LynxExpression, LynxExpressionContext},
    },
    listing::{self, Cpu},
    symbols::Symbols,
};

const CC65_MIXED_DBG: &str = "\
version\tmajor=2,minor=0
info\tcsym=1,file=2,lib=0,line=7,mod=1,scope=2,seg=3,span=6,sym=6,type=0
file\tid=0,name=\"game.s\",size=512,mtime=0x66000000,mod=0
file\tid=1,name=\"game.c\",size=256,mtime=0x66000000,mod=0
mod\tid=0,name=\"game.o\",file=0
seg\tid=0,name=\"BLLHDR\",start=0x000000,size=0x000A,addrsize=absolute,type=ro,oname=\"game.o\",ooffs=0
seg\tid=1,name=\"CODE\",start=0x000400,size=0x0010,addrsize=absolute,type=ro,oname=\"game.o\",ooffs=10
seg\tid=2,name=\"BSS\",start=0x000500,size=0x0008,addrsize=absolute,type=rw
span\tid=0,seg=0,start=0,size=10
span\tid=1,seg=1,start=0,size=2
span\tid=2,seg=1,start=2,size=2
span\tid=3,seg=1,start=4,size=3
span\tid=4,seg=1,start=7,size=2
span\tid=5,seg=2,start=0,size=2
scope\tid=0,name=\"\",mod=0,size=16,span=1
scope\tid=1,name=\"math\",parent=0,mod=0
line\tid=0,file=0,line=10,span=0
line\tid=1,file=0,line=20,span=1
line\tid=2,file=0,line=21,span=2
line\tid=3,file=1,line=5,type=1,span=1+2
line\tid=4,file=0,line=25,span=3
line\tid=5,file=0,line=26,span=4
line\tid=6,file=0,line=30,span=5
sym\tid=0,name=\"_main\",addrsize=absolute,scope=0,def=1,val=0x400,seg=1,type=lab
sym\tid=1,name=\"@loop\",addrsize=absolute,scope=0,parent=0,def=5,val=0x407,seg=1,type=lab
sym\tid=2,name=\"add\",addrsize=absolute,scope=1,def=4,val=0x404,seg=1,type=lab
sym\tid=3,name=\"mailbox\",addrsize=zeropage,scope=0,def=1,val=0x80,type=equ
sym\tid=4,name=\"score\",addrsize=absolute,scope=0,def=6,val=0x500,seg=2,type=lab
sym\tid=5,name=\"__IMPORTED__\",scope=0,type=imp
csym\tid=0,name=\"main\",scope=0,sc=ext,sym=0
";

#[test]
fn cc65_dbg_imports_symbols_scopes_cheap_locals_and_c_over_asm_lines() {
    assert!(Symbols::is_cc65_dbg(CC65_MIXED_DBG));
    let mut symbols = Symbols::default();
    let warnings = symbols.add_cc65_dbg("game.dbg", CC65_MIXED_DBG).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");

    assert_eq!(symbols.lookup("65sc02:_main"), Some((Cpu::M65sc02, 0x0400)));
    assert_eq!(symbols.lookup("lynx:main"), Some((Cpu::M65sc02, 0x0400)));
    assert_eq!(symbols.lookup("math::add"), Some((Cpu::M65sc02, 0x0404)));
    assert_eq!(symbols.lookup("_main:@loop"), Some((Cpu::M65sc02, 0x0407)));
    assert_eq!(symbols.lookup("mailbox"), Some((Cpu::M65sc02, 0x0080)));
    assert_eq!(symbols.lookup("score"), Some((Cpu::M65sc02, 0x0500)));
    assert_eq!(symbols.lookup("__IMPORTED__"), None);
    assert_eq!(
        symbols.resolve(Cpu::M65sc02, 0x0405),
        Some(("math::add", 1))
    );

    // Origin resolves from def line / module file.
    let main_entry = symbols
        .entries(Cpu::M65sc02)
        .find(|entry| entry.name == "_main")
        .unwrap();
    assert_eq!(main_entry.origin, "game.s");

    let source = symbols.source_lines_for(Cpu::M65sc02);
    // Container header segment (BLLHDR) and uninitialized BSS do not emit source lines.
    assert_eq!(source.line_for(0x0000), None);
    assert_eq!(source.line_for(0x0500), None);
    // C line (type=1) takes precedence over overlapping generated assembly spans.
    assert_eq!(source.line_for(0x0400), Some(("game.c", 5)));
    assert_eq!(source.line_for(0x0403), Some(("game.c", 5)));
    // Pure assembly lines without C overlap stay mapped.
    assert_eq!(source.line_for(0x0404), Some(("game.s", 25)));
    assert_eq!(source.line_for(0x0406), Some(("game.s", 25)));
    assert_eq!(source.line_for(0x0407), Some(("game.s", 26)));
    assert_eq!(source.line_for(0x0409), None);
    assert_eq!(source.pcs_for("game.c", 5), [0x0400, 0x0402]);
}

#[test]
fn cc65_dbg_rejects_bad_version_and_warns_on_out_of_range_addresses() {
    let mut symbols = Symbols::default();
    assert!(
        symbols
            .add_cc65_dbg("old.dbg", "version\tmajor=1,minor=0\n")
            .unwrap_err()
            .contains("unsupported ld65 debug info major version 1")
    );
    assert!(
        symbols
            .add_cc65_dbg("no_ver.dbg", "file\tid=0,name=\"a.s\"\n")
            .unwrap_err()
            .contains("missing ld65 'version' record")
    );
    let warnings = symbols
        .add_cc65_dbg(
            "far.dbg",
            concat!(
                "version\tmajor=2,minor=0\n",
                "sym\tid=0,name=\"far\",val=0x10000,type=equ\n",
                "sym\tid=1,name=\"ok\",val=0x0400,type=lab\n",
            ),
        )
        .unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(symbols.lookup("far"), None);
    assert_eq!(symbols.lookup("ok"), Some((Cpu::M65sc02, 0x0400)));
}

#[test]
fn lyxass_bll_symbols_parse_equates_assignments_and_address_first_rows() {
    let text = "\
; BLL / lyxass symbol fixture
* header comment
mailbox equ $80 ; completion byte
SCREEN: EQU 0x2000
counter = $0090 // inline comment
table := 1024
$0400 entry
041B: park
helper: $0420
too_high equ $10000
";
    assert!(Symbols::is_lyxass_symbols(text));
    let mut symbols = Symbols::default();
    let warnings = symbols.add_lyxass_symbols("demo.equ", text).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(symbols.lookup("mailbox"), Some((Cpu::M65sc02, 0x0080)));
    assert_eq!(symbols.lookup("SCREEN"), Some((Cpu::M65sc02, 0x2000)));
    assert_eq!(symbols.lookup("counter"), Some((Cpu::M65sc02, 0x0090)));
    assert_eq!(symbols.lookup("table"), Some((Cpu::M65sc02, 1024)));
    assert_eq!(symbols.lookup("entry"), Some((Cpu::M65sc02, 0x0400)));
    assert_eq!(symbols.lookup("park"), Some((Cpu::M65sc02, 0x041b)));
    assert_eq!(symbols.lookup("helper"), Some((Cpu::M65sc02, 0x0420)));
    assert_eq!(symbols.lookup("too_high"), None);

    // Malformed lines fail atomically without inserting prior rows.
    let mut atomic = Symbols::default();
    assert!(
        atomic
            .add_lyxass_symbols("bad.equ", "ok equ $400\nnot valid syntax here\n")
            .unwrap_err()
            .contains("bad.equ: line 2")
    );
    assert_eq!(atomic.lookup("ok"), None);
}

#[test]
fn newcc65_maps_parse_segments_and_single_or_multi_column_symbol_tables() {
    let map = "\
Modules list:
-------------
main.o:
    TEXT                  Offs=000000  Size=00012B  Align=00001

Segment list:
-------------
Name                   Start     End    Size  Align
----------------------------------------------------
TEXT                   000400  00052A  00012B  00001
BSS                    000541  000560  000020  00001

Exports list by name:
---------------------
_main                     000400 RLA     _init                     000420 RLA
_score                    000541 RLA     __FAR__                   010000  LA

Symbols:
_draw       0438 (TEXT)
_vbl        = $0450
0460        _isr
";
    assert!(Symbols::is_newcc65_map(map));
    let mut symbols = Symbols::default();
    let warnings = symbols.add_newcc65_map("game.map", map).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(symbols.lookup("_main"), Some((Cpu::M65sc02, 0x0400)));
    assert_eq!(symbols.lookup("_init"), Some((Cpu::M65sc02, 0x0420)));
    assert_eq!(symbols.lookup("_score"), Some((Cpu::M65sc02, 0x0541)));
    assert_eq!(symbols.lookup("_draw"), Some((Cpu::M65sc02, 0x0438)));
    assert_eq!(symbols.lookup("_vbl"), Some((Cpu::M65sc02, 0x0450)));
    assert_eq!(symbols.lookup("_isr"), Some((Cpu::M65sc02, 0x0460)));
    assert_eq!(symbols.lookup("__FAR__"), None);

    assert!(
        Symbols::default()
            .add_newcc65_map("garbage.map", "hello world\n")
            .unwrap_err()
            .contains("unrecognized newcc65 map format")
    );
}

#[test]
fn listing_decode_and_expression_symbol_resolution_support_65sc02() {
    let mut symbols = Symbols::default();
    symbols.add_cc65_dbg("game.dbg", CC65_MIXED_DBG).unwrap();
    symbols.add_map("extra.map", "65sc02 0409 done\n").unwrap();

    // `BRA $0407` at $0407 (`80 FE`) decodes and annotates both PC and branch target.
    let row = listing::decode(Cpu::M65sc02, 0x0407, &[0x80, 0xfe]).unwrap();
    assert_eq!(row.instruction, "BRA $0407");
    assert_eq!(row.relative_target, Some(0x0407));
    let rendered = row.render(&symbols);
    assert!(rendered.contains("65sc02 0407 _main:@loop"), "{rendered}");
    assert!(rendered.contains("<_main:@loop>"), "{rendered}");

    // Expression compilation resolves bare, qualified, scoped, and cheap-local symbols.
    let code = [0xea_u8; 8];
    let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
    let mut bll = vec![0x80, 8, 4, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
    bll.extend_from_slice(&code);
    let mut system =
        System::lynx_power_on_bll(LynxConfig::default(), &bll, NonZeroU64::MIN).unwrap();
    system.lynx_write_dram(0x0080, 0x54);
    system.lynx_write_dram(0x0084, 0x42);

    let eval = |src: &str| {
        let expr = LynxExpression::compile_with_symbols(src, Some(&symbols)).unwrap();
        LynxExpressionContext::evaluate_system(&expr, &system, None).unwrap()
    };
    assert_eq!(eval("pc == _main && pc == 65sc02:main"), 1);
    assert_eq!(eval("lynx:math::add"), 0x0404);
    assert_eq!(eval("_main:@loop"), 0x0407);
    assert_eq!(
        eval("peek8(mailbox) == $54 && peek8(dram, mailbox + 4) == $42"),
        1
    );
    assert_eq!(eval("done"), 0x0409);

    assert_eq!(
        LynxExpression::compile_with_symbols("65sc02:missing", Some(&symbols))
            .unwrap_err()
            .reason,
        ParseError::UnknownName
    );
}
