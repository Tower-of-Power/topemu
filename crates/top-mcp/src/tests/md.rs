// SPDX-License-Identifier: MPL-2.0
use std::{cell::RefCell, fmt::Write, fs};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_core::{Board, Md};
use top_host_api::{DebugError, MdProbeExt};
use top_session::NativeSession;

use super::{call, machine::TestMachine, native::Scratch};
use crate::{LoadRequest, Machine, Opener, Result, Server};

#[path = "../../../top-core/tests/support/mod.rs"]
mod fixture;
mod interchange;
mod segments;
mod source;

const TOOL: &str = "md.dump_z80_driver";
const DRIVER: &[u8] = &[
    0x18, 0xfe, // JR to self
    0xdd, 0xfd, 0xfd, 0xcb, 0xfe, 0x46, // BIT 0,(IY-2)
    0xfd, 0xdd, 0x36, 5, 0xab, // LD (IX+5),$AB
    0xdd, 0xcb, 1, // incomplete indexed bit operation
];

fn staged_dma(rom: &mut Vec<u8>) {
    fixture::write(rom, 0xff_0020, 0x1234, true);
    for layout in [
        [0x8114, 0x8200, 0x8300, 0x8400, 0x8500, 0x8c00, 0x8d00],
        [0x8114, 0x8208, 0x8304, 0x8401, 0x8502, 0x8c87, 0x8d01],
    ] {
        for word in layout.into_iter().chain([
            0x9000, 0x8f02, 0x9301, 0x9400, 0x9510, 0x9680, 0x977f, 0x4000, 0x0080,
        ]) {
            fixture::write(rom, 0xc0_0004, word, true);
        }
        // Drain the FIFO, then replace only the low byte via another mirror.
        fixture::emit(rom, &[0x4e71; 32]);
        fixture::write(rom, 0xe0_0021, 0xab, false);
    }
    fixture::emit(rom, &[0x60fe]);
}

// Two output bytes copied from the preceding Work RAM byte. DMA then
// samples that same word. Leave a second descriptor in unexecuted data.
fn compressed_dma(rom: &mut Vec<u8>) {
    fixture::emit(
        rom,
        &[
            0x4e71, 0x4e71, 0x227c, 0xff, 0x0020, // MOVEA.L #$ff0020,A1
            0x207c, 0, 0x0400, // MOVEA.L #$400,A0
            0x720f, 0x3018, 0xe058, // MOVEQ #15,D1 / MOVE.W (A0)+,D0 / ROR.W #8,D0
            0xe248, 0x6504, 0x51c9, 0xfffa, // LSR.W #1,D0 / BCS.S copy / DBF D1,shift
            0x74ff, 0x7601, // MOVEQ #-1,D2 / MOVEQ #1,D3
            0x12f1, 0x2000, 0x51cb, 0xfffa, // MOVE.B (A1,D2.W),(A1)+ / DBF D3,copy
        ],
    );
    for word in [
        0x8114, 0x8f02, 0x9301, 0x9400, 0x9510, 0x9680, 0x977f, 0x4000, 0x0080,
    ] {
        fixture::write(rom, 0xc0_0004, word, true);
    }
    fixture::emit(rom, &[0x4e72, 0x2700]);
    rom.resize(0x402, 0);
    rom.extend_from_within(0x104..0x12a);
}

fn reloaded_code(rom: &mut Vec<u8>) {
    fixture::sound_boot(rom, &[0x00, 0x76]);
    for word in [0x7001, 0x7002] {
        fixture::write(rom, 0xff_0200, word, true);
        fixture::write(rom, 0xff_0202, 0x4e75, true);
        fixture::emit(rom, &[0x4eb9, 0xff, 0x200]);
    }
    fixture::write(rom, 0xa1_1100, 0x100, true);
    fixture::emit(rom, &[0x0839, 0, 0x00a1, 0x1100, 0x66f6]);
    fixture::write(rom, 0xa0_0000, 0x76, false);
    fixture::emit(rom, &[0x4e72, 0x2700]);
}

fn banked_code(rom: &mut Vec<u8>) {
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.extend_from_slice(b"SEGA SSF        ");
    rom.resize(0x200, 0);
    for bank in [2, 3] {
        fixture::write(rom, 0xa1_30f3, bank, false);
        fixture::emit(rom, &[0x4eb9, 8, 0]); // JSR $080000
    }
    fixture::emit(rom, &[0x4e72, 0x2700]);
    for bank in [2, 3] {
        rom.resize(bank * 0x8_0000, 0);
        fixture::emit(rom, &[0x4e71, 0x4e75]); // Same bytes, different banks.
    }
    rom.resize(0x20_0000, 0);
}

fn psg_code(rom: &mut Vec<u8>) {
    fixture::write(rom, 0xc0_0010, 0x9f, true);
    fixture::write(rom, 0xc0_0010, 0x9f, false);
    fixture::emit(rom, &[0x4e72, 0x2700]);
}

/// One routine in Work RAM, called through each of its 32 mirrors.
fn mirrored_code(rom: &mut Vec<u8>) {
    fixture::write(rom, 0xff_0200, 0x4e75, true);
    for bank in 0xe0..=0xff {
        fixture::emit(rom, &[0x4eb9, bank, 0x200]);
    }
    fixture::emit(rom, &[0x4e72, 0x2700]);
}

/// LD A,($0009) / LD ($1000),A / JP $2009, then NOP / JP $2009 in the mirror.
/// The first instruction reads the NOP through the other mirror.
fn mirrored_driver(rom: &mut Vec<u8>) {
    let driver = [0x3a, 9, 0, 0x32, 0, 0x10, 0xc3, 9, 0x20, 0, 0xc3, 9, 0x20];
    fixture::sound_boot(rom, &driver);
    fixture::emit(rom, &[0x4e72, 0x2700]);
}

/// MOVE.W $00923A,D0 / delay into the next field / MOVE.B $009245,D0
fn table_code(rom: &mut Vec<u8>) {
    fixture::emit(rom, &[0x3039, 0, 0x923a, 0x303c, 0x4000, 0x51c8, 0xfffe]);
    fixture::emit(rom, &[0x1039, 0, 0x9245, 0x60fe]);
    rom.resize(0x9246, 0);
    rom[0x923a..0x923c].copy_from_slice(&0x1234_u16.to_be_bytes());
    rom[0x9245] = 0x56;
}

/// Encodings that ASM68K and AS spell or keep literal in different ways.
fn forms_code(rom: &mut Vec<u8>) {
    fixture::emit(
        rom,
        &[
            0x41f9, 0xff, 0x0100, // LEA $ff0100,A0
            0x317c, 0x8000, 4, 0x3228, 4, // MOVE.W #$8000,4(A0) / MOVE.W 4(A0),D1
            0x3028, 0, // MOVE.W 0(A0),D0 with its extension word
            0xd27c, 1, 0x0641, 1, // ADD.W #1,D1 / ADDI.W #1,D1
            0x3141, 0xfffe, // MOVE.W D1,-2(A0)
            0x31fc, 0xffff, 0xff00, // MOVE.W #$ffff,$ffffff00.W
            0x48e7, 0xc000, 0x4cdf, 3, // Push and pop D0-D1.
            0xe549, 0x4e72, 0x2700, // LSL.W #2,D1 / STOP
        ],
    );
}

fn gen_coverage(rom: &mut Vec<u8>) {
    // A word at the end of Work RAM, one byte on the odd SRAM
    // lane, then a RAM upload whose first opcode reads its last byte.
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.resize(0x200, 0);
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
    fixture::write(rom, 0xa1_30f1, 3, false);
    fixture::emit(rom, &[0x3039, 0xff, 0xfffe, 0x1039, 0x20, 3]);
    fixture::sound_boot(rom, &[0x3a, 0xff, 0x1f, 0x76]);
    fixture::emit(rom, &[0x60fe]);
    rom.resize(0x400, 0);
}

fn svp_session(rom: &[u8], path: &std::path::Path) -> NativeSession<Md> {
    let mut irom = [0; 2048];
    irom[..2].copy_from_slice(&0x0065_u16.to_be_bytes());
    if path == std::path::Path::new("svp-wrap") {
        irom[0x7f8..0x7fa].copy_from_slice(&0xffff_u16.to_be_bytes());
        irom[0x7fe..].copy_from_slice(&0x0810_u16.to_be_bytes());
    }
    let firmware = if path == std::path::Path::new("svp") {
        &[][..]
    } else {
        &irom[..]
    };
    top_session::MdSettings::default()
        .load(
            rom,
            top_core::cartridge::Format::Auto,
            Box::default(),
            firmware,
            std::num::NonZeroU64::MIN,
        )
        .unwrap()
}

struct DriverOpener;

impl Opener for DriverOpener {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let mut rom = fixture::header();
        let svp = matches!(
            request.path.to_str(),
            Some("svp" | "svp-irom" | "svp-locked" | "svp-wrap")
        );
        if svp {
            fixture::emit(&mut rom, &[0x60fe]);
            rom.resize(0x800, 0);
            rom[0x1c8..0x1ca].copy_from_slice(b"SV");
            rom[0x1ce..0x1d0].copy_from_slice(&0x0400_u16.to_be_bytes());
            fixture::emit(&mut rom, &[0x0810, 0x4321, 0x4c00, 0x0402, 0x0810]);
        } else if request.path == std::path::Path::new("overlays") {
            reloaded_code(&mut rom);
        } else if request.path == std::path::Path::new("psg") {
            psg_code(&mut rom);
        } else if request.path == std::path::Path::new("banks") {
            banked_code(&mut rom);
        } else if request.path == std::path::Path::new("mirrors") {
            mirrored_code(&mut rom);
        } else if request.path == std::path::Path::new("units") {
            mirrored_driver(&mut rom);
        } else if request.path == std::path::Path::new("edges") {
            // MOVEA.L #$120,A0 / JSR (A0) twice / STOP
            fixture::emit(
                &mut rom,
                &[0x207c, 0, 0x120, 0x4e90, 0x4e90, 0x4e72, 0x2700],
            );
            rom.resize(0x120, 0);
            fixture::emit(&mut rom, &[0x4e75, 0x4e71, 0x4e71]);
        } else if request.path == std::path::Path::new("forms") {
            forms_code(&mut rom);
        } else if request.path == std::path::Path::new("gen") {
            gen_coverage(&mut rom);
        } else if request.path == std::path::Path::new("compressed") {
            compressed_dma(&mut rom);
        } else if request.path == std::path::Path::new("staged") {
            staged_dma(&mut rom);
        } else if matches!(request.path.to_str(), Some("dma" | "project")) {
            if request.path == std::path::Path::new("project") {
                rom.resize(0x200, 0);
                rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
                rom[0x100..0x104].copy_from_slice(b"SEGA");
                // BSR $204, BRA $206, RTS, then upload eight cartridge bytes.
                fixture::emit(&mut rom, &[0x6102, 0x6002, 0x4e75]);
            }
            for word in [
                0x8154, 0x8f02, 0x9304, 0x9400, 0x9500, 0x9602, 0x9700, 0x4100, 0x0080,
            ] {
                fixture::write(&mut rom, 0xc0_0004, word, true);
            }
            fixture::emit(&mut rom, &[0x60fe]);
            rom.resize(0x408, 0xaa);
        } else if request.path == std::path::Path::new("table") {
            table_code(&mut rom);
        } else {
            fixture::sound_boot(&mut rom, DRIVER);
            // Wait more than a field (MOVE.W #$5000,D0 / DBRA D0,*). Then take
            // the bus again, replace the loop with HALT and retain ownership.
            fixture::emit(&mut rom, &[0x303c, 0x5000, 0x51c8, 0xfffe]);
            fixture::write(&mut rom, 0xa1_1100, 0x100, true);
            fixture::emit(&mut rom, &[0x0839, 0, 0x00a1, 0x1100, 0x66f6]);
            fixture::write(&mut rom, 0xa0_0000, 0x76, false);
            fixture::emit(&mut rom, &[0x60fe]);
        }
        let mut session = if svp {
            svp_session(&rom, &request.path)
        } else {
            NativeSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1))
        };
        if request.path == std::path::Path::new("project") {
            session
                .symbols()
                .add_map("test", "m68k 204 Helper")
                .unwrap();
        }
        if matches!(request.path.to_str(), Some("integrity" | "svp-locked")) {
            session.set_integrity_mode(true)?;
            assert_eq!(session.md_sound_ram(), Err(DebugError::Refused));
        }
        Ok(Box::new(TestMachine {
            system: "Mega Drive",
            core: RefCell::new(session),
            audio: Vec::new(),
            cut_of: NativeSession::<Md>::cut,
            digests_of: NativeSession::<Md>::digests,
        }))
    }
}

fn open(path: &str) -> Server {
    let mut server = Server::new(Box::new(DriverOpener));
    call(&mut server, "session.load_rom", json!({"path": path})).unwrap();
    server
}

#[test]
fn cartridge_watch_logs_through_tap_and_run_without_stopping() {
    let mut server = open("table");
    call(
        &mut server,
        "watch.create",
        json!({"address":37434, "length":12, "access":"read"}),
    )
    .unwrap();
    let tap = call(
        &mut server,
        "input.tap",
        json!({"md_buttons":["a"], "hold_frames":1}),
    )
    .unwrap();
    assert_eq!(tap["frames"], 1);
    assert!(tap["breakpoint_hit"].is_null());
    let first = call(&mut server, "watch.list", json!({})).unwrap();
    assert_eq!(first["events"].as_array().unwrap().len(), 1);
    let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(run["frames"], 1);
    assert!(run["breakpoint_hit"].is_null());
    let log = call(&mut server, "watch.list", json!({})).unwrap();
    assert_eq!(log["events_lost"], 0);
    let events = log["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0], first["events"][0]);
    for (frame, (pc, address, value)) in [(0x100, 0x923a, 0x1234), (0x10e, 0x9245, 0x56)]
        .into_iter()
        .enumerate()
    {
        let event = &events[frame];
        assert_eq!(event["access"], "read");
        assert_eq!(event["frame"], frame);
        assert_eq!(event["pc"], pc);
        assert_eq!(event["address"], address);
        assert_eq!(event["value"], value);
    }
}

fn passive_dump(server: &mut Server, args: Value) -> Value {
    let machine = &mut server.session().unwrap().machine;
    let cut = machine.cut();
    let before = machine.save_state().unwrap();
    let result = call(server, TOOL, args).unwrap();
    let machine = &mut server.session().unwrap().machine;
    assert_eq!(machine.cut(), cut);
    assert_eq!(result["cut"], json!({"domain":"Md", "edge":cut.edge}));
    assert_state_unchanged(&before, &machine.save_state().unwrap());
    result
}

fn assert_state_unchanged(before: &[u8], after: &[u8]) {
    assert_eq!(after.len(), before.len());
    // Report the first changed offset without printing the state in CI.
    let changed = before.iter().zip(after).position(|(a, b)| a != b);
    assert_eq!(changed, None);
}

#[test]
fn sound_driver_tracks_main_upload_and_replacement_across_bus_grants() {
    let mut server = open("driver");
    // Still in reset. An entry at the last byte also exercises the full image.
    let reset = passive_dump(&mut server, json!({"entry_points":["$1fff"]}));
    assert_eq!(
        reset["valid_range"],
        json!({"start":0,"end_exclusive":8192})
    );
    assert_eq!(reset["gaps"][0]["length"], 8191);

    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let args = json!({"length":DRIVER.len()});
    let dump = passive_dump(&mut server, args.clone());
    assert_eq!(dump, passive_dump(&mut server, args.clone()));
    assert_eq!(dump["sha256"], format!("{:x}", Sha256::digest(DRIVER)));
    for address in [0, 0x2000] {
        let read = call(
            &mut server,
            "memory.read",
            json!({"cpu":"z80", "address":address, "length":DRIVER.len()}),
        )
        .unwrap();
        assert_eq!(read["bytes"], json!(DRIVER));
    }
    assert_eq!(dump["rows"].as_array().unwrap().len(), 3);
    assert_eq!(
        dump["rows"][1],
        json!({
            "pc":2, "hex":"ddfdfdcbfe46", "instruction":"BIT 0,(IY-2)"
        })
    );
    assert_eq!(dump["rows"][2]["instruction"], "LD (IX+5),$AB");
    assert_eq!(
        dump["gaps"],
        json!([
            {"offset":13, "length":3, "hex":"ddcb01", "reason":"truncated"}
        ])
    );

    call(&mut server, "run.step_frames", json!({"frames":3})).unwrap();
    let replaced = passive_dump(&mut server, args);
    assert_ne!(dump["sha256"], replaced["sha256"]);
    assert_eq!(replaced["rows"][0]["instruction"], "HALT");
}

#[test]
fn sound_driver_entry_boundaries_and_raw_export_are_physical() {
    let mut server = open("driver");
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let scratch = Scratch::new("md-sound-export");
    let path = scratch.0.join("driver.bin");
    let dump = passive_dump(
        &mut server,
        json!({"offset":1, "length":12, "entry_points":[8,"$2",4], "path":path}),
    );
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes, &DRIVER[1..13]);
    assert_eq!(dump["sha256"], format!("{:x}", Sha256::digest(&bytes)));
    assert_eq!(dump["entry_points"], json!([2, 4, 8]));
    assert_eq!(
        dump["gaps"],
        json!([
            {"offset":1, "length":1, "hex":"fe", "reason":"before_first_entry"},
            {"offset":2, "length":2, "hex":"ddfd", "reason":"truncated"}
        ])
    );
    assert_eq!(dump["rows"][0]["pc"], 4);
    assert_eq!(dump["rows"][1]["pc"], 8);
}

#[test]
fn sound_driver_rejects_bad_ranges_entries_and_integrity_before_export() {
    let mut server = open("driver");
    let scratch = Scratch::new("md-sound-refused");
    let path = scratch.0.join("sentinel.bin");
    fs::write(&path, b"unchanged").unwrap();
    let bad = json!({"entry_points":["bad"], "path":path});
    let error = call(&mut server, TOOL, bad).unwrap_err();
    assert!(error.contains("non-negative integer"), "{error}");
    for mut args in [
        json!({"offset":8192}),
        json!({"offset":8191,"length":2}),
        json!({"length":0}),
        json!({"offset":1,"length":u64::MAX}),
        json!({"entry_points":1}),
        json!({"entry_points":[]}),
        json!({"entry_points":[0,0]}),
        json!({"entry_points":[-1]}),
        json!({"offset":2,"entry_points":[1]}),
        json!({"length":2,"entry_points":[2]}),
    ] {
        args["path"] = json!(path);
        assert!(call(&mut server, TOOL, args).is_err());
    }
    let mut locked = open("integrity");
    assert!(call(&mut locked, TOOL, json!({"path":path})).is_err());
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes, b"unchanged");
}

fn observed_links(page: &Value) -> Vec<(u64, u64, String)> {
    let regions = page["regions"].as_array().unwrap();
    let endpoint = |reference: &Value| {
        let row = regions
            .iter()
            .find(|row| row["id"] == reference["region"])
            .unwrap();
        assert_eq!(row["evidence"], "observed");
        assert_eq!(row["location"]["generation"], reference["generation"]);
        row["location"]["start"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    page["xrefs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["evidence"] == "observed")
        .map(|x| {
            assert_eq!(x["hits"], "1");
            (
                endpoint(&x["from"]),
                endpoint(&x["to"]),
                x["kind"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn md_observed_edges_survive_stop_export_and_static_analysis() {
    let mut server = open("edges");
    call(&mut server, "disasm.start", json!({"edges":false})).unwrap();
    let plain = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
    assert!(observed_links(&plain).is_empty());
    assert!(call(&mut server, "disasm.start", json!({"edges":true})).is_err());
    call(
        &mut server,
        "disasm.start",
        json!({"edges":true,"clear":true}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let args = json!({"version":2,"filter":{"evidence":"observed"}});
    let live = call(&mut server, "disasm.export", args.clone()).unwrap();
    assert_eq!(live["analysis_revision"], "0");
    let links = observed_links(&live);
    assert_eq!(links.len(), 4);
    assert!(links.contains(&(0x106, 0x120, "call".to_owned())));
    assert!(links.contains(&(0x120, 0x10a, "return".to_owned())));
    call(&mut server, "disasm.stop", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(
        call(&mut server, "disasm.export", args.clone()).unwrap(),
        live
    );
    let status = call(
        &mut server,
        "disasm.analyze",
        json!({"version":2,"max_instructions":1}),
    )
    .unwrap();
    assert_eq!(status["stats"]["observed_xrefs"], 4);
    let analyzed = call(&mut server, "disasm.export", args).unwrap();
    assert_eq!(analyzed["analysis_revision"], "1");
    assert_eq!(analyzed["snapshot"], live["snapshot"]);
    assert_eq!(observed_links(&analyzed), links);
}

#[test]
fn compression_candidates_are_passive_and_join_the_sampled_writer() {
    let tool = "md.detect_compression";
    let mut server = open("compressed");
    assert!(call(&mut server, tool, json!({})).is_err());
    assert!(call(&mut open("integrity"), tool, json!({})).is_err());
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(
        &mut server,
        "provenance.control",
        json!({"action":"enable","capacity":16}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let report = call(&mut server, tool, json!({})).unwrap();
    assert_eq!(report, call(&mut server, tool, json!({})).unwrap());
    assert_eq!(report["schema"], "topemu.md.compression/1");
    for key in ["evicted", "lost", "unavailable"] {
        assert!(
            report["edges"][key]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .is_ok()
        );
    }
    assert_eq!(report["candidates"].as_array().unwrap().len(), 1);
    let row = &report["candidates"][0];
    assert_eq!(row["store"], 2);
    assert_eq!(row["family"], "kosinski");
    assert_eq!(row["output_pc"], 0x122);
    assert_eq!(row["output_target"], "work_ram");
    assert_eq!(row["staging"]["target"], "vram");
    let dma = call(&mut server, "md.dma_provenance", json!({})).unwrap();
    let byte = &dma["records"][0];
    assert_eq!(row["staging"]["writer_seq"], byte["staging"]["writer_seq"]);
    assert_eq!(row["staging"]["dma_seq"], byte["seq"]);
    assert_eq!(row["staging"]["work_ram_offset"], "32");
    assert_eq!(report["cut"], dma["cut"]);
    call(
        &mut server,
        "provenance.control",
        json!({"action":"disable"}),
    )
    .unwrap();
    let bare = call(&mut server, tool, json!({})).unwrap();
    assert_eq!(bare["dma_available"], false);
    assert_eq!(bare["candidates"][0]["signals"], row["signals"]);
    assert!(bare["candidates"][0]["staging"].is_null());
}

#[test]
fn dma_staging_alone_does_not_imply_compression() {
    let mut server = open("staged");
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(
        &mut server,
        "provenance.control",
        json!({"action":"enable","capacity":16}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let report = call(&mut server, "md.detect_compression", json!({})).unwrap();
    assert_eq!(report["dma_available"], true);
    assert_eq!(report["candidates"], json!([]));
}

#[test]
fn dma_pages_are_passive_filtered_and_join_the_shared_ring() {
    let mut server = open("dma");
    let tool = "md.dma_provenance";
    assert!(call(&mut server, tool, json!({})).is_err());
    let control = "provenance.control";
    call(
        &mut server,
        control,
        json!({"action":"enable","capacity":8}),
    )
    .unwrap();
    let empty = call(&mut server, tool, json!({})).unwrap();
    assert_eq!(empty["records"], json!([]));
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let args = json!({"target":"vram","start":256,"end":260,"limit":2});
    let first = call(&mut server, tool, args.clone()).unwrap();
    assert_eq!(first, call(&mut server, tool, args.clone()).unwrap());
    assert_eq!(first["page"]["returned"], 2);
    let row = &first["records"][0];
    assert_eq!(row["source"]["store"], 2);
    assert_eq!(row["source"]["start"], "1024");
    assert_eq!(row["destination"]["start"], "257");
    assert_eq!(row["context"]["pc"], "320");
    assert_eq!(row["dma"]["lane"], "high");
    assert_eq!(row["dma"]["length_beats"], 4);
    assert_eq!(row["asset"]["tile_candidate"], 8);
    assert_eq!(row["staging"], Value::Null);
    let mut next = args;
    next["cursor"] = first["page"]["next"].clone();
    assert!(next["cursor"].is_string());
    let second = call(&mut server, tool, next.clone()).unwrap();
    assert_eq!(second["page"]["returned"], 2);
    assert_eq!(second["records"][0]["seq"], "2");
    assert!(second["page"]["next"].is_null());
    let no_match = call(&mut server, tool, json!({"target":"cram"})).unwrap();
    assert_eq!(no_match["records"], json!([]));
    let shared = call(&mut server, "provenance.query", json!({})).unwrap();
    assert_eq!(shared["cut"], first["cut"]);
    assert_eq!(shared["records"][0]["seq"], row["seq"]);
    let chain = call(
        &mut server,
        "provenance.chain",
        json!({"store":5,"start":"257","end":"258"}),
    )
    .unwrap();
    assert_eq!(chain["hops"][0]["record"]["source"], row["source"]);
    for bad in [
        json!({"target":"rom"}),
        json!({"start":2}),
        json!({"end":2}),
        json!({"start":2,"end":2}),
        json!({"target":"vsram","start":0,"end":81}),
        json!({"limit":0}),
        json!({"limit":129}),
        json!({"cursor":"1:02"}),
        json!({"cursor":"bad"}),
    ] {
        assert!(call(&mut server, tool, bad).is_err());
    }
    call(&mut server, control, json!({"action":"clear"})).unwrap();
    assert!(call(&mut server, tool, next).is_err());
    assert_eq!(
        call(&mut server, tool, json!({})).unwrap()["records"],
        json!([])
    );
    call(&mut server, control, json!({"action":"disable"})).unwrap();
    assert!(call(&mut server, tool, json!({})).is_err());
    assert!(call(&mut open("integrity"), tool, json!({})).is_err());
}

#[test]
fn staged_dma_keeps_overlaps_and_writer_links_across_layout_changes() {
    let mut server = open("staged");
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(
        &mut server,
        "provenance.control",
        json!({"action":"enable","capacity":16}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let page = call(&mut server, "md.dma_provenance", json!({})).unwrap();
    assert_eq!(page["page"]["returned"], 4);
    let rows = page["records"].as_array().unwrap();
    assert_eq!(
        rows[0]["asset"],
        json!({
            "plane_a":0, "plane_b":0, "window":0, "sprite":0, "hscroll":0,
            "tile_candidate":0, "tile_bytes":32, "wide":false, "h40":false, "planes_known":true
        })
    );
    assert_eq!(
        rows[2]["asset"],
        json!({
            "plane_a":null, "plane_b":null, "window":null, "sprite":null, "hscroll":null,
            "tile_candidate":0, "tile_bytes":64, "wide":false, "h40":true, "planes_known":true
        })
    );
    for (row, seq) in rows.iter().zip(["0", "1", "0", "4"]) {
        assert_eq!(row["source"]["store"], 3);
        assert_eq!(row["staging"], json!({"kind":"work_ram", "writer_seq":seq}));
    }
    assert_eq!(rows[1]["context"]["source_before_seq"], "2");
    assert_eq!(rows[3]["context"]["source_before_seq"], "5");
    let chain = call(
        &mut server,
        "provenance.chain",
        json!({"store":5,"start":"0","end":"1"}),
    )
    .unwrap();
    let writer = &chain["hops"][1]["record"];
    assert_eq!(writer["seq"], rows[3]["staging"]["writer_seq"]);
    assert_eq!(writer["destination"]["start"], rows[3]["source"]["start"]);
    assert_eq!(writer["destination"]["logical"], "14680097");
    assert_eq!(writer["producer"], 1);
    assert_eq!(
        call(&mut server, "md.dma_provenance", json!({})).unwrap(),
        page
    );
}

#[test]
fn svp_reads_and_listing_preserve_the_cut_and_file_image() {
    let mut server = open("svp");
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let machine = &mut server.session().unwrap().machine;
    let cut = machine.cut();
    let before = machine.save_state().unwrap();
    let state = call(&mut server, "md.svp_state", json!({})).unwrap();
    assert_eq!(state["cut"], json!({"domain":"Md", "edge":cut.edge}));
    assert_eq!(state["x"], 0x4321);
    assert_eq!(state["reads"][4]["cursor"], 0xe8);
    assert_eq!(state["store_bytes"]["irom"], Value::Null);
    for (store, offset, expected) in [
        ("cart", 0x800, "08104321"),
        ("iram", 0x7f4, "0860fc04"),
        ("dram", 0x1fffc, "00000000"),
        ("data", 0x1fe, "00000000"),
    ] {
        let read = call(
            &mut server,
            "memory.svp_read",
            json!({"store":store,"offset":offset,"length":4}),
        )
        .unwrap();
        assert_eq!(read["hex"], expected);
        assert_eq!(read["cut"], state["cut"]);
    }
    let listing = call(
        &mut server,
        "disasm.ssp1601",
        json!({"address":"$0400", "count":3}),
    )
    .unwrap();
    assert_eq!(listing["cut"], state["cut"]);
    assert_eq!(listing["truncated"], true);
    assert_eq!(
        listing["rows"],
        json!([
            {"pc":1024,"hex":"08104321","instruction":"ldi x,#$4321","target":null,
             "words":[{"store":"cart","offset":2048},{"store":"cart","offset":2050}]},
            {"pc":1026,"hex":"4c000402","instruction":"bra $0402","target":1026,
             "words":[{"store":"cart","offset":2052},{"store":"cart","offset":2054}]},
        ])
    );
    assert_eq!(call(&mut server, "md.svp_state", json!({})).unwrap(), state);
    let machine = &mut server.session().unwrap().machine;
    assert_eq!(machine.cut(), cut);
    assert_state_unchanged(&before, &machine.save_state().unwrap());
}

#[test]
fn svp_reads_require_backing_and_valid_bounds() {
    let mut server = open("svp");
    for args in [
        json!({"store":"irom"}),
        json!({"store":"iram","offset":2047,"length":2}),
        json!({"store":"pm0"}),
        json!({"store":"cart","offset":u64::MAX}),
        json!({"store":"dram","length":65537}),
        json!({"store":"data","length":0}),
    ] {
        assert!(call(&mut server, "memory.svp_read", args).is_err());
    }
    for args in [
        json!({"address":0xfc00}),
        json!({"address":0x404}),
        json!({"address":65536}),
        json!({"count":4097}),
        json!({"count":0}),
    ] {
        assert!(call(&mut server, "disasm.ssp1601", args).is_err());
    }
    let mut server = open("svp-irom");
    let read = call(
        &mut server,
        "memory.svp_read",
        json!({"store":"irom","length":2}),
    )
    .unwrap();
    assert_eq!(read["hex"], "0065");
    let listing = call(
        &mut server,
        "disasm.ssp1601",
        json!({"address":0xfc00,"count":1}),
    )
    .unwrap();
    assert_eq!(listing["rows"][0]["instruction"], "ret");
    assert_eq!(listing["truncated"], false);
    let listing = call(&mut server, "disasm.ssp1601", json!({"count":1})).unwrap();
    assert_eq!(listing["rows"][0]["pc"], 0);
}

#[test]
fn svp_tools_refuse_plain_and_integrity_locked_boards() {
    for name in ["driver", "svp-locked"] {
        let mut server = open(name);
        for (tool, args) in [
            ("md.svp_state", json!({})),
            ("memory.svp_read", json!({"store":"iram"})),
            ("disasm.ssp1601", json!({})),
        ] {
            let error = call(&mut server, tool, args).unwrap_err();
            if name == "driver" {
                assert!(error.contains("does not support"), "{error}");
            }
        }
    }
}

#[test]
fn svp_word_breakpoint_resume_and_instruction_step() {
    let mut server = open("svp");
    let list = call(&mut server, "cpu.list", json!({})).unwrap();
    assert_eq!(list["cpus"][2]["id"], "ssp1601");
    let bp = call(
        &mut server,
        "breakpoint.create",
        json!({"cpu":"ssp1601", "address":"$0400"}),
    )
    .unwrap();
    let run = call(&mut server, "run.step_frames", json!({})).unwrap();
    let hit = &run["breakpoint_hit"];
    assert_eq!(hit["cpu"], "ssp1601");
    assert_eq!(hit["pc"], 0x400);
    assert_eq!(hit["masterClock"], 14);
    let state = call(&mut server, "md.svp_state", json!({})).unwrap();
    assert_eq!(state["x"], 0);
    let step = call(&mut server, "run.step", json!({"cpu":"ssp1601"})).unwrap();
    assert_eq!(step["steps"], 1);
    assert_eq!(step["pc"], 0x402);
    assert_eq!(step["instruction"], "bra $0402");
    let state = call(&mut server, "md.svp_state", json!({})).unwrap();
    assert_eq!(state["x"], 0x4321);
    call(
        &mut server,
        "breakpoint.delete",
        json!({"handle":bp["handle"]}),
    )
    .unwrap();
    let run = call(&mut server, "run.step_frames", json!({})).unwrap();
    let plain = call(&mut open("svp"), "run.step_frames", json!({})).unwrap();
    assert!(run["digests"].is_object());
    assert_eq!(run["digests"], plain["digests"]);
    for name in ["driver", "svp-locked"] {
        let mut server = open(name);
        assert!(call(&mut server, "run.step", json!({"cpu":"ssp1601"})).is_err());
        assert!(
            call(
                &mut server,
                "breakpoint.create",
                json!({"cpu":"ssp1601","address":0})
            )
            .is_err()
        );
    }
}

#[test]
fn svp_extension_alias_wraps_from_irom_into_iram() {
    let mut server = open("svp-wrap");
    call(&mut server, "cdl.start", json!({"cpu":"ssp1601"})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"ssp1601"})).unwrap();
    let graph = call(
        &mut server,
        "disasm.export",
        json!({"version":2,"cpu":"ssp1601"}),
    )
    .unwrap();
    let rows = graph["regions"].as_array().unwrap();
    let aliases: Vec<_> = rows
        .iter()
        .filter(|r| r["location"]["store"] == 20)
        .map(|r| &r["location"]["logical"]["index"])
        .collect();
    assert_eq!(aliases, ["0", "0"]);
}

#[test]
fn svp_trace_and_cdl_v2_freeze_the_same_executed_words() {
    let mut server = open("svp");
    for store in ["ram0", "ram1"] {
        let read = call(
            &mut server,
            "memory.svp_read",
            json!({"store":store,"offset":510,"length":2}),
        )
        .unwrap();
        assert_eq!(read["hex"], "0000");
    }
    call(&mut server, "trace.enable", json!({"cpu":"ssp1601"})).unwrap();
    call(&mut server, "cdl.start", json!({"cpu":"ssp1601"})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"ssp1601"})).unwrap();
    let trace = call(&mut server, "trace.get", json!({"cpu":"ssp1601"})).unwrap();
    assert_eq!(trace["returned"], 1);
    let entry = &trace["entries"][0];
    assert_eq!(entry["opcode"], "08104321");
    assert_eq!(entry["text"], "ldi x,#$4321");
    assert_eq!(entry["cycle"], 14);
    assert_eq!(entry["context"]["store"], 2);
    assert_eq!(entry["context"]["unit"], 2);
    let cdl = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    let dsp = &cdl["snapshot"]["producers"][2];
    assert_eq!(dsp["isa"], "ssp1601");
    assert_eq!(dsp["bytes_per_unit"], 2);
    let graph = call(
        &mut server,
        "disasm.export",
        json!({"version":2,"cpu":"ssp1601"}),
    )
    .unwrap();
    let rows = graph["regions"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["location"]["start"], "2048");
    assert_eq!(rows[2]["location"]["logical"]["index"], "1025");
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"ssp1601"})).unwrap();
    assert_eq!(
        cdl,
        call(&mut server, "cdl.export", json!({"version":2})).unwrap()
    );
}

#[test]
fn sega2asm_exports_the_stopped_cartridge_and_same_cut_dma() {
    let mut server = open("project");
    let tool = "disasm.export";
    let args = json!({"version":2, "format":"sega2asm"});
    assert!(call(&mut server, tool, args.clone()).is_err());
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(
        &mut server,
        "provenance.control",
        json!({"action":"enable"}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    call(&mut server, "disasm.stop", json!({})).unwrap();
    call(&mut server, "disasm.analyze", json!({"version":2})).unwrap();
    let first = call(&mut server, tool, args.clone()).unwrap();
    assert_eq!(first["schema"], "topemu.sega2asm/1");
    assert_eq!(first["analysis_revision"], "1");
    assert_eq!(first["dma_available"], true);
    let yaml = first["yaml"].as_str().unwrap();
    assert!(yaml.contains("reset_pc: 0x00000200"));
    assert!(yaml.contains("type: m68k"));
    assert!(yaml.contains("function candidate 0x000204"));
    assert!(yaml.contains("label: loc_000204_Helper"));
    assert!(yaml.contains("0x000400..0x000408"));
    assert!(yaml.contains("tile_candidate"));
    call(&mut server, "provenance.control", json!({"action":"clear"})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let cut = server.session().unwrap().machine.cut();
    assert_eq!(call(&mut server, tool, args.clone()).unwrap(), first);
    let scratch = Scratch::new("sega2asm");
    let path = scratch.0.join("project.yaml");
    let mut file = args.clone();
    file["path"] = json!(path);
    let report = call(&mut server, tool, file).unwrap();
    assert!(report.get("yaml").is_none());
    assert_eq!(report["bytes"], yaml.len().to_string());
    assert_eq!(fs::read(path).unwrap(), yaml.as_bytes());
    assert_eq!(server.session().unwrap().machine.cut(), cut);
    assert!(call(&mut server, "cdl.export", args.clone()).is_err());
    for (field, value) in [
        ("version", json!(1)),
        ("limit", json!(1)),
        ("cursor", json!({})),
        ("dialect", json!("vasmm68k_mot")),
        ("filter", json!({"store":3})),
        ("filter", json!({"producer":2})),
        ("filter", json!({"evidence":"observed"})),
    ] {
        let mut bad = args.clone();
        bad[field] = value;
        assert!(call(&mut server, tool, bad).is_err());
    }
}

#[test]
fn md_overlays_page_filter_and_freeze_reloaded_code() {
    let tool = "mcd.overlays";
    let mut server = open("overlays");
    assert!(call(&mut server, tool, json!({})).is_err());
    assert!(call(&mut open("integrity"), tool, json!({})).is_err());
    call(&mut server, "trace.enable", json!({})).unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let first = call(&mut server, tool, json!({"store":3,"limit":1})).unwrap();
    assert_eq!(first["next"], 1, "{first}");
    let old = &first["records"][0];
    assert_eq!(old["bytes"], "7001", "{first}");
    assert_eq!(old["status"], "superseded");
    assert_eq!(old["origin"]["clock_domain"], "Md");
    let next = call(&mut server, tool, json!({"store":3,"from":1})).unwrap();
    assert!(
        next["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["bytes"] == "7002" && r["generation"] != old["generation"])
    );
    let sound = call(&mut server, tool, json!({"store":4})).unwrap();
    let drivers: Vec<_> = sound["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["start"] == "0")
        .collect();
    assert_eq!(drivers.len(), 2, "{sound}");
    assert_eq!(drivers[0]["bytes"], "00");
    assert_eq!(drivers[1]["bytes"], "76");
    assert_ne!(drivers[0]["generation"], drivers[1]["generation"]);
    let mut select = json!({"segment":old["segment"],"generation":old["generation"]});
    assert_eq!(
        call(&mut server, tool, select.clone()).unwrap()["records"][0],
        *old
    );
    for bad in [
        json!({"store":9}),
        json!({"limit":65}),
        json!({"limit":0}),
        json!({"generation":"1"}),
        json!({"segment":"8","generation":old["generation"]}),
    ] {
        assert!(call(&mut server, tool, bad).is_err());
    }
    let trace = call(&mut server, "trace.get", select.clone()).unwrap();
    assert_eq!(trace["entries"][0]["opcode"], "7001", "{trace}");
    call(&mut server, "cdl.stop", json!({})).unwrap();
    assert_eq!(
        trace,
        call(&mut server, "trace.get", select.clone()).unwrap()
    );
    select["address"] = json!(0xff_0200);
    assert_eq!(
        call(&mut server, tool, json!({"store":3,"limit":1})).unwrap(),
        first
    );
    let lines = call(&mut server, "cpu.disassemble", select).unwrap();
    assert_eq!(lines["instructions"][0]["bytes"], "7001");
    let args = json!({"version":2,"filter":{"store":3,"generation":old["generation"]}});
    let cdl = call(&mut server, "cdl.get", args.clone()).unwrap();
    assert_eq!(call(&mut server, "cdl.export", args.clone()).unwrap(), cdl);
    assert!(
        cdl["ranges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "opcode" && r["location"]["start"] == "512")
    );
    let export = call(&mut server, "disasm.export", args.clone()).unwrap();
    assert!(
        export["regions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["text"] == "01"),
        "{export}"
    );
    let analysis = call(&mut server, "disasm.analyze", args.clone()).unwrap();
    assert_eq!(analysis["stats"]["instructions_decoded"], 1, "{analysis}");
    let export = call(&mut server, "disasm.export", args).unwrap();
    assert!(
        export["regions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["text"] == "MOVEQ #1,D0" && r["location"]["generation"] == old["generation"]),
        "{export}"
    );
}

#[test]
fn an_explicit_window_maps_one_retained_installation() {
    let mut server = open("overlays");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let first = call(&mut server, "mcd.overlays", json!({"store":3,"limit":1})).unwrap();
    let old = &first["records"][0];
    assert_eq!(old["status"], "superseded", "{first}");
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let args = json!({"version":2,"filter":{"store":3,"generation":old["generation"]}});
    let cdl = call(&mut server, "cdl.get", args).unwrap();
    let opcode = cdl["ranges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "opcode" && r["location"]["start"] == "512")
        .unwrap();
    // The observed revision keeps a second, inferred window from appearing.
    let revision = &opcode["location"]["logical"]["mapping_revision"];
    assert!(revision.is_string(), "{opcode}");
    let window = |start: u32| {
        json!({"version":2, "windows":[{
            "producer":1, "store":3, "generation":old["generation"],
            "mapping_revision":revision,
            "logical_start":0xff_0000 + start, "logical_end":0xff_0002 + start,
            "physical_start":start,
        }]})
    };
    call(&mut server, "disasm.analyze", window(0x200)).unwrap();
    for outside in [0x1fe, 0x202] {
        let refused = call(&mut server, "disasm.analyze", window(outside)).unwrap_err();
        assert!(refused.contains("image bounds"), "{refused}");
    }
    let entry = |offset: u32| {
        let mut args = window(0x200);
        args["entry_points"] = json!([{
            "producer":1, "store":3, "generation":old["generation"], "offset":offset,
        }]);
        args
    };
    let seeded = call(&mut server, "disasm.analyze", entry(0x200)).unwrap();
    assert_eq!(seeded["stats"]["seeds_accepted"], 1, "{seeded}");
    for outside in [0x1fe, 0x202] {
        let refused = call(&mut server, "disasm.analyze", entry(outside)).unwrap_err();
        assert!(refused.contains("image bounds"), "{refused}");
    }
}

#[test]
fn listing_and_trace_preserve_the_even_psg_word_address() {
    let mut server = open("psg");
    let list = json!({"cpu":"m68k","address":256,"count":2,"md_annotations":true});
    let listing = call(&mut server, "cpu.disassemble", list).unwrap();
    call(
        &mut server,
        "trace.enable",
        json!({"cpu":"m68k","length":1024}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let trace = call(
        &mut server,
        "trace.get",
        json!({"cpu":"m68k","md_annotations":true}),
    )
    .unwrap();
    for rows in [&listing["instructions"], &trace["entries"]] {
        let word = &rows[0]["annotations"][0];
        assert_eq!(word["name"], "PSG");
        assert_eq!(word["address"], 0xc0_0010);
        assert_eq!(rows[1]["annotations"], json!([]));
    }
}

#[test]
fn scoped_listing_names_override_ports_and_reject_wrong_windows() {
    let mut server = open("dma");
    let mut list = json!({"cpu":"m68k","address":256,"count":1});
    let raw = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    assert!(raw["instructions"][0].get("annotations").is_none());
    list["md_annotations"] = true.into();
    let named = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    assert_eq!(
        named["instructions"][0]["annotations"][0]["name"],
        "VDP_CONTROL_STATUS"
    );
    for (address, input) in [(0xc0_0004, "c00004 Control"), (0x100, "100 Entry")] {
        let args = json!({"cpu":"m68k","address":address});
        let found = call(&mut server, "symbols.scope", args).unwrap();
        let scope = &found["scope"];
        let load = json!({"cpu":"m68k","scope":scope,"format":"map","input":input});
        assert_eq!(
            call(&mut server, "symbols.load", load).unwrap()["loaded"],
            1
        );
        let export = json!({"cpu":"m68k","scope":scope});
        let doc = call(&mut server, "symbols.export", export).unwrap();
        assert!(
            doc["document"]
                .as_str()
                .unwrap()
                .contains(input.split_once(' ').unwrap().1)
        );
        list["scope"] = scope.clone();
    }
    list["address"] = "sym:Entry".into();
    let result = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    let first = &result["instructions"][0];
    assert_eq!(first["label"], "Entry");
    assert_eq!(first["annotations"][1]["name"], "Control");
    assert_eq!(first["annotations"][1]["origin"], "user");
    let mut asm = list.clone();
    asm["format"] = "asm".into();
    let result = call(&mut server, "disasm.export", asm).unwrap();
    let listing = result["listing"].as_str().unwrap();
    assert!(listing.contains("Entry") && listing.contains("Control"));
    assert!(!listing.contains("VDP_CONTROL_STATUS"));
    let mut forged = list.clone();
    forged["scope"]["physical_start"] = 1.into();
    assert!(call(&mut server, "cpu.disassemble", forged).is_err());
    list["cpu"] = "z80".into();
    assert!(call(&mut server, "cpu.disassemble", list).is_err());
}

#[test]
fn scoped_labels_follow_captured_opcodes_and_physical_exports() {
    let mut server = open("edges");
    let args = json!({"cpu":"m68k","address":0x120});
    let found = call(&mut server, "symbols.scope", args).unwrap();
    let scope = &found["scope"];
    let load = json!({"cpu":"m68k","scope":scope,"format":"map","input":"120 Routine"});
    call(&mut server, "symbols.load", load).unwrap();
    call(
        &mut server,
        "trace.enable",
        json!({"cpu":"m68k","length":1024}),
    )
    .unwrap();
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let args = json!({"cpu":"m68k","md_annotations":true});
    let trace = call(&mut server, "trace.get", args).unwrap();
    assert_eq!(trace["entries"], trace["lines"]);
    let calls = trace["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["pc"] == 0x120 && row["label"] == "Routine")
        .count();
    assert_eq!(calls, 2, "{trace}");
    call(&mut server, "disasm.stop", json!({})).unwrap();
    let mut args = json!({"cpu":"m68k","scope":scope,"version":2,"format":"layout"});
    let layout = call(&mut server, "disasm.export", args.clone()).unwrap();
    assert!(layout.to_string().contains("Routine"), "{layout}");
    args["format"] = "vasm".into();
    args["dialect"] = "vasmm68k_mot".into();
    let source = call(&mut server, "disasm.export", args).unwrap();
    assert!(source.to_string().contains("Routine"), "{source}");
}

#[test]
fn svp_symbols_use_program_words_and_require_backing() {
    let mut server = open("svp");
    let args = json!({"cpu":"ssp1601","address":0x400});
    let found = call(&mut server, "symbols.scope", args).unwrap();
    assert_eq!(found["unit"], 2);
    let load = json!({"cpu":"ssp1601","scope":found["scope"],"format":"map","input":"400 Start\n402 Loop"});
    call(&mut server, "symbols.load", load).unwrap();
    let list = json!({"cpu":"ssp1601","scope":found["scope"],"address":"sym:Start","count":1});
    let row = call(&mut server, "cpu.disassemble", list).unwrap();
    assert_eq!(row["instructions"][0]["label"], "Start");
    let cpu = json!({"cpu":"ssp1601"});
    call(&mut server, "trace.enable", cpu.clone()).unwrap();
    call(&mut server, "run.step", cpu.clone()).unwrap();
    call(&mut server, "run.step", cpu).unwrap();
    let args = json!({"cpu":"ssp1601","md_annotations":true});
    let trace = call(&mut server, "trace.get", args).unwrap();
    assert_eq!(trace["entries"][0]["label"], "Start");
    assert_eq!(trace["entries"][1]["label"], "Loop");
    let missing = json!({"cpu":"ssp1601","address":0xfc00});
    assert!(call(&mut server, "symbols.scope", missing).is_err());
}

#[test]
fn identical_ssf_opcodes_use_the_bank_at_fetch_even_after_remapping() {
    let mut server = open("banks");
    call(
        &mut server,
        "trace.enable",
        json!({"cpu":"m68k","length":1024}),
    )
    .unwrap();
    let mut first = None;
    for (stop, offset, name) in [(0x208, 0x10_0000, "First"), (0x216, 0x18_0000, "Second")] {
        let point = call(
            &mut server,
            "breakpoint.create",
            json!({"cpu":"m68k","address":stop}),
        )
        .unwrap();
        let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        assert_eq!(run["breakpoint_hit"]["pc"], stop);
        call(
            &mut server,
            "breakpoint.delete",
            json!({"handle":point["handle"]}),
        )
        .unwrap();
        let args = json!({"cpu":"m68k","address":0x8_0000});
        let found = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(found["scope"]["physical_start"], offset);
        let scope = &found["scope"];
        let load =
            json!({"cpu":"m68k","scope":scope,"format":"map","input":format!("80000 {name}")});
        if let Some(stale) = first.take() {
            assert!(call(&mut server, "symbols.load", stale).is_err());
        }
        call(&mut server, "symbols.load", load.clone()).unwrap();
        first = Some(load);
        let list = json!({"cpu":"m68k","address":0x8_0000,"count":1});
        let row = call(&mut server, "cpu.disassemble", list).unwrap();
        assert_eq!(row["instructions"][0]["label"], name);
    }
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let trace = call(&mut server, "trace.get", json!({"cpu":"m68k"})).unwrap();
    let names: Vec<_> = trace["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["pc"] == 0x8_0000)
        .map(|row| row["label"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["First", "Second"]);
}

#[test]
fn sound_ram_labels_do_not_replace_main_vectors() {
    let mut server = open("dma");
    let args = json!({"cpu":"z80","address":4});
    let sound = call(&mut server, "symbols.scope", args).unwrap();
    let load = json!({"cpu":"z80","scope":sound["scope"],"format":"map","input":"4 SoundEntry"});
    call(&mut server, "symbols.load", load).unwrap();
    for (cpu, expected) in [("z80", "SoundEntry"), ("m68k", "MAIN_VECTOR_RESET_PC")] {
        let args = json!({"cpu":cpu,"address":4,"md_annotations":true});
        let result = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(result["annotations"][0]["name"], expected);
    }
}

const AS_LISTING: &str = "      1/     100 : 33FC                    Entry: move.w #$8154,($C00004).l\n\
    \n  Symbol Table (* = unused):\n  --------------------------\n\n\
    *Buffer :        FFFFFFFFFFFF8000 C |  Entry :                       100 C |\n\
    \x20Loop[Init] :                 108 C |  VDP_CTRL :               0C00004 - |\n\n\
    \x20     4 symbols\n      1 unused symbol\n";

#[test]
fn as_listing_names_rom_and_work_ram_without_moving_the_cut() {
    let mut server = open("dma");
    let short = AS_LISTING.replace("4 symbols", "5 symbols");
    let short = short.as_str();
    let before = call(&mut server, "run.status", json!({})).unwrap();
    for (address, loaded, name) in [(0xff_8000, 1, "Buffer"), (0x100, 2, "Entry")] {
        let args = json!({"cpu":"m68k","address":address,"md_annotations":true});
        let scope = call(&mut server, "symbols.scope", args.clone()).unwrap()["scope"].clone();
        let load = json!({"cpu":"m68k","scope":scope,"format":"as_lst","origin":"demo.lst",
            "input":AS_LISTING});
        let result = call(&mut server, "symbols.load", load.clone()).unwrap();
        assert_eq!(
            result,
            json!({"cpu":"m68k","scope":scope,"loaded":loaded,"skipped":4 - loaded})
        );
        let found = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(found["annotations"][0]["name"], name);

        let export = json!({"cpu":"m68k","scope":scope});
        let document = call(&mut server, "symbols.export", export.clone()).unwrap();
        call(&mut server, "symbols.load", load.clone()).unwrap();
        for (format, input, message) in [
            ("as_lst", "100 Entry", "no AS symbol table"),
            ("as_lst", short, "demo.lst:9: symbol count"),
            ("convsym_log", "100: Entry\n102 Bad", "demo.lst:2"),
            ("convsym_log", "A00000: Far", "no symbols in this mapping"),
        ] {
            let mut bad = load.clone();
            bad["format"] = format.into();
            bad["input"] = input.into();
            let error = call(&mut server, "symbols.load", bad).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
        assert_eq!(
            call(&mut server, "symbols.export", export).unwrap(),
            document
        );
        if name == "Entry" {
            let list = json!({"cpu":"m68k","scope":scope,"address":"sym:Entry","count":2});
            let result = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
            assert_eq!(result["instructions"][0]["label"], "Entry");
            assert_eq!(result["instructions"][1]["label"], "Init.Loop");
            let mut asm = list;
            asm["format"] = "asm".into();
            let result = call(&mut server, "disasm.export", asm).unwrap();
            assert!(result["listing"].as_str().unwrap().contains("Init.Loop"));
            // Integrity mode withholds the whole debugger probe.
            let refused = call(&mut open("integrity"), "symbols.load", load).unwrap_err();
            assert!(refused.contains("No debugger probe"), "{refused}");
        }
    }
    let after = call(&mut server, "run.status", json!({})).unwrap();
    assert_eq!(after, before);
}

#[test]
fn convsym_log_keeps_sound_and_main_addresses_apart() {
    let mut server = open("dma");
    let log = "4: SoundEntry\r\n100:\tEntry\r\nFF8000: Buffer\r\n";
    for (cpu, address, loaded, name) in [
        ("z80", 4, 2, "SoundEntry"),
        ("m68k", 0xff_8000, 1, "Buffer"),
    ] {
        let args = json!({"cpu":cpu,"address":address,"md_annotations":true});
        let found = call(&mut server, "symbols.scope", args.clone()).unwrap();
        let load = json!({"cpu":cpu,"scope":found["scope"],"format":"convsym_log","input":log});
        let result = call(&mut server, "symbols.load", load).unwrap();
        assert_eq!(result["loaded"], loaded);
        assert_eq!(result["skipped"], 3 - loaded);
        let found = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(found["annotations"][0]["name"], name);
    }
    let args = json!({"cpu":"m68k","address":4,"md_annotations":true});
    let main = call(&mut server, "symbols.scope", args).unwrap();
    assert_eq!(main["annotations"][0]["name"], "MAIN_VECTOR_RESET_PC");
}

/// A `DEB2` table with one block per element. Each character is its own 7-bit
/// code.
fn deb2(blocks: &[(usize, &[(u16, &str)])]) -> Vec<u8> {
    let mut table = vec![0xde, 0xb2, 4, 2];
    table.resize(0x404, 0);
    for byte in 0..128 {
        table.extend([0, byte, 7, byte]);
    }
    table.extend([0xff, 0xff]);
    for (block, symbols) in blocks {
        let (mut entries, mut heap) = (Vec::new(), Vec::new());
        for (offset, name) in *symbols {
            entries.extend(offset.to_be_bytes());
            entries.extend(u16::try_from(heap.len()).unwrap().to_be_bytes());
            let mut stream = String::with_capacity(8 * (name.len() + 1));
            for byte in name.bytes().chain([0]) {
                write!(stream, "{byte:07b}").unwrap();
            }
            while stream.len() % 8 != 0 {
                stream.push('0');
            }
            heap.extend(
                (0..stream.len())
                    .step_by(8)
                    .map(|at| u8::from_str_radix(&stream[at..at + 8], 2).unwrap()),
            );
        }
        let start = u32::try_from(table.len() - 4).unwrap().to_be_bytes();
        table[4 + 4 * block..8 + 4 * block].copy_from_slice(&start);
        table.extend(u16::try_from(2 + entries.len()).unwrap().to_be_bytes());
        table.extend(entries);
        table.extend(heap);
    }
    table
}

#[test]
fn convsym_deb2_names_rom_and_work_ram_without_moving_the_cut() {
    let mut server = open("dma");
    let table = deb2(&[
        (0, &[(0x100, "Entry"), (0x108, "Entry.loop")]),
        (0xff, &[(0x8000, "Buffer")]),
    ]);
    let mut input = STANDARD.encode(&table);
    input.insert(76, '\n');
    let short = STANDARD.encode(&table[..table.len() - 1]);
    let before = call(&mut server, "run.status", json!({})).unwrap();
    for (address, loaded, name) in [(0xff_8000, 1, "Buffer"), (0x100, 2, "Entry")] {
        let args = json!({"cpu":"m68k","address":address,"md_annotations":true});
        let scope = call(&mut server, "symbols.scope", args.clone()).unwrap()["scope"].clone();
        let load = json!({"cpu":"m68k","scope":scope,"format":"convsym_deb2",
            "origin":"demo.deb2","input":input});
        let result = call(&mut server, "symbols.load", load.clone()).unwrap();
        assert_eq!(
            result,
            json!({"cpu":"m68k","scope":scope,"loaded":loaded,"skipped":3 - loaded})
        );
        let found = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(found["annotations"][0]["name"], name);

        let export = json!({"cpu":"m68k","scope":scope});
        let document = call(&mut server, "symbols.export", export.clone()).unwrap();
        for (input, message) in [
            ("100: Entry", "Expected base64 input"),
            ("3rM=", "demo.deb2: no DEB2 header"),
            (short.as_str(), "demo.deb2: unterminated name"),
        ] {
            let mut bad = load.clone();
            bad["input"] = input.into();
            let error = call(&mut server, "symbols.load", bad).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
        assert_eq!(
            call(&mut server, "symbols.export", export).unwrap(),
            document
        );
        // Integrity mode withholds the whole debugger probe.
        let refused = call(&mut open("integrity"), "symbols.load", load).unwrap_err();
        assert!(refused.contains("No debugger probe"), "{refused}");
    }
    // Too long for 64 MiB, so nothing looks at the digits.
    let args = json!({"cpu":"m68k","address":0x100});
    let scope = call(&mut server, "symbols.scope", args).unwrap()["scope"].clone();
    let load = json!({"cpu":"m68k","scope":scope,"format":"convsym_deb2",
        "origin":"demo.deb2","input":"!".repeat(89_478_489)});
    let error = call(&mut server, "symbols.load", load).unwrap_err();
    assert!(error.contains("exceeds 64 MiB"), "{error}");
    let after = call(&mut server, "run.status", json!({})).unwrap();
    assert_eq!(after, before);
}
