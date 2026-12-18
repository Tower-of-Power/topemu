// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 DASM export (`top_probe::a2600::export_dasm`): the golden source
//! of an original program, a reassembly check when DASM is installed, and the
//! encodings a reassembly must keep. The fixture is described in
//! `fixtures/a2600/README.md`.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use top_probe::{
    a2600::{A2600Symbols, CDL_CODE, CDL_DATA_READ, CDL_OPERAND, Export, export_dasm},
    mos6502::{self, Flow},
};

const SYM: &str = include_str!("fixtures/a2600/export/game.sym");
const LST: &str = include_str!("fixtures/a2600/export/game.lst");
const GOLDEN: &str = include_str!("fixtures/a2600/export/expected.asm");

/// The head of each bank of `fixtures/a2600/export/game.asm` as DASM assembled
/// it. The rest of a bank is `$FF`, and the last six bytes are three vectors.
const BANK0: &str = "78d8a2ff9aa9009500cad0fbadf81f202ef0ad80008d0200a003be0900a1829182b940f02c8002300287806c8200a90e85098502e6810a268060adf91f4c00f000020406aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa112233";
const BANK1: &str = "a204bd10f08509ca10f8adf81f4c0ff00002040608";

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// The two banks of the fixture program.
fn image() -> Vec<u8> {
    let mut image = vec![0xff; 8192];
    for (base, head) in [(0, BANK0), (0x1000, BANK1)] {
        let head = hex(head);
        image[base..base + head.len()].copy_from_slice(&head);
        let vectors = hex("00f000f000f0");
        image[base + 0xffa..base + 0x1000].copy_from_slice(&vectors);
    }
    image
}

fn fixture_symbols() -> A2600Symbols {
    let mut symbols = A2600Symbols::default();
    let warnings = symbols
        .add_dasm("game.sym", SYM, Some(("game.lst", LST)))
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    symbols
}

/// What a run of the program would have logged: every instruction reachable
/// from the entry points by falling through, branching and calling (a jump
/// ends a path), and the bytes of two tables read as data. This is a static
/// stand-in for the logger, so that the test needs no emulation.
fn coverage(image: &[u8], symbols: &A2600Symbols) -> Vec<u8> {
    let offset = |name: &str| symbols.lookup(name).unwrap().image.unwrap() as usize;
    let mut flags = vec![0; image.len()];
    let mut paths = vec![offset("Reset"), offset("Switch"), offset("Bank1Entry")];
    while let Some(mut at) = paths.pop() {
        while flags[at] & CDL_CODE == 0 {
            let bank = at / 4096 * 4096;
            let pc = 0xf000 + u16::try_from(at - bank).unwrap();
            let row = mos6502::decode(pc, &image[at..(at + 3).min(image.len())]).unwrap();
            flags[at] |= CDL_CODE;
            for byte in 1..row.bytes.len() {
                flags[at + byte] |= CDL_OPERAND;
            }
            match row.flow {
                Flow::Return | Flow::Jam | Flow::Break | Flow::Jump => break,
                Flow::Call | Flow::Branch => {
                    paths.push(bank + usize::from(row.target.unwrap() - 0xf000));
                }
                Flow::Plain => {}
            }
            at += row.bytes.len();
        }
    }
    for (name, len) in [("Table", 4), ("Bank1Table", 5)] {
        for byte in 0..len {
            flags[offset(name) + byte] |= CDL_DATA_READ;
        }
    }
    flags
}

fn fixture_export() -> Export {
    let image = image();
    let symbols = fixture_symbols();
    export_dasm(&image, &coverage(&image, &symbols), 4096, &symbols).unwrap()
}

#[test]
fn the_fixture_exports_to_its_golden_source() {
    let export = fixture_export();
    assert_eq!(export.source, GOLDEN);
    // 80 bytes ran, 21 were read as data or are vectors, the rest was never seen.
    assert_eq!(export.code_bytes, 80);
    assert_eq!(export.data_bytes, 21);
    assert_eq!(export.unseen_bytes, 8192 - 80 - 21);
    assert_eq!(export.labels, 12);
}

/// Where DASM is, if the test machine has it: `TOP_DASM`, else `dasm` on the path.
fn dasm() -> Option<PathBuf> {
    let program = PathBuf::from(std::env::var_os("TOP_DASM").unwrap_or_else(|| "dasm".into()));
    Command::new(&program).output().ok().map(|_| program)
}

/// Reassembly runs so far, to keep their directories apart.
static RUNS: AtomicUsize = AtomicUsize::new(0);

/// Assemble `source` with DASM into a raw image. `None` if there is no DASM.
fn reassemble(name: &str, source: &str) -> Option<Vec<u8>> {
    let program = dasm()?;
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("a2600_export_{name}_{run}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{name}.asm")), source).unwrap();
    let output = Command::new(program)
        .current_dir(&dir)
        .args([&format!("{name}.asm"), "-f3", &format!("-o{name}.bin")])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let image = fs::read(dir.join(format!("{name}.bin"))).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    Some(image)
}

#[test]
fn the_export_reassembles_to_the_same_image() {
    let Some(rebuilt) = reassemble("fixture", &fixture_export().source) else {
        eprintln!("skipped: no DASM (set TOP_DASM)");
        return;
    };
    assert_same(&rebuilt, &image());
}

/// Check that a reassembly gives the image back, naming the first byte that
/// differs.
fn assert_same(rebuilt: &[u8], image: &[u8]) {
    let differs = rebuilt.iter().zip(image).position(|(a, b)| a != b);
    assert_eq!(differs, None, "the reassembled image differs");
    assert_eq!(rebuilt.len(), image.len());
}

/// An image of `len` bytes of `$EA` with `code` placed at the offsets given,
/// logged as instructions. Returns the image and its flags.
fn program(len: usize, code: &[(usize, &[u8])]) -> (Vec<u8>, Vec<u8>) {
    let mut image = vec![0xea; len];
    let mut flags = vec![0; len];
    for &(at, bytes) in code {
        image[at..at + bytes.len()].copy_from_slice(bytes);
        flags[at] |= CDL_CODE;
        for byte in 1..bytes.len() {
            flags[at + byte] |= CDL_OPERAND;
        }
    }
    (image, flags)
}

fn export(image: &[u8], flags: &[u8], bank_len: u32, symbols: &A2600Symbols) -> String {
    let export = export_dasm(image, flags, bank_len, symbols).unwrap();
    if let Some(rebuilt) = reassemble("synthetic", &export.source) {
        assert!(
            rebuilt == image,
            "the reassembled image differs:\n{}",
            export.source
        );
    }
    export.source
}

#[test]
fn a_zero_page_operand_in_absolute_form_keeps_its_encoding() {
    let (image, flags) = program(
        4096,
        &[
            (0, &[0xad, 0x12, 0x00]),
            (3, &[0xb6, 0x34]),
            (5, &[0xbe, 0x12, 0x00]),
            (8, &[0x99, 0x12, 0x00]),
            (11, &[0x4c, 0x12, 0x00]),
            (14, &[0x6c, 0x34, 0x00]),
        ],
    );
    let source = export(&image, &flags, 4096, &A2600Symbols::default());
    // `LDA abs` and `LDX abs,Y` have zero-page forms, `STA abs,Y` and `JMP` do not.
    for line in [
        "        lda.w $0012\n",
        "        ldx $34,y\n",
        "        ldx.w $0012,y\n",
        "        sta $0012,y\n",
        "        jmp $0012\n",
        "        jmp ($0034)\n",
    ] {
        assert!(source.contains(line), "{line:?} missing from\n{source}");
    }
}

#[test]
fn undocumented_encodings_brk_and_jam_are_bytes_with_a_comment() {
    let (image, flags) = program(
        4096,
        &[
            (0, &[0x87, 0x80]),
            (2, &[0x00, 0x42]),
            (4, &[0x02]),
            (5, &[0xea]),
            (6, &[0xeb, 0x10]),
        ],
    );
    let source = export(&image, &flags, 4096, &A2600Symbols::default());
    for line in [
        "        .byte $87,$80       ; sax $80\n",
        "        .byte $00,$42       ; brk\n",
        "        .byte $02           ; jam\n",
        "        nop\n",
        "        .byte $EB,$10       ; sbc #$10\n",
    ] {
        assert!(source.contains(line), "{line:?} missing from\n{source}");
    }
}

#[test]
fn a_branch_past_the_end_of_the_address_space_is_written_by_distance() {
    // At `$FFF0` a branch of +127 lands at `$10071`, which DASM does not wrap.
    let (image, flags) = program(4096, &[(0xff0, &[0xd0, 0x7f]), (0, &[0xd0, 0x80])]);
    let source = export(&image, &flags, 4096, &A2600Symbols::default());
    assert!(source.contains("        bne *+129\n"), "{source}");
    // Backwards from `$F000` the target is still a 16-bit address.
    assert!(source.contains("        bne $EF82\n"), "{source}");
}

#[test]
fn names_label_the_image_and_its_registers() {
    let mut symbols = A2600Symbols::default();
    symbols
        .add_map(
            "game.map",
            "a2600 F005 Spot\na2600 09 COLUBK\na2600 F001 Inside\na2600 F002 lda\n\
             a2600 F00C Data.Bad\n",
        )
        .unwrap();
    let (image, flags) = program(
        4096,
        &[
            (0, &[0x4c, 0x05, 0xf0]),
            (3, &[0x85, 0x09]),
            (5, &[0xad, 0x09, 0x00]),
            (8, &[0xad, 0x89, 0x00]),
        ],
    );
    let source = export(&image, &flags, 4096, &symbols);
    for line in [
        "COLUBK       = $09\n",
        "        jmp Spot\n",
        "        sta COLUBK\n",
        "Spot\n        lda.w COLUBK\n",
        // A different address keeps its number.
        "        lda.w $0089\n",
    ] {
        assert!(source.contains(line), "{line:?} missing from\n{source}");
    }
    // A name inside an instruction, a mnemonic and a name that is no identifier
    // are left out.
    for text in ["Inside", "\nlda\n", "Data.Bad"] {
        assert!(!source.contains(text), "{text:?} found in\n{source}");
    }
}

#[test]
fn a_target_in_the_middle_of_an_instruction_stays_a_number() {
    let (image, flags) = program(4096, &[(0, &[0x4c, 0x01, 0xf0]), (3, &[0xad, 0x00, 0xf0])]);
    let source = export(&image, &flags, 4096, &A2600Symbols::default());
    assert!(source.contains("        jmp $F001\n"), "{source}");
    // The load at 3 reads the byte at 0, the start of a row.
    assert!(source.contains("        lda Code0_F000\n"), "{source}");
    assert!(source.contains("Code0_F000\n        jmp"), "{source}");
}

#[test]
fn a_two_kilobyte_cartridge_runs_at_the_top_of_its_window() {
    let (image, flags) = program(2048, &[(0, &[0x4c, 0x00, 0xf8])]);
    let source = export(&image, &flags, 2048, &A2600Symbols::default());
    assert!(source.contains("        rorg $F800\n"), "{source}");
    assert!(source.contains("        jmp Code0_F800\n"), "{source}");
}

#[test]
fn a_bank_takes_the_address_its_reset_vector_says() {
    let (mut image, flags) = program(4096, &[(0, &[0x4c, 0x00, 0xd0])]);
    image[0xffc..0xffe].copy_from_slice(&0xd123_u16.to_le_bytes());
    let source = export(&image, &flags, 4096, &A2600Symbols::default());
    assert!(source.contains("        rorg $D000\n"), "{source}");
    assert!(source.contains("        jmp Code0_D000\n"), "{source}");
    assert!(source.contains("        .word Data0_D123\n"), "{source}");
}

#[test]
fn an_unlogged_image_is_one_unexplored_run() {
    let image = vec![0xff; 4096];
    let export = export_dasm(&image, &vec![0; 4096], 4096, &A2600Symbols::default()).unwrap();
    assert_eq!(export.code_bytes, 0);
    assert_eq!(export.unseen_bytes, 4096 - 6);
    assert!(
        export
            .source
            .contains("        ; unexplored\n        ds.b 4090,$FF\n")
    );
    assert!(export.source.contains("        .word $FFFF\n"));
    if let Some(rebuilt) = reassemble("unlogged", &export.source) {
        assert_same(&rebuilt, &image);
    }
}

#[test]
fn a_partial_last_bank_has_no_vectors() {
    let image = vec![0x11; 4096 + 100];
    let export = export_dasm(
        &image,
        &vec![0; image.len()],
        4096,
        &A2600Symbols::default(),
    )
    .unwrap();
    assert!(
        export
            .source
            .contains("; ---- bank 1 (image offset $1000) ----")
    );
    assert!(export.source.contains("        ds.b 100,$11\n"));
    if let Some(rebuilt) = reassemble("partial", &export.source) {
        assert_same(&rebuilt, &image);
    }
}

#[test]
fn a_large_cartridge_keeps_the_origin_of_every_bank() {
    // 40 banks put the last `org` at `$28000`, past the 16-bit address space.
    let (image, flags) = program(40 * 4096, &[(39 * 4096, &[0x4c, 0x00, 0xf0])]);
    let source = export(&image, &flags, 4096, &A2600Symbols::default());
    assert!(source.contains("        org  $28000\n        rorg $F000\n"));
}

#[test]
fn bad_input_is_an_error() {
    let symbols = A2600Symbols::default();
    assert!(export_dasm(&[], &[], 4096, &symbols).is_err());
    assert!(export_dasm(&[0; 16], &[0; 15], 4096, &symbols).is_err());
}
