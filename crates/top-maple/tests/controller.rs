// SPDX-License-Identifier: MPL-2.0
//! The standard controller, from Sega's hardware specification of the
//! controller and the specification of the controller function.

use top_maple::controller::{Controller, DEFINITION};
use top_maple::device::{ControllerCondition, Device, Reply};
use top_maple::frame::{Command, MAX_PAYLOAD_WORDS};

const DEVICE_REQUEST: u8 = 1;
const ALL_STATUS: u8 = 2;
const RESET: u8 = 3;
const KILL: u8 = 4;
const GET_CONDITION: u8 = 9;

/// Sends a request and gives the reply with its payload bytes.
fn ask(pad: &mut Controller, command: u8, payload: &[u32]) -> (Command, Vec<u8>) {
    let mut out = [0; MAX_PAYLOAD_WORDS];
    let reply = pad.request(command, payload, &mut out);
    let words = &out[..usize::from(reply.words)];
    let bytes = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    (reply.command, bytes)
}

/// The word of the controller function: bytes 00 00 00 01.
fn function() -> u32 {
    u32::from_le_bytes([0, 0, 0, 1])
}

fn running() -> Controller {
    let mut pad = Controller::default();
    ask(&mut pad, DEVICE_REQUEST, &[]);
    pad
}

#[test]
fn device_status() {
    let (command, bytes) = ask(&mut Controller::default(), DEVICE_REQUEST, &[]);
    assert_eq!(command, Command::DeviceStatus);
    assert_eq!(bytes.len(), 112);
    assert_eq!(bytes[..8], [0, 0, 0, 1, 0, 0x0F, 0x06, 0xFE]);
    assert!(bytes[8..16].iter().all(|&byte| byte == 0));
    // Every region, connector direction 0.
    assert_eq!(bytes[16..18], [0xFF, 0]);
    assert_eq!(&bytes[18..48], b"Dreamcast Controller          ");
    assert!(bytes[48..].starts_with(b"Produced By or Under License From SEGA ENTERPRISES,LTD. "));
    // 43.0 mA and 50.0 mA: 01AE and 01F4.
    assert_eq!(bytes[108..], [0xAE, 0x01, 0xF4, 0x01]);
}

#[test]
fn all_status_adds_the_free_status() {
    let mut pad = running();
    let (_, fixed) = ask(&mut pad, DEVICE_REQUEST, &[]);
    let (command, bytes) = ask(&mut pad, ALL_STATUS, &[]);
    assert_eq!(command, Command::DeviceAllStatus);
    assert_eq!(bytes[..112], fixed[..]);
    assert_eq!(bytes.len(), 112 + 80);
    assert!(bytes[112..].starts_with(b"Version 1.000,1998/05/11,315-6125-AB "));
    assert!(bytes[152..].starts_with(b"Analog Module: The 4th Edition. 05/08 "));
}

#[test]
fn condition_at_rest() {
    // The memory image of the specification's example.
    let (command, bytes) = ask(&mut running(), GET_CONDITION, &[function()]);
    assert_eq!(command, Command::DataTransfer);
    assert_eq!(
        bytes,
        [0, 0, 0, 1, 0xFF, 0xFF, 0, 0, 0x80, 0x80, 0x80, 0x80]
    );
}

#[test]
fn missing_elements_stay_at_rest() {
    let mut pad = running();
    pad.set_input(ControllerCondition {
        buttons: 0,
        triggers: [1, 2],
        axes: [3, 4, 5, 6],
    });
    let (_, bytes) = ask(&mut pad, GET_CONDITION, &[function()]);
    // Set in the read format: bit 0, bit 8 and bits 15 to 11.
    assert_eq!(bytes[4..], [0x01, 0xF9, 1, 2, 3, 4, 0x80, 0x80]);
    let present = u16::from_le_bytes([bytes[4], bytes[5]]);
    assert_eq!(u32::from(!present), DEFINITION & 0xFFFF);
}

#[test]
fn silent_until_a_device_request() {
    let mut pad = Controller::default();
    let none = (Command::NoResponse, Vec::new());
    for command in [ALL_STATUS, RESET, KILL, GET_CONDITION, 0x55] {
        assert_eq!(ask(&mut pad, command, &[function()]), none);
    }
    ask(&mut pad, DEVICE_REQUEST, &[]);
    assert_ne!(ask(&mut pad, GET_CONDITION, &[function()]), none);
    // A device reset is acknowledged, then the controller waits again.
    assert_eq!(ask(&mut pad, RESET, &[]).0, Command::DeviceReply);
    assert_eq!(ask(&mut pad, GET_CONDITION, &[function()]), none);
    assert_eq!(ask(&mut pad, DEVICE_REQUEST, &[]).0, Command::DeviceStatus);
}

#[test]
fn kill_lasts_until_a_port_reset() {
    let mut pad = running();
    assert_eq!(ask(&mut pad, KILL, &[]).0, Command::DeviceReply);
    for command in [DEVICE_REQUEST, RESET, GET_CONDITION] {
        let (reply, _) = ask(&mut pad, command, &[function()]);
        assert_eq!(reply, Command::NoResponse);
    }
    pad.port_reset();
    assert_eq!(ask(&mut pad, DEVICE_REQUEST, &[]).0, Command::DeviceStatus);
}

#[test]
fn errors() {
    let mut pad = running();
    let mut out = [0; MAX_PAYLOAD_WORDS];
    // Another function: FE. An unsupported command: FD.
    let storage = u32::from_le_bytes([0, 0, 0, 2]);
    let reply = pad.request(GET_CONDITION, &[storage], &mut out);
    assert_eq!(reply, Reply::UNSUPPORTED);
    assert_eq!(reply.command.to_byte(), 0xFE);
    for command in [0, 10, 11, 12, 13, 14, 0x55] {
        let reply = pad.request(command, &[function()], &mut out);
        assert_eq!(reply, Reply::UNKNOWN);
        assert_eq!(reply.command.to_byte(), 0xFD);
    }
}
