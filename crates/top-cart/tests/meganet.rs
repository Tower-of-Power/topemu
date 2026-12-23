// SPDX-License-Identifier: MPL-2.0
//! Mega Net UART register model (`crates/top-cart/src/meganet.rs`). The access
//! sequences are the cartridge's, as cited there; no ROM is used.
// Byte-wide test patterns and register values are truncated on purpose.
#![allow(clippy::cast_possible_truncation)]

use std::num::NonZeroU64;

use top_bus::{CycleKind, CycleReq, Size};
use top_cart::{Board, CartScalars, Cartridge, Format, Image, Mapper};
use top_state::{Form, MachineIdentity, Scratch, Synced, decode, encode, size_bound};
use top_time::Time;

const T: Time = Time::md(0);
const RBR: u32 = 0x20_0001;
const DLM: u32 = 0x20_0003;
const IIR: u32 = 0x20_0005;
const LCR: u32 = 0x20_0007;
const MCR: u32 = 0x20_0009;
const LSR: u32 = 0x20_000b;
const MSR: u32 = 0x20_000d;
const SCR: u32 = 0x20_000f;

fn meganet() -> Cartridge {
    // 256 KiB with a recognisable pattern, as on the real board.
    let rom: Vec<u8> = (0..0x4_0000u32).map(|i| (i >> 8) as u8 ^ i as u8).collect();
    let board = Board {
        mapper: Mapper::MegaNet,
        ..Board::linear(1000)
    };
    Cartridge::new(Image::load(&rom, Format::Raw).unwrap(), board, *b"mnet").unwrap()
}

fn req(addr: u32, size: Size, kind: CycleKind, data: u8) -> CycleReq {
    CycleReq {
        addr,
        size,
        kind,
        data: u32::from(data),
        ..CycleReq::default()
    }
}

fn poke(cart: &mut Cartridge, addr: u32, value: u8) {
    cart.apply(&req(addr, Size::Byte, CycleKind::Write, value), T);
}

/// A byte read with its bus effect, as `move.b $20000x,d0` performs it.
fn peek(cart: &mut Cartridge, addr: u32) -> Option<u8> {
    let req = req(addr, Size::Byte, CycleKind::Read, 0);
    let driven = cart.read_driven(&req, T);
    cart.apply(&req, T);
    (driven.mask == 0xff).then_some(driven.data as u8)
}

/// The cartridge's UART init: LCR=$83, DLL=$30, DLM=0, LCR=$03, IER=0,
/// MCR=0, 256 RBR reads, then LCR, LSR and MSR (protocol §1).
fn init(cart: &mut Cartridge) {
    poke(cart, LCR, 0x83);
    poke(cart, RBR, 0x30);
    poke(cart, DLM, 0);
    poke(cart, LCR, 0x03);
    poke(cart, DLM, 0);
    poke(cart, MCR, 0);
    for _ in 0..256 {
        peek(cart, RBR);
    }
    peek(cart, LCR);
    peek(cart, LSR);
    peek(cart, MSR);
}

fn tx(cart: &mut Cartridge) -> Vec<u8> {
    let mut out = Vec::new();
    cart.meganet_take_tx(&mut out);
    out
}

#[test]
fn rom_is_linear_below_the_uart_and_not_mirrored_above_it() {
    let mut cart = meganet();
    assert!(cart.has_meganet());
    assert_eq!(cart.device_window(), 0x20_0000..0x40_0000);
    assert!(cart.linear_rom(0x1_2345).is_some());
    assert!(cart.linear_rom(0x20_0001).is_none());
    assert_eq!(peek(&mut cart, 0x1_2345), Some(0x23 ^ 0x45));
    // Past the 256 KiB image the bus is open, as on a plain linear board.
    assert_eq!(peek(&mut cart, 0x4_0000), None);
    // Even lanes, and every address past the decoded registers, are open.
    for addr in [
        0x20_0000, 0x20_0002, 0x20_000e, 0x20_0010, 0x20_0011, 0x30_0001,
    ] {
        assert_eq!(peek(&mut cart, addr), None, "{addr:#x}");
    }
    assert!(cart.debug_port(0x20_0001));
    assert!(cart.debug_port(0x20_000a));
    assert!(!cart.debug_port(0x20_0010));
    assert!(!cart.debug_port(0x1_0000));
}

#[test]
fn plain_linear_boards_have_no_uart() {
    let board = Board::linear(1000);
    let mut cart =
        Cartridge::new(Image::from_raw(vec![0; 0x4_0000].into()), board, *b"lin ").unwrap();
    assert!(!cart.has_meganet());
    assert_eq!(cart.meganet_push_rx(b"x"), 0);
    assert_eq!(peek(&mut cart, LSR), None);
}

#[test]
fn divisor_latch_shadows_data_and_interrupt_enable() {
    let mut cart = meganet();
    init(&mut cart);
    assert!(tx(&mut cart).is_empty(), "DLL write must not transmit");
    poke(&mut cart, LCR, 0x83);
    assert_eq!(peek(&mut cart, RBR), Some(0x30));
    assert_eq!(peek(&mut cart, DLM), Some(0));
    assert_eq!(peek(&mut cart, LCR), Some(0x83));
    poke(&mut cart, LCR, 0x03);
    poke(&mut cart, DLM, 0xff);
    assert_eq!(peek(&mut cart, DLM), Some(0x0f), "IER keeps four bits");
    assert_eq!(peek(&mut cart, IIR), Some(0x01), "no interrupt pending");
    poke(&mut cart, MCR, 0xff);
    assert_eq!(peek(&mut cart, MCR), Some(0x1f));
    poke(&mut cart, SCR, 0x5a);
    assert_eq!(peek(&mut cart, SCR), Some(0x5a));
}

#[test]
fn line_status_tracks_both_queues() {
    let mut cart = meganet();
    init(&mut cart);
    assert_eq!(peek(&mut cart, LSR), Some(0x60), "idle: THRE and TEMT");
    assert_eq!(cart.meganet_push_rx(b"1\r"), 2);
    assert_eq!(peek(&mut cart, LSR), Some(0x61));
    // Sampling LSR does not consume.
    assert_eq!(peek(&mut cart, LSR), Some(0x61));
    assert_eq!(peek(&mut cart, RBR), Some(b'1'));
    assert_eq!(peek(&mut cart, LSR), Some(0x61));
    assert_eq!(peek(&mut cart, RBR), Some(b'\r'));
    assert_eq!(peek(&mut cart, LSR), Some(0x60));
    // An empty queue keeps returning the last byte read.
    assert_eq!(peek(&mut cart, RBR), Some(b'\r'));
    assert_eq!(peek(&mut cart, RBR), Some(b'\r'));
}

#[test]
fn transmit_queue_drains_in_order_and_applies_back_pressure() {
    let mut cart = meganet();
    init(&mut cart);
    for &byte in b"AT&F\r" {
        poke(&mut cart, RBR, byte);
    }
    assert_eq!(tx(&mut cart), b"AT&F\r");
    assert!(tx(&mut cart).is_empty());
    for i in 0..top_cart::MEGANET_QUEUE {
        poke(&mut cart, RBR, i as u8);
    }
    assert_eq!(
        peek(&mut cart, LSR),
        Some(0x00),
        "full: THRE and TEMT clear"
    );
    poke(&mut cart, RBR, 0xee);
    let sent = tx(&mut cart);
    assert_eq!(sent.len(), top_cart::MEGANET_QUEUE);
    assert!(sent.iter().enumerate().all(|(i, &b)| b == i as u8));
    assert_eq!(peek(&mut cart, LSR), Some(0x60));
}

#[test]
fn receive_queue_refuses_overflow_and_init_drains_it() {
    let mut cart = meganet();
    init(&mut cart);
    let burst = vec![0x55; top_cart::MEGANET_QUEUE + 10];
    assert_eq!(cart.meganet_push_rx(&burst), top_cart::MEGANET_QUEUE);
    assert_eq!(cart.meganet_rx_free(), 0);
    assert_eq!(cart.meganet_push_rx(b"x"), 0);
    // 256 dummy reads per init: four inits empty a full queue.
    for _ in 0..4 {
        init(&mut cart);
    }
    assert_eq!(cart.meganet_rx_free(), top_cart::MEGANET_QUEUE);
    assert_eq!(peek(&mut cart, LSR), Some(0x60));
    // Wrap-around keeps order.
    assert_eq!(cart.meganet_push_rx(b"login:"), 6);
    let read: Vec<u8> = (0..6).map(|_| peek(&mut cart, RBR).unwrap()).collect();
    assert_eq!(read, b"login:");
}

#[test]
fn carrier_detect_is_msr_bit_seven() {
    let mut cart = meganet();
    assert_eq!(peek(&mut cart, MSR), Some(0));
    cart.meganet_set_carrier(true);
    assert_eq!(peek(&mut cart, MSR), Some(0x80));
    cart.meganet_set_carrier(false);
    assert_eq!(peek(&mut cart, MSR), Some(0));
}

#[test]
fn word_access_drives_only_the_odd_lane() {
    let mut cart = meganet();
    cart.meganet_push_rx(b"Z");
    let read = req(RBR - 1, Size::Word, CycleKind::Read, 0);
    let driven = cart.read_driven(&read, T);
    assert_eq!((driven.data, driven.mask), (u16::from(b'Z'), 0x00ff));
    cart.apply(&read, T);
    assert_eq!(cart.meganet_rx_free(), top_cart::MEGANET_QUEUE);
    // A DMA-style sample without the effect does not consume.
    cart.meganet_push_rx(b"Y");
    let _ = cart.read_driven(&read, T);
    assert_eq!(cart.meganet_rx_free(), top_cart::MEGANET_QUEUE - 1);
}

#[test]
fn snapshot_restores_registers_and_queued_bytes() {
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let make = |id| Synced::new(meganet(), NonZeroU64::new(id).unwrap(), &identity).unwrap();
    let mut original = make(1);
    let mut restored = make(2);
    init(&mut original.sys);
    poke(&mut original.sys, SCR, 0x42);
    poke(&mut original.sys, RBR, b'A');
    original.sys.meganet_push_rx(b"ok");
    original.sys.meganet_set_carrier(true);
    let mut scratch = Scratch::new(CartScalars::power_on());
    let mut state = vec![0; size_bound(&original)];
    encode(&original, Form::Positional, &mut state, &mut scratch).unwrap();
    decode(&mut restored, Form::Positional, &state, &mut scratch).unwrap();
    let cart = &mut restored.sys;
    assert_eq!(peek(cart, SCR), Some(0x42));
    assert_eq!(peek(cart, MSR), Some(0x80));
    assert_eq!(peek(cart, LSR), Some(0x61));
    assert_eq!(peek(cart, RBR), Some(b'o'));
    assert_eq!(peek(cart, RBR), Some(b'k'));
    assert_eq!(tx(cart), b"A");
}

#[test]
fn board_identity_differs_from_plain_linear() {
    let linear = Board::linear(1000);
    let meganet = Board {
        mapper: Mapper::MegaNet,
        ..linear
    };
    assert_ne!(linear.fingerprint(0), meganet.fingerprint(0));
}

#[test]
fn rom_runs_leave_the_modem_board_to_the_general_path() {
    let mut cart = meganet();
    assert!(peek(&mut cart, 0x100).is_some());
    assert_eq!(cart.rom_run(0x100, 16), None);
}
