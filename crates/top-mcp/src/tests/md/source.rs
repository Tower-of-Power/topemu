// SPDX-License-Identifier: MPL-2.0
//! Mega Drive family units through `disasm.export`, all from synthetic
//! programs. Every unit is rebuilt from its vasm source, checked against the
//! manifest digests, and compared with its AS, ASM68K and GNU `as` sources
//! statement by statement.

use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::Path,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use serde_json::{Value, json};
use top_core::Board;
use top_host_api::{CdlConfig, CoreSession};
use top_probe::{
    layout::{Digests, MAX_LABELS_PER_SPAN, crc32_hex, sha256_hex},
    listing::Cpu,
};
use top_session::NativeSession;

use super::{assert_state_unchanged, fixture, open};
use crate::{
    Server,
    tests::{call, controllers, evidence::page, mars, native::Scratch},
};

fn capture(server: &mut Server) {
    call(server, "cdl.start", json!({})).unwrap();
    call(server, "run.step_frames", json!({"frames":1})).unwrap();
    call(server, "cdl.stop", json!({})).unwrap();
}

fn captured(path: &str) -> Server {
    let mut server = open(path);
    capture(&mut server);
    server
}

/// Load map lines into the window that `cpu` sees at `address`.
fn import(server: &mut Server, cpu: &str, address: u32, input: &str) {
    let args = json!({"cpu":cpu, "address":address});
    let found = call(server, "symbols.scope", args).unwrap();
    let load = json!({"cpu":cpu, "scope":found["scope"], "format":"map", "input":input});
    call(server, "symbols.load", load).unwrap();
}

const ASM68K_HEADER: &str = "    opt ae-,op-,os-,ow-,oz-,oaq-,osq-,omq-\n    org 0\n";
const GNU_HEADER: &str = "    .arch 68000\n    .text\n    .org 0\n";
const SH2_HEADER: &str = "    .big\n    .text\n    .org 0\n";

const fn asl_dialect(cpu: Cpu) -> &'static str {
    match cpu {
        Cpu::M68k => "asl_68000",
        _ => "asl_z80",
    }
}

fn request(cpu: Cpu, format: &str, filter: &Value) -> Value {
    let dialect = match (cpu, format) {
        (Cpu::M68k, "vasm") => "vasmm68k_mot",
        (_, "vasm") => "vasmz80_std",
        (_, "asm68k") => "asm68k_68000",
        (_, "gnu_as") => "m68k_elf_as",
        _ => asl_dialect(cpu),
    };
    json!({"version":2, "format":format, "dialect":dialect, "filter":filter})
}

fn sh2_request(filter: &Value) -> Value {
    json!({"version":2, "format":"gnu_as", "dialect":"sh_elf_as", "filter":filter})
}

/// The manifest, whose spans must cover the unit without a gap.
fn placements(server: &mut Server, filter: &Value) -> Value {
    let args = json!({"version":2, "format":"layout", "filter":filter, "limit":1024});
    let manifest = call(server, "disasm.export", args).unwrap();
    let mut end = json!("0");
    for span in manifest["spans"].as_array().unwrap() {
        assert_eq!(span["start"], end);
        let labels = span["labels"].as_array().map_or(0, Vec::len);
        assert!(labels <= MAX_LABELS_PER_SPAN);
        end = span["end"].clone();
    }
    if manifest["page"].get("next").is_none() {
        assert_eq!(manifest["store"]["byte_len"], end);
    }
    manifest
}

/// The complete source file, in a directory of its own.
fn source(server: &mut Server, mut args: Value, manifest: &Value) -> (String, Scratch) {
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let scratch = Scratch::new(&format!("md-source-{serial}"));
    let path = scratch.0.join("unit.s");
    let page = call(server, "disasm.export", args.clone()).unwrap();
    args["path"] = json!(path);
    assert_eq!(call(server, "disasm.export", args.clone()).unwrap(), page);
    let format = args["format"].as_str().unwrap();
    assert_eq!(page["schema"], format!("topemu.{format}/1"));
    for key in ["store", "totals", "digests"] {
        assert_eq!(page[key], manifest[key]);
    }
    let text = fs::read_to_string(path).unwrap();
    assert!(text.starts_with(page["source"].as_str().unwrap()));
    (text, scratch)
}

fn literal(fields: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for field in fields.split(',') {
        let digits = field
            .strip_prefix('$')
            .or_else(|| field.strip_prefix("0x"))
            .or_else(|| field.strip_prefix('0')?.strip_suffix('h'))
            .unwrap();
        assert_eq!(digits.len() % 2, 0);
        for at in (0..digits.len()).step_by(2) {
            bytes.push(u8::from_str_radix(&digits[at..at + 2], 16).unwrap());
        }
    }
    bytes
}

fn statement(line: &str, comment: char) -> &str {
    line.split(comment).next().unwrap().trim()
}

fn vasm_bytes(cpu: Cpu, source: &str) -> Vec<u8> {
    let header = if cpu == Cpu::M68k {
        "    org 0\n"
    } else {
        "    .org 0\n    .macro db values:vararg\n    .byte \\values\n    .endm\n"
    };
    let mut bytes = Vec::new();
    for line in source.strip_prefix(header).unwrap().lines() {
        let line = statement(line, ';');
        if line.is_empty() || line.ends_with(':') {
            continue;
        }
        let fixed: &[u8] = match (cpu, line) {
            (Cpu::M68k, "reset") => &[0x4e, 0x70],
            (Cpu::M68k, "nop") => &[0x4e, 0x71],
            (Cpu::M68k, "rte") => &[0x4e, 0x73],
            (Cpu::M68k, "rts") => &[0x4e, 0x75],
            (Cpu::M68k, "trapv") => &[0x4e, 0x76],
            (Cpu::M68k, "rtr") => &[0x4e, 0x77],
            (_, "nop") => &[0],
            (_, "halt") => &[0x76],
            (_, "ret") => &[0xc9],
            (_, "di") => &[0xf3],
            (_, "ei") => &[0xfb],
            _ => {
                let (_, fields) = line.split_once(' ').unwrap();
                bytes.extend(literal(fields));
                continue;
            }
        };
        bytes.extend(fixed);
    }
    bytes
}

/// The instructions of the fixtures with their encodings, taken from AS and
/// not from our decoder. `x` and `y` stand for hexadecimal digits. ASM68K
/// spells all of these the same way.
#[rustfmt::skip]
const M68K_STATEMENTS: [(&str, &str); 19] = [
    ("NOP", "4E71"),
    ("RTS", "4E75"),
    ("STOP #$xxxx", "4E72xxxx"),
    ("MOVEQ #x,D0", "700x"),
    ("MOVEA.L #$xxxxxxxx,A0", "207Cxxxxxxxx"),
    ("LEA $xxxxxxxx.L,A0", "41F9xxxxxxxx"),
    ("JSR (A0)", "4E90"),
    ("JMP (A0)", "4ED0"),
    ("JSR $xxxxxxxx.L", "4EB9xxxxxxxx"),
    ("MOVE.B #$xx,$yyyyyyyy.L", "13FC00xxyyyyyyyy"),
    ("MOVE.B #$xx,$FFFFyyyy.W", "11FC00xxyyyy"),
    ("MOVE.W #$xxxx,$yyyyyyyy.L", "33FCxxxxyyyyyyyy"),
    ("MOVE.L #$xxxxxxxx,$yyyyyyyy.L", "23FCxxxxxxxxyyyyyyyy"),
    ("MOVE.W $xxxxxxxx.L,D0", "3039xxxxxxxx"),
    ("MOVE.W $xxxxxxxx.L,D1", "3239xxxxxxxx"),
    ("BTST.L #$xx,D0", "080000xx"),
    ("BTST.B #$xx,$yyyyyyyy.L", "083900xxyyyyyyyy"),
    ("TST.B $xxxxxxxx.L", "4A39xxxxxxxx"),
    ("ADDQ.L #1,D0", "5280"),
];
#[rustfmt::skip]
const Z80_STATEMENTS: [(&str, &str); 8] = [
    ("NOP", "00"),
    ("HALT", "76"),
    ("LD A,0xxh", "3Exx"),
    ("LD HL,0xxyyh", "21yyxx"),
    ("LD (0xxyyh),A", "32yyxx"),
    ("LD A,(0xxyyh)", "3Ayyxx"),
    ("JP 0xxyyh", "C3yyxx"),
    ("JP (HL)", "E9"),
];

/// The same instructions in the syntax of GNU `as`, taken from GNU `as`. `$`
/// stands for `0x`, because `x` is a digit here.
#[rustfmt::skip]
const GNU_STATEMENTS: [(&str, &str); 19] = [
    ("nop", "4E71"),
    ("rts", "4E75"),
    ("stop #$xxxx", "4E72xxxx"),
    ("moveq #x,%d0", "700x"),
    ("movea.l #$xxxxxxxx,%a0", "207Cxxxxxxxx"),
    ("lea $xxxxxxxx:l,%a0", "41F9xxxxxxxx"),
    ("jsr (%a0)", "4E90"),
    ("jmp (%a0)", "4ED0"),
    ("jsr $xxxxxxxx:l", "4EB9xxxxxxxx"),
    ("move.b #$xx,$yyyyyyyy:l", "13FC00xxyyyyyyyy"),
    ("move.b #$xx,$FFFFyyyy:w", "11FC00xxyyyy"),
    ("move.w #$xxxx,$yyyyyyyy:l", "33FCxxxxyyyyyyyy"),
    ("move.l #$xxxxxxxx,$yyyyyyyy:l", "23FCxxxxxxxxyyyyyyyy"),
    ("move.w $xxxxxxxx:l,%d0", "3039xxxxxxxx"),
    ("move.w $xxxxxxxx:l,%d1", "3239xxxxxxxx"),
    ("btst.l #$xx,%d0", "080000xx"),
    ("btst.b #$xx,$yyyyyyyy:l", "083900xxyyyyyyyy"),
    ("tst.b $xxxxxxxx:l", "4A39xxxxxxxx"),
    ("addq.l #1,%d0", "5280"),
];

/// The SH-2 instructions of the fixtures, taken from `sh-elf-as`. Immediates
/// and displacements are decimal, so every line is complete.
const SH2_STATEMENTS: [(&str, &str); 25] = [
    ("nop", "0009"),
    ("rts", "000B"),
    ("sleep", "001B"),
    ("mov #1,r0", "E001"),
    ("mov #2,r0", "E002"),
    ("mov #9,r0", "E009"),
    ("mov #11,r0", "E00B"),
    ("mov #32,r1", "E120"),
    ("mov #48,r2", "E230"),
    ("mov #3,r3", "E303"),
    ("mov #4,r3", "E304"),
    ("mov #5,r3", "E305"),
    ("mov #10,r3", "E30A"),
    ("mov #12,r4", "E40C"),
    ("mov.w r0,@(2,r1)", "8111"),
    ("mov.w r0,@(4,r1)", "8112"),
    ("mov.w r0,@(16,r1)", "8118"),
    ("mov.w r0,@(18,r1)", "8119"),
    ("mov.w r0,@(20,r1)", "811A"),
    ("mov.w r2,@r1", "2121"),
    ("add #16,r1", "7110"),
    ("jsr @r1", "410B"),
    ("jmp @r2", "422B"),
    ("bsrf r3", "0303"),
    ("braf r4", "0423"),
];

fn encoding(table: &[(&str, &str)], line: &str) -> Vec<u8> {
    let matched = table.iter().find_map(|&(text, code)| {
        let (mut x, mut y) = (Vec::new(), Vec::new());
        for (want, got) in text.chars().zip(line.chars()) {
            match want {
                'x' if got.is_ascii_hexdigit() => x.push(got),
                'y' if got.is_ascii_hexdigit() => y.push(got),
                _ if want == got => {}
                _ => return None,
            }
        }
        (text.len() == line.len()).then_some((code, x, y))
    });
    let (code, x, y) = matched.unwrap_or_else(|| panic!("no encoding for {line:?}"));
    let (mut x, mut y) = (x.into_iter(), y.into_iter());
    let mut hex = String::from("$");
    for digit in code.chars() {
        hex.push(match digit {
            'x' => x.next().unwrap(),
            'y' => y.next().unwrap(),
            _ => digit,
        });
    }
    literal(&hex)
}

/// Every statement must stand for the captured bytes at its place, operands
/// and widths included, even where the assembler is not installed.
fn check(dialect: &str, source: &str, bytes: &[u8]) {
    let (comment, table) = match dialect {
        "m68k_elf_as" => ('|', &GNU_STATEMENTS[..]),
        "sh_elf_as" => ('!', &SH2_STATEMENTS[..]),
        "asl_z80" => (';', &Z80_STATEMENTS[..]),
        _ => (';', &M68K_STATEMENTS[..]),
    };
    let mut at = 0;
    for line in body(dialect, source).lines() {
        let line = statement(line, comment);
        if line.is_empty() {
            continue;
        }
        if let Some(label) = line.strip_suffix(':') {
            assert!(label.starts_with(&format!("L{at:08X}_")), "{label}");
            continue;
        }
        let (name, fields) = line.split_once(' ').unwrap_or((line, ""));
        let value = match name {
            "db" | "dc.b" | "dc.w" | "dc.l" | ".byte" | ".word" | ".long" | ".uaword" => {
                literal(fields)
            }
            _ if dialect.ends_with("_elf_as") => {
                assert!(!line.contains('$'), "{line}");
                encoding(table, &line.replace("0x", "$"))
            }
            _ => encoding(table, line),
        };
        let end = at + value.len();
        assert_eq!(bytes.get(at..end), Some(&value[..]), "{line}");
        at = end;
    }
    assert_eq!(at, bytes.len());
}

/// The source without the header of its dialect.
fn body<'a>(dialect: &str, source: &'a str) -> &'a str {
    let header = match dialect {
        "m68k_elf_as" => GNU_HEADER,
        "sh_elf_as" => SH2_HEADER,
        "asm68k_68000" => ASM68K_HEADER,
        "asl_68000" => "    cpu 68000\n    supmode on\n    padding off\n    org 0\n",
        "asl_z80" => "    cpu z80\n    org 0\n",
        _ => panic!("no header for {dialect}"),
    };
    source.strip_prefix(header).unwrap()
}

/// Run one assembler step. False means that the program is not installed.
fn run(dir: &Path, program: &str, args: &[&str]) -> bool {
    match Command::new(program).current_dir(dir).args(args).output() {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("Skipping {program}: not installed");
            false
        }
        Err(error) => panic!("{program}: {error}"),
        Ok(output) => {
            assert!(
                output.status.success(),
                "{program}: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            true
        }
    }
}

fn assemble_asl(dir: &Path, expected: &[u8]) {
    if run(dir, "asl", &["-q", "-o", "unit.p", "unit.s"]) {
        assert!(run(dir, "p2bin", &["-q", "unit.p", "unit.bin"]));
        let binary = fs::read(dir.join("unit.bin")).unwrap();
        assert!(binary == expected, "asl changed the unit");
    }
}

fn assemble_asm68k(dir: &Path, expected: &[u8]) {
    let args = ["-w", "-i", "unit.s", "-o", "unit.bin"];
    if run(dir, "clownassembler", &args) {
        let binary = fs::read(dir.join("unit.bin")).unwrap();
        assert!(binary == expected, "clownassembler changed the unit");
    }
}

fn assemble_gnu(dir: &Path, dialect: &str, expected: &[u8]) {
    let (installed, flags): (&[&str], &[&str]) = if dialect == "sh_elf_as" {
        (&["sh-elf-"], &["-big", "-isa=sh2", "--fatal-warnings"])
    } else {
        (&["m68k-elf-", "m68k-linux-gnu-"], &["-m68000"])
    };
    // The pinned Binutils of CI are in `TOP_X32_SDK`, not on PATH.
    let sdk = std::env::var("TOP_X32_SDK").map(|sdk| format!("{sdk}/bin/{}", installed[0]));
    let installed = installed.iter().map(|&prefix| prefix.to_owned());
    let args = [flags, &["-o", "unit.o", "unit.s"][..]].concat();
    let assembler = sdk
        .into_iter()
        .chain(installed)
        .find(|prefix| run(dir, &format!("{prefix}as"), &args));
    if let Some(prefix) = assembler {
        let args = ["-O", "binary", "unit.o", "unit.bin"];
        assert!(run(dir, &format!("{prefix}objcopy"), &args));
        let binary = fs::read(dir.join("unit.bin")).unwrap();
        assert!(binary == expected, "{prefix}as changed the unit");
    }
}

/// Export one unit for GNU `as` and compare it with the unit's bytes.
fn gnu_unit(server: &mut Server, args: Value, manifest: &Value, bytes: &[u8]) -> String {
    let dialect = args["dialect"].as_str().unwrap().to_owned();
    let (gnu, scratch) = source(server, args, manifest);
    check(&dialect, &gnu, bytes);
    assemble_gnu(&scratch.0, &dialect, bytes);
    gnu
}

/// The bytes that the vasm source stands for, checked against the manifest.
fn unit_bytes(server: &mut Server, cpu: Cpu, filter: &Value, manifest: &Value) -> Vec<u8> {
    let (vasm, _) = source(server, request(cpu, "vasm", filter), manifest);
    let bytes = vasm_bytes(cpu, &vasm);
    let digests = Digests::compute(&bytes);
    assert_eq!(manifest["digests"]["sha256"], sha256_hex(&digests.sha256));
    assert_eq!(manifest["digests"]["crc32"], crc32_hex(digests.crc32));
    assert_eq!(manifest["store"]["byte_len"], bytes.len().to_string());
    bytes
}

/// Export one unit in every format and return its AS source. The statements of
/// these fixtures have the same text in ASM68K.
fn unit(server: &mut Server, cpu: Cpu, filter: &Value) -> String {
    let manifest = placements(server, filter);
    let bytes = unit_bytes(server, cpu, filter, &manifest);
    let (asl, scratch) = source(server, request(cpu, "asl", filter), &manifest);
    check(asl_dialect(cpu), &asl, &bytes);
    assemble_asl(&scratch.0, &bytes);
    if cpu == Cpu::M68k {
        let (asm68k, scratch) = source(server, request(cpu, "asm68k", filter), &manifest);
        assert!(
            body("asm68k_68000", &asm68k) == body(asl_dialect(cpu), &asl),
            "ASM68K and AS statements differ"
        );
        assemble_asm68k(&scratch.0, &bytes);
        gnu_unit(server, request(cpu, "gnu_as", filter), &manifest, &bytes);
    }
    asl
}

/// Only the GNU `as` source of a unit, which can hold code of another CPU.
fn gnu(server: &mut Server, args: Value) -> String {
    let filter = args["filter"].clone();
    let manifest = placements(server, &filter);
    let bytes = unit_bytes(server, Cpu::M68k, &filter, &manifest);
    gnu_unit(server, args, &manifest, &bytes)
}

fn m68k_gnu(server: &mut Server, filter: &Value) -> String {
    gnu(server, request(Cpu::M68k, "gnu_as", filter))
}

fn sh2(server: &mut Server, filter: &Value) -> String {
    gnu(server, sh2_request(filter))
}

/// Follow the cursors to the end. Also returns the first one.
fn joined(server: &mut Server, mut args: Value) -> (String, Option<Value>) {
    let (mut text, mut first) = (String::new(), None);
    loop {
        let (value, meta) = page(server, "disasm.export", &args);
        text.push_str(value["source"].as_str().unwrap());
        let Some(cursor) = meta.get("topemu/cursor") else {
            return (text, first);
        };
        first.get_or_insert_with(|| cursor.clone());
        args["cursor"] = cursor.clone();
    }
}

fn assert_has(source: &str, expected: &[&str]) {
    for text in expected {
        assert!(source.contains(text), "missing {text:?}");
    }
}

#[test]
fn linear_cartridge_code_and_names_assemble_without_moving_the_cut() {
    let mut server = open("edges");
    import(&mut server, "m68k", 0x120, "120 Routine");
    capture(&mut server);
    let before = server.session().unwrap().machine.save_state().unwrap();
    let main = unit(&mut server, Cpu::M68k, &json!({"store":2}));
    let after = server.session().unwrap().machine.save_state().unwrap();
    assert_state_unchanged(&before, &after);
    assert_has(
        &main,
        &[
            "_MAIN_VECTOR_RESET_PC:\n",
            "L00000100_0_MAIN_PC_000100:\n    MOVEA.L #$00000120,A0\n    JSR (A0)\n",
            "L00000120_0_Routine:\n    RTS\n",
        ],
    );
    let filter = json!({"store":2});
    for (bad, expected) in [
        (
            json!({"version":2, "format":"asl", "filter":filter}),
            "asl requires dialect asl_68000 or asl_z80.",
        ),
        (
            json!({"version":2, "format":"asl", "dialect":"vasmm68k_mot", "filter":filter}),
            "asl requires dialect asl_68000 or asl_z80.",
        ),
        (
            json!({"version":2, "format":"layout", "dialect":"asl_z80", "filter":filter}),
            "dialect requires format vasm, asl, asm68k or gnu_as.",
        ),
        (
            json!({"version":2, "format":"asm68k", "filter":filter}),
            "asm68k requires dialect asm68k_68000.",
        ),
        (
            json!({"version":2, "format":"asm68k", "dialect":"asl_68000", "filter":filter}),
            "asm68k requires dialect asm68k_68000.",
        ),
        (
            json!({"version":2, "format":"asl", "dialect":"asm68k_68000", "filter":filter}),
            "asl requires dialect asl_68000 or asl_z80.",
        ),
        (
            json!({"version":2, "format":"gnu_as", "filter":filter}),
            "gnu_as requires dialect m68k_elf_as or sh_elf_as.",
        ),
        (
            json!({"version":2, "format":"gnu_as", "dialect":"asl_68000", "filter":filter}),
            "gnu_as requires dialect m68k_elf_as or sh_elf_as.",
        ),
    ] {
        let error = call(&mut server, "disasm.export", bad).unwrap_err();
        assert_eq!(error, expected);
    }
}

#[test]
fn asm68k_spells_displacements_and_keeps_its_own_literals() {
    let mut server = captured("forms");
    let filter = json!({"store":2});
    let manifest = placements(&mut server, &filter);
    let bytes = unit_bytes(&mut server, Cpu::M68k, &filter, &manifest);
    let mut args = request(Cpu::M68k, "asm68k", &filter);
    let (text, scratch) = source(&mut server, args.clone(), &manifest);
    assert!(text.starts_with(ASM68K_HEADER));
    let expected = [
        "L00000100_0_MAIN_PC_000100:",
        "    LEA $00FF0100.L,A0",
        "    MOVE.W #$8000,4(A0)",
        "    MOVE.W 4(A0),D1",
        "    dc.w $3028,$0000 ; MOVE.W (0,A0),D0",
        "    dc.w $D27C,$0001 ; ADD.W #$0001,D1",
        "    ADDI.W #$0001,D1",
        "    MOVE.W D1,-2(A0)",
        "    MOVE.W #$FFFF,$FFFFFF00.W",
        "    MOVEM.L D0-D1,-(A7)",
        "    MOVEM.L (A7)+,D0-D1",
        "    LSL.W #2,D1",
        "    STOP #$2700\n",
    ]
    .join("\n");
    assert!(text.contains(&expected), "{text}");
    assemble_asm68k(&scratch.0, &bytes);

    let page = call(&mut server, "disasm.export", args.clone()).unwrap();
    let losses: Vec<_> = page["losses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|loss| loss["reason"] != "unclassified")
        .map(|loss| (&loss["reason"], &loss["start"], &loss["end"]))
        .collect();
    let reason = json!("unverified_encoding");
    let (start, middle, end) = (json!("272"), json!("276"), json!("280"));
    assert_eq!(
        losses,
        [(&reason, &start, &middle), (&reason, &middle, &end)]
    );

    args["limit"] = 3.into();
    let (pages, _) = joined(&mut server, args);
    assert_eq!(pages, text);
    let (again, _) = source(
        &mut captured("forms"),
        request(Cpu::M68k, "asm68k", &filter),
        &manifest,
    );
    assert_eq!(again, text);
}

/// Code of another CPU has no 68000 statement, only bytes and a loss.
fn assert_foreign_code_is_literal(server: &mut Server, store: u8, code: &str) {
    let filter = json!({"store":store});
    unit(server, Cpu::M68k, &filter);
    let mut args = request(Cpu::M68k, "asm68k", &filter);
    args["limit"] = 1024.into();
    let page = call(server, "disasm.export", args).unwrap();
    assert!(page["page"].get("next").is_none());
    let text = page["source"].as_str().unwrap();
    assert!(text.contains(code), "{text}");
    for line in text.strip_prefix(ASM68K_HEADER).unwrap().lines() {
        let line = statement(line, ';');
        assert!(
            line.is_empty() || line.ends_with(':') || line.starts_with("dc."),
            "{line}"
        );
    }
    let at = |value: &Value| value.as_str().unwrap().parse::<u64>().unwrap();
    let foreign: u64 = page["losses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|loss| loss["reason"] == "unmatched_producer")
        .map(|loss| at(&loss["end"]) - at(&loss["start"]))
        .sum();
    assert!(foreign > 0);
    assert_eq!(foreign, at(&page["totals"]["code_bytes"]));
}

#[test]
fn asm68k_keeps_z80_and_sh2_code_literal() {
    let mut server = captured("units");
    // LD A,($0009) / LD ($1000),A / JP $2009
    let driver = "dc.b $3A,$09,$00,$32,$00,$10,$C3,$09,$20 ; unmatched producer";
    assert_foreign_code_is_literal(&mut server, 4, driver);
    let mut server = captured_mars("edges");
    // Both boot ROMs start with MOV #$20,R1.
    for store in [14, 15] {
        assert_foreign_code_is_literal(&mut server, store, "dc.w $E120");
    }
}

#[test]
fn banked_cartridge_units_keep_physical_offsets() {
    let mut server = captured("banks");
    let filter = json!({"store":2});
    let main = unit(&mut server, Cpu::M68k, &filter);
    assert_has(
        &main,
        &[
            "; SSF2_BANK_1 ($A130F3)\n",
            "L00100000_0_MAIN_PC_080000:\n    NOP\n    RTS\n",
            "L00180000_0_MAIN_PC_080000:\n    NOP\n    RTS\n",
        ],
    );
    // Two MiB cannot be a Z80 target.
    let request = request(Cpu::Z80, "asl", &filter);
    let error = call(&mut server, "disasm.export", request).unwrap_err();
    assert!(error.contains("asl_z80"), "{error}");
}

#[test]
fn sound_unit_pages_join_and_refuse_a_cursor_from_older_names() {
    let mut server = captured("units");
    let filter = json!({"store":4});
    let sound = unit(&mut server, Cpu::Z80, &filter);
    // The driver runs on through the mirror at $2000.
    assert_has(
        &sound,
        &[
            "L00000000_0_SOUND_PC_000000:\n    LD A,(00009h)\n    LD (01000h),A\n    JP 02009h\n",
            "L00000009_0_SOUND_PC_002009:\n    NOP\n    JP 02009h\n",
        ],
    );
    assert_eq!(sound, unit(&mut captured("units"), Cpu::Z80, &filter));

    let mut args = request(Cpu::Z80, "asl", &filter);
    args["limit"] = 64.into();
    let (text, first) = joined(&mut server, args.clone());
    assert_eq!(text, sound);

    // Only the mirror that the Z80 ran can name an executed byte. The driver
    // also read this one through the other mirror, which proves no PC.
    import(&mut server, "z80", 9, "9 Wrong");
    import(&mut server, "z80", 0x2009, "2009 Loop");
    args["cursor"] = first.unwrap();
    let error = call(&mut server, "disasm.export", args).unwrap_err();
    assert_eq!(error, "Stale or incompatible evidence cursor.");
    let named = unit(&mut server, Cpu::Z80, &filter);
    assert_has(
        &named,
        &["L00000009_0_Loop:\nL00000009_1_SOUND_PC_002009:\n    NOP\n"],
    );
    assert!(!named.contains("Wrong"));
}

fn installation(server: &mut Server, store: u8, start: &str, bytes: &str) -> Value {
    let args = json!({"store":store, "limit":64});
    let history = call(server, "mcd.overlays", args).unwrap();
    let records = history["records"].as_array().unwrap();
    records
        .iter()
        .find(|row| row["start"] == start && row["bytes"] == bytes)
        .unwrap_or_else(|| panic!("no {bytes} at {start}: {history}"))["generation"]
        .clone()
}

#[test]
fn each_ram_generation_has_its_own_unit() {
    let mut server = captured("overlays");
    for (store, cpu, start, bytes, name, code) in [
        (3, Cpu::M68k, "512", "7001", "WORK_RAM", "MOVEQ #1,D0"),
        (3, Cpu::M68k, "512", "7002", "WORK_RAM", "MOVEQ #2,D0"),
        (4, Cpu::Z80, "0", "00", "SOUND_RAM", "NOP"),
        // The replacement never ran.
        (4, Cpu::Z80, "0", "76", "SOUND_RAM", "db 076h"),
    ] {
        let generation = installation(&mut server, store, start, bytes);
        let filter = json!({"store":store, "generation":generation});
        let source = unit(&mut server, cpu, &filter);
        let base = start.parse::<u32>().unwrap();
        let end = format!(
            "_{name}_G{}_{base:06X}:\n    {code}\n",
            generation.as_str().unwrap()
        );
        assert!(source.ends_with(&end), "{source}");
    }
    let whole = unit(&mut server, Cpu::M68k, &json!({"store":3}));
    assert_has(
        &whole,
        &["L00000200_0_MAIN_PC_FF0200:\n    MOVEQ #2,D0\n    RTS\n"],
    );
    assert!(!whole.contains("MOVEQ #1"));
    let missing = json!({"store":3, "generation":"999999"});
    let missing = request(Cpu::M68k, "asl", &missing);
    assert!(call(&mut server, "disasm.export", missing).is_err());
}

fn assert_shared_routine_is_raw(server: &mut Server) {
    let manifest = placements(server, &json!({"store":14}));
    let at = |value: &Value| value.as_str().unwrap().parse::<u64>().unwrap();
    let spans = manifest["spans"].as_array().unwrap();
    let routine = spans
        .iter()
        .find(|span| (at(&span["start"])..at(&span["end"])).contains(&0x2_0100))
        .unwrap();
    assert_eq!(routine["kind"], "raw_fallback");
    assert!(routine.get("logical_start").is_none_or(Value::is_null));
    // Nothing else ran from Word RAM.
    assert_eq!(manifest["totals"]["code_bytes"], "0");
}

/// Record the 32X CD program until just before it pulses the SH-2 reset.
/// The restart takes the vectors at $8, where the "edges" firmware has code.
/// The exceptions that follow can fill the journal, and no RAM installation
/// is provably live after a loss.
fn captured_tower(path: &str) -> Server {
    let mut server = mars::open_joint(path);
    call(&mut server, "cdl.start", json!({})).unwrap();
    let point = json!({"cpu":"main", "address":0x334});
    call(&mut server, "breakpoint.create", point).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(run["breakpoint_hit"]["pc"], 0x334);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    server
}

#[test]
fn mega_cd_units_separate_main_sub_and_shared_code() {
    let mut plain = controllers::edge_server();
    capture(&mut plain);
    for mut server in [plain, captured_tower("edges")] {
        import(&mut server, "mcd-m68k", 8, "8 SubEntry");
        let main = unit(&mut server, Cpu::M68k, &json!({"store":9}));
        assert_has(
            &main,
            &[
                "_MAIN_VECTOR_RESET_PC:\n",
                "L00000200_0_MAIN_PC_000200:\n",
                "    MOVE.W #$0100,$00A11100.L\n",
            ],
        );
        assert!(!main.contains("SubEntry"));
        let program = unit(&mut server, Cpu::M68k, &json!({"store":10}));
        assert_has(
            &program,
            &[
                "_SUB_VECTOR_RESET_PC:\n",
                "L00000008_0_SUB_PC_000008:\n",
                "_SubEntry:\n",
                "    LEA $000A0100.L,A0\n    JSR (A0)\n",
            ],
        );
        // Both CPUs ran this routine, each at an address of its own.
        let word = unit(&mut server, Cpu::M68k, &json!({"store":14}));
        assert_has(
            &word,
            &["L00020100_0_MAIN_PC_220100:\nL00020100_1_SUB_PC_0A0100:\n    dc.b $70,$42"],
        );
        assert!(!word.contains("MOVEQ"));
        assert_shared_routine_is_raw(&mut server);
        let sound = unit(&mut server, Cpu::Z80, &json!({"store":4}));
        assert_has(
            &sound,
            &["L00000000_0_SOUND_PC_000000:\n    LD HL,00006h\n    JP (HL)\n"],
        );
    }
}

#[test]
fn split_word_ram_code_stays_raw() {
    let mut server = mars::open_joint("tower");
    call(&mut server, "cdl.start", json!({})).unwrap();
    let point = json!({"cpu":"main", "address":0xff_0002});
    call(&mut server, "breakpoint.create", point).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(run["breakpoint_hit"]["pc"], 0xff_0002);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let word = unit(&mut server, Cpu::M68k, &json!({"store":14}));
    assert!(!word.contains("MOVEQ"));
    assert!(!word.contains("_PC_"));
}

/// Record a 32X cartridge until its SH-2s sleep. The 68000 program ends in a
/// loop. A whole frame of it overflows the journal, and no RAM generation is
/// provably live after a loss.
fn captured_mars(path: &str) -> Server {
    let mut server = mars::open(path);
    call(&mut server, "cdl.start", json!({})).unwrap();
    let step = json!({"cpu":"m68k", "count":300});
    let step = call(&mut server, "run.step", step).unwrap();
    assert_eq!(step["completed"], true);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    server
}

#[test]
fn mars_units_cover_the_68000_and_the_z80() {
    let mut server = captured_mars("edges");
    let cart = unit(&mut server, Cpu::M68k, &json!({"store":2}));
    assert_has(
        &cart,
        &[
            "L00000200_0_MAIN_PC_000200:\n    MOVE.W #$33FC,$00FF0000.L\n",
            "    LEA $00FF0000.L,A0\n    JMP (A0)\n",
        ],
    );
    let work = unit(&mut server, Cpu::M68k, &json!({"store":3}));
    assert_has(
        &work,
        &[
            "L00000000_0_MAIN_PC_FF0000:\n    MOVE.W #$5A67,$00FF0100.L\n",
            "    ADDQ.L #1,D0\n",
        ],
    );
    let sound = unit(&mut server, Cpu::Z80, &json!({"store":4}));
    assert_has(
        &sound,
        &["L00000000_0_SOUND_PC_000000:\n    LD HL,00006h\n    JP (HL)\n"],
    );
}

#[test]
fn svp_program_code_stays_literal_in_the_68000_unit() {
    let mut server = open("svp");
    call(&mut server, "cdl.start", json!({})).unwrap();
    for cpu in ["ssp1601", "m68k"] {
        call(&mut server, "run.step", json!({"cpu":cpu, "count":2})).unwrap();
    }
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let main = unit(&mut server, Cpu::M68k, &json!({"store":2}));
    // AS picks the size of a branch, so BRA is literal too.
    assert_has(
        &main,
        &[
            "L00000100_0_MAIN_PC_000100:\n    dc.w $60FE ; BRA",
            "L00000800_0_SVP_PC_000400:\n    dc.w $0810,$4321",
        ],
    );
    unit(&mut server, Cpu::Z80, &json!({"store":4}));
}

#[test]
fn dense_names_split_spans_and_mirrors_stay_bounded() {
    use std::fmt::Write as _;

    let mut server = captured("mirrors");
    // An import replaces the names of its whole 4 KiB window, so the mirror
    // that also holds the dense names has to load with them.
    let mut input = String::from("FF0200 Mirror_FF\n");
    for i in 0..300 {
        writeln!(input, "{:X} Label_{i}", 0xff_0400 + i).unwrap();
    }
    import(&mut server, "m68k", 0xff_0400, &input);
    for bank in 0xe0..=0xfe {
        let address = (bank << 16) | 0x200;
        let name = format!("{address:X} Mirror_{bank:X}");
        import(&mut server, "m68k", address, &name);
    }
    let filter = json!({"store":3});
    let work = unit(&mut server, Cpu::M68k, &filter);
    for (name, count) in [("_Label_", 300), ("_Mirror_", 32), ("_MAIN_PC_", 32)] {
        assert_eq!(work.matches(name).count(), count, "{name}");
    }
    // One byte with 32 addresses has no single PC.
    assert_has(&work, &[":\n    dc.b $4E,$75"]);
    assert!(!work.contains("RTS"));
    let manifest = placements(&mut server, &filter);
    assert_eq!(manifest["totals"]["label_count"], "364");
}

#[test]
fn gnu_source_spells_out_main_sub_and_overlay_code() {
    let mut server = captured("edges");
    let filter = json!({"store":2});
    let main = m68k_gnu(&mut server, &filter);
    assert_has(
        &main,
        &["L00000100_0_MAIN_PC_000100:\n    movea.l #0x00000120,%a0\n    jsr (%a0)\n"],
    );
    let mut args = request(Cpu::M68k, "gnu_as", &filter);
    args["limit"] = 4.into();
    let (text, cursor) = joined(&mut server, args);
    assert_eq!(text, main);
    assert!(cursor.is_some());
    assert_eq!(main, m68k_gnu(&mut captured("edges"), &filter));

    let mut server = captured("overlays");
    for (bytes, code) in [("7001", "moveq #1,%d0"), ("7002", "moveq #2,%d0")] {
        let generation = installation(&mut server, 3, "512", bytes);
        let source = m68k_gnu(&mut server, &json!({"store":3, "generation":generation}));
        assert!(
            source.ends_with(&format!("_000200:\n    {code}\n")),
            "{source}"
        );
    }

    let mut server = captured_tower("edges");
    let main = m68k_gnu(&mut server, &json!({"store":9}));
    assert_has(&main, &["    move.w #0x0100,0x00A11100:l\n"]);
    let sub = m68k_gnu(&mut server, &json!({"store":10}));
    assert_has(&sub, &["    lea 0x000A0100:l,%a0\n    jsr (%a0)\n"]);
}

#[test]
fn gnu_source_keeps_the_code_of_other_processors_literal() {
    let mut server = open("svp");
    call(&mut server, "cdl.start", json!({})).unwrap();
    for cpu in ["ssp1601", "m68k"] {
        call(&mut server, "run.step", json!({"cpu":cpu, "count":2})).unwrap();
    }
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let main = m68k_gnu(&mut server, &json!({"store":2}));
    assert_has(
        &main,
        &[
            "L00000100_0_MAIN_PC_000100:\n    .word 0x60FE | BRA",
            "L00000800_0_SVP_PC_000400:\n    .word 0x0810,0x4321",
        ],
    );

    let mut server = captured("units");
    let filter = json!({"store":4});
    let sound = m68k_gnu(&mut server, &filter);
    assert_has(
        &sound,
        &[
            "L00000000_0_SOUND_PC_000000:\n    .",
            " | unmatched producer\n",
        ],
    );
    let args = request(Cpu::M68k, "gnu_as", &filter);
    let page = call(&mut server, "disasm.export", args).unwrap();
    assert_eq!(page["losses"][0]["start"], "0");
    assert_eq!(page["losses"][0]["reason"], "unmatched_producer");
}

/// The losses on the first page, as start offsets with their reasons.
fn losses(server: &mut Server, filter: &Value) -> Vec<(String, String)> {
    let page = call(server, "disasm.export", sh2_request(filter)).unwrap();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let rows = page["losses"].as_array().unwrap();
    rows.iter()
        .map(|row| (text(&row["start"]), text(&row["reason"])))
        .collect()
}

#[test]
fn sh2_source_spells_out_both_boot_roms() {
    let boards = [
        (captured_mars("edges"), [(14, "MASTER"), (15, "SLAVE")]),
        (captured_tower("edges"), [(20, "MASTER"), (21, "SLAVE")]),
    ];
    for (mut server, stores) in boards {
        for (store, cpu) in stores {
            let boot = sh2(&mut server, &json!({"store":store}));
            let entry = format!(
                "_{cpu}_PC_000008:\n    mov #32,r1\n    jsr @r1\n    nop\n    \
                 mov #48,r2\n    jmp @r2\n    nop\n"
            );
            assert_has(
                &boot,
                &[
                    &entry,
                    "    mov #10,r3\n    bsrf r3\n    nop\n",
                    "    mov #12,r4\n    braf r4\n    nop\n",
                    "    sleep\n",
                ],
            );
            assert!(!boot.contains("unmatched producer"));
        }
    }
}

#[test]
fn sh2_source_pages_join_and_keep_pc_relative_loads_literal() {
    let mut server = captured_mars("sdram");
    let filter = json!({"store":14, "producer":3});
    let boot = sh2(&mut server, &filter);
    assert_has(
        &boot,
        &[
            "_MASTER_PC_000010:\n    .uaword 0xD112 ! mov.l @(72,pc),r1\n    mov #11,r0\n    \
             mov.w r0,@(2,r1)\n",
            "    .uaword 0x921A ! mov.w @(52,pc),r2\n    mov.w r2,@r1\n    jsr @r1\n    nop\n",
            "    sleep\n",
        ],
    );
    let load = ("16".to_owned(), "unverified_encoding".to_owned());
    assert!(losses(&mut server, &filter).contains(&load));

    let mut args = sh2_request(&filter);
    args["limit"] = 8.into();
    let (text, cursor) = joined(&mut server, args);
    assert_eq!(text, boot);
    assert!(cursor.is_some());
    assert_eq!(boot, sh2(&mut captured_mars("sdram"), &filter));
}

#[test]
fn cartridge_source_separates_the_68000_and_both_sh2s() {
    let mut server = captured_mars("sdram");
    let (_, routines) = mars::sdram_cartridge();
    let pc = 0x0200_0000 + routines;
    let master = format!("_MASTER_PC_{pc:06X}:\n    ");
    let slave = format!("_SLAVE_PC_{:06X}:\n    ", pc + 8);
    // Both CPUs ran the third routine, so it has no single producer.
    let shared = "0xE3,0x05,0x00,0x0B,0x00,0x09";

    let filter = json!({"store":2});
    let program = sh2(&mut server, &filter);
    assert_has(
        &program,
        &[
            "_MAIN_PC_000200:\n    .uaword 0x33FC,",
            " ! unmatched producer\n",
            &format!("{master}mov #3,r3\n    rts\n    nop\n"),
            &format!("{slave}mov #4,r3\n    rts\n    nop\n"),
            shared,
        ],
    );
    assert!(!program.contains("mov #5,r3"));

    let main = unit(&mut server, Cpu::M68k, &filter);
    assert_has(&main, &["    LEA $00FF0000.L,A0\n    JMP (A0)\n"]);
    let main = m68k_gnu(&mut server, &filter);
    assert_has(
        &main,
        &[
            &format!("{master}.word 0xE303,0x000B,0x0009 | unmatched producer\n"),
            &format!("{slave}.word 0xE304,0x000B,0x0009 | unmatched producer\n"),
        ],
    );

    // One CPU selected. The shared routine still has two producers.
    let slave = sh2(&mut server, &json!({"store":2, "producer":4}));
    assert_has(&slave, &["mov #4,r3\n    rts\n    nop\n", shared]);
    for other in ["mov #3,r3", "mov #5,r3", "unmatched producer"] {
        assert!(!slave.contains(other), "{other}");
    }

    let sound = json!({"store":4});
    let driver = sh2(&mut server, &sound);
    assert_has(&driver, &["_SOUND_PC_000000:\n    ."]);
    let first = ("0".to_owned(), "unmatched_producer".to_owned());
    assert_eq!(losses(&mut server, &sound)[0], first);
}

/// The addresses at which one CPU ran the instruction at a physical offset.
fn executed_at(server: &mut Server, store: u8, producer: u8, start: u32) -> Vec<u32> {
    let filter = json!({
        "store":store, "producer":producer,
        "start":start.to_string(), "end":(start + 1).to_string(),
    });
    let cdl = call(server, "cdl.get", json!({"version":2, "filter":filter})).unwrap();
    let ranges = cdl["ranges"].as_array().unwrap();
    let pcs: BTreeSet<u32> = ranges
        .iter()
        .filter(|range| range["kind"] == "opcode")
        .map(|range| range["location"]["logical"]["index"].as_str().unwrap())
        .map(|index| index.parse().unwrap())
        .collect();
    pcs.into_iter().collect()
}

/// The kinds and first PCs of the spans that hold a routine of six bytes.
fn routine_spans(manifest: &Value, start: u32) -> Vec<(&str, Option<u32>)> {
    let at = |value: &Value| value.as_str().unwrap().parse::<u32>().unwrap();
    let spans = manifest["spans"].as_array().unwrap();
    spans
        .iter()
        .filter(|span| at(&span["start"]) < start + 6 && start < at(&span["end"]))
        .map(|span| {
            let pc = span.get("logical_start").filter(|pc| !pc.is_null());
            (span["kind"].as_str().unwrap(), pc.map(at))
        })
        .collect()
}

#[test]
fn cartridge_routines_with_two_cpus_or_two_addresses_are_raw() {
    const CACHED: u32 = 0x0200_0000;
    const THROUGH: u32 = 0x2200_0000;
    // The views through which the Master and the Slave ran each routine.
    const RUNS: [(u32, [&[u32]; 2]); 5] = [
        (0, [&[CACHED], &[]]),
        (8, [&[], &[CACHED]]),
        (16, [&[CACHED], &[CACHED]]),
        (24, [&[CACHED, THROUGH], &[]]),
        (32, [&[], &[CACHED, THROUGH]]),
    ];
    let mut server = captured_mars("sdram");
    let (_, routines) = mars::sdram_cartridge();
    for (offset, views) in RUNS {
        let start = routines + offset;
        for (producer, views) in [3, 4].into_iter().zip(views) {
            let expected: Vec<_> = views.iter().map(|view| view + start).collect();
            assert_eq!(executed_at(&mut server, 2, producer, start), expected);
        }
    }

    // Also with the only CPU that ran the routine selected.
    for producer in [None, Some(3), Some(4)] {
        let mut filter = json!({"store":2});
        if let Some(producer) = producer {
            filter["producer"] = producer.into();
        }
        let manifest = placements(&mut server, &filter);
        for (offset, owner) in [(0, 3), (8, 4)] {
            if producer.is_none_or(|id| id == owner) {
                let start = routines + offset;
                let code = [("code", Some(CACHED + start))];
                assert_eq!(routine_spans(&manifest, start), code);
            }
        }
        for offset in [16, 24, 32] {
            let spans = routine_spans(&manifest, routines + offset);
            assert!(!spans.is_empty());
            assert!(spans.iter().all(|span| *span == ("raw_fallback", None)));
        }
        let source = sh2(&mut server, &filter);
        assert_has(
            &source,
            &[
                "0xE3,0x05,0x00,0x0B,0x00,0x09",
                "0xE3,0x06,0x00,0x0B,0x00,0x09",
                "0xE3,0x07,0x00,0x0B,0x00,0x09",
            ],
        );
        for (cpu, offset) in [("MASTER", 24), ("SLAVE", 32)] {
            let label = format!(
                "_{cpu}_PC_{:06X}:\n    .byte 0xE3,",
                THROUGH + routines + offset
            );
            assert_has(&source, &[&label]);
        }
        for code in ["mov #5,r3", "mov #6,r3", "mov #7,r3"] {
            assert!(!source.contains(code), "{code}");
        }
    }
}

#[test]
fn sh2_source_follows_sdram_generations_and_keeps_aliases_raw() {
    for (mut server, store) in [(captured_mars("sdram"), 9), (captured_tower("sdram"), 15)] {
        for (cpu, start) in [("MASTER", 0x100), ("SLAVE", 0x200)] {
            for (bytes, code) in [("e001", "mov #1,r0"), ("e002", "mov #2,r0")] {
                let generation = installation(&mut server, store, &start.to_string(), bytes);
                let source = sh2(
                    &mut server,
                    &json!({"store":store, "generation":generation}),
                );
                let generation = generation.as_str().unwrap();
                assert_has(
                    &source,
                    &[&format!("_32X_SDRAM_G{generation}_{start:06X}:\n")],
                );
                let end = format!("_{cpu}_PC_{:06X}:\n    {code}\n", 0x2600_0000 + start);
                assert!(source.ends_with(&end), "{source}");
            }
        }
        // The live bytes. The second routine ran at two addresses.
        let whole = sh2(&mut server, &json!({"store":store}));
        for (cpu, start) in [("MASTER", 0x100), ("SLAVE", 0x200)] {
            let routine = format!(
                "_{cpu}_PC_{:06X}:\n    mov #2,r0\n    rts\n    nop\n",
                0x2600_0000 + start
            );
            let alias = format!(
                "_{cpu}_PC_{:06X}:\n    .byte 0x00,0x09,0x00,0x0B,0x00,0x09",
                0x0600_0010 + start
            );
            assert_has(&whole, &[&routine, &alias]);
        }
        assert!(!whole.contains("mov #1,r0"));
    }
}

#[test]
fn integrity_mode_refuses_an_active_capture() {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x60fe]);
    let mut core = NativeSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let probe = core.probe().unwrap();
    probe.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    let mut server = open("edges");
    let session = server.session().unwrap();
    let frozen = crate::evidence::freeze(probe, &session.symbols)
        .unwrap()
        .unwrap();
    session.evidence.publish(Some(frozen));

    let filter = json!({"store":2});
    let layout = json!({"version":2, "format":"layout", "filter":filter});
    call(&mut server, "disasm.export", layout.clone()).unwrap();
    let mut requests = vec![layout];
    for args in [
        request(Cpu::M68k, "asl", &filter),
        request(Cpu::M68k, "asm68k", &filter),
        request(Cpu::M68k, "gnu_as", &filter),
        sh2_request(&filter),
    ] {
        let page = call(&mut server, "disasm.export", args.clone()).unwrap();
        let dialect = args["dialect"].as_str().unwrap();
        body(dialect, page["source"].as_str().unwrap());
        requests.push(args);
    }
    core.set_integrity_mode(true).unwrap();
    for args in requests {
        let error = call(&mut server, "disasm.export", args).unwrap_err();
        assert_eq!(error, "The session refused the operation.");
    }

    for mut locked in [open("integrity"), mars::open("integrity")] {
        let error = call(&mut locked, "cdl.start", json!({})).unwrap_err();
        assert!(error.contains("No debugger probe"), "{error}");
        let args = sh2_request(&json!({"store":2}));
        assert!(call(&mut locked, "disasm.export", args).is_err());
    }
}
