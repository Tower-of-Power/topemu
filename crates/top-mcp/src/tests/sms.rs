// SPDX-License-Identifier: MPL-2.0
//! `memory.list` and `memory.write` on real Master System and Game Gear
//! sessions with a synthetic cartridge.

use std::{cell::RefCell, num::NonZeroU64};

use serde_json::{Value, json};
use top_core::cartridge::sms::{Board, SegaWiring, SramSize};
use top_session::{SmsBoard, SmsSettings};

use super::{call, machine::TestMachine};
use crate::{LoadRequest, Machine, Opener, Result, Server};

const UNSUPPORTED: &str = "This system's debugger does not support that.";
const REFUSED: &str = "The session refused the operation.";

/// A halted program on a cartridge with 8 KiB of save RAM.
struct Cartridge;

impl Opener for Cartridge {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let (system, board) = if request.system.as_deref() == Some("gg") {
            ("Game Gear", SmsBoard::GameGear3155378Ntsc)
        } else {
            ("Master System", SmsBoard::Sms2ExportNtsc)
        };
        let session = SmsSettings::new(board)
            .load(
                [0x76].as_slice().into(),
                Some(Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8))),
                None,
                NonZeroU64::MIN,
            )
            .unwrap();
        Ok(Box::new(TestMachine {
            system,
            core: RefCell::new(session),
            audio: Vec::new(),
            cut_of: |session| session.cut(),
            digests_of: |session| session.digests(),
        }))
    }
}

fn open(system: &str) -> Server {
    let mut server = Server::new(Box::new(Cartridge));
    call(
        &mut server,
        "session.load_rom",
        json!({"path": "cart", "system": system}),
    )
    .unwrap();
    server
}

fn write(server: &mut Server, memory: &str, bytes: &Value) -> std::result::Result<Value, String> {
    call(
        server,
        "memory.write",
        json!({"memory": memory, "address": 4, "bytes": bytes}),
    )
}

#[test]
fn the_writable_flag_matches_what_a_write_does() {
    for system in ["sms", "gg"] {
        let mut server = open(system);
        let listed = call(&mut server, "memory.list", json!({})).unwrap();
        let mut writable = Vec::new();
        for memory in listed["memories"].as_array().unwrap() {
            let name = memory["name"].as_str().unwrap();
            let bytes = json!([0x15, 0x0a]);
            let result = write(&mut server, name, &bytes);
            if memory["writable"] == true {
                assert_eq!(result.unwrap()["verified"], true, "{system} {name}");
                let read = call(
                    &mut server,
                    "memory.read",
                    json!({"memory": name, "address": 4, "length": 2}),
                )
                .unwrap();
                assert_eq!(read["bytes"], bytes, "{system} {name}");
                writable.push(name);
            } else {
                let error = result.unwrap_err();
                let reasons = [UNSUPPORTED, REFUSED].map(|text| error.matches(text).count());
                assert_eq!(reasons.iter().sum::<usize>(), 1, "{system} {name}: {error}");
                assert!(error.contains("Writable memories: WRAM, VRAM, CRAM, SRAM."));
            }
        }
        assert_eq!(writable, ["WRAM", "VRAM", "CRAM", "SRAM"], "{system}");
    }
}

#[test]
fn a_refused_write_gives_its_reason_once() {
    let mut server = open("sms");
    let rom = write(&mut server, "Cartridge ROM banks", &json!([1])).unwrap_err();
    assert_eq!(rom.matches(REFUSED).count(), 1, "{rom}");
    assert!(!rom.contains(UNSUPPORTED), "{rom}");

    // The processor view has no storage of its own to edit.
    let bus = write(&mut server, "Z80 memory", &json!([1])).unwrap_err();
    assert_eq!(bus.matches(UNSUPPORTED).count(), 1, "{bus}");
}
