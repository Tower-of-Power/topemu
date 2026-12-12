// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics on the live 32X adapter (`top_bus::guest`). Each
//! detector has a cartridge that breaks its rule, a variant that follows
//! it, and a check that our own decode enforces the rule.
use alloc::vec::Vec;

use top_bus::guest::{GuestAccess, GuestCause, GuestCpu, GuestDiagnostic, GuestDiagnosticKind};

use super::{hash, live_cart_image, run};
use crate::{Inspect, Play, S32x, Silent, System, TableKind};

type Kind = GuestDiagnosticKind;

/// The slave loops inside its boot ROM.
const SLAVE: [u8; 12] = [0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09];
const RV_ON: [u16; 4] = [0x13fc, 1, 0x00a1, 0x5107]; // MOVE.B #1,$A15107
const RV_OFF: [u16; 4] = [0x13fc, 0, 0x00a1, 0x5107]; // MOVE.B #0,$A15107
const JMP_880200: [u16; 3] = [0x4ef9, 0x0088, 0x0200];
const READ_200: [u16; 3] = [0x3039, 0, 0x0200]; // MOVE.W $000200,D0
const MAPPER: [u16; 4] = [0x13fc, 1, 0x00a1, 0x30f1]; // MOVE.B #1,$A130F1
const BRA_SELF: u16 = 0x60fe;
const CUTS: [u64; 7] = [131, 391, 761, 1241, 2000, 4000, 9000];
/// The writer runs from work RAM at $FF1000 (the fixture's overlay PC).
const WRITER: u32 = 0xff_1000;
/// The cartridge word at $200.
const SENTINEL: u16 = 0x1234;

fn words(rom: &mut [u8], at: usize, code: &[u16]) {
    for (i, word) in code.iter().enumerate() {
        rom[at + 2 * i..at + 2 * i + 2].copy_from_slice(&word.to_be_bytes());
    }
}

fn cart(id: u64, writer: &[u16], at_200: &[u16]) -> System<S32x> {
    let mut writer = writer.to_vec();
    writer.push(BRA_SELF);
    live_cart_image(id, &writer, &SLAVE, |rom| words(rom, 0x200, at_200))
}

/// The work-RAM writer jumps into the $88 window, which toggles RV there.
fn toggles_in_window(id: u64) -> System<S32x> {
    let mut code = RV_ON.to_vec();
    code.extend(RV_OFF);
    code.push(BRA_SELF);
    cart(id, &JMP_880200, &code)
}

/// The documented pattern: RV set, native read and RV clear run from work
/// RAM, then execution continues in the $88 window.
fn toggles_in_work_ram(id: u64) -> System<S32x> {
    let mut writer = RV_ON.to_vec();
    writer.extend(READ_200);
    writer.extend(MAPPER);
    writer.extend(RV_OFF);
    writer.extend(JMP_880200);
    cart(id, &writer, &[BRA_SELF])
}

/// VDP DMA of two words from `source` to VRAM 0, as `rv_hole_writer`.
fn dma_from(source: u32) -> Vec<u16> {
    let mut writer = Vec::new();
    for value in [
        0x8114,
        0x8f02,
        0x9302,
        0x9400,
        0x9500 | (source >> 1 & 0xff) as u16,
        0x9600 | (source >> 9 & 0xff) as u16,
        0x9700 | (source >> 17 & 0x7f) as u16,
        0x4000,
        0x0080,
    ] {
        writer.extend([0x33fc, value, 0x00c0, 4]);
    }
    writer
}

fn collect(machine: &mut System<S32x>) -> Vec<GuestDiagnostic> {
    let mut found = Vec::new();
    for cut in CUTS {
        run(machine, &mut Play, cut);
        found.extend(machine.take_guest_diagnostics());
    }
    let mut kinds: Vec<_> = found.iter().map(|d| d.kind).collect();
    kinds.dedup();
    assert_eq!(kinds.len(), found.len(), "each kind once: {found:?}");
    found
}

fn one(found: &[GuestDiagnostic], kind: Kind) -> GuestDiagnostic {
    *found
        .iter()
        .find(|d| d.kind == kind)
        .unwrap_or_else(|| panic!("no {kind:?} in {found:?}"))
}

fn d0(machine: &System<S32x>) -> u16 {
    u16::try_from(machine.machine.sys.m.board.main_registers().d[0] & 0xffff).unwrap()
}

#[test]
fn rv_set_inside_the_high_window_reports_the_next_fetch_once() {
    let found = collect(&mut toggles_in_window(1));
    let diagnostic = one(&found, Kind::X32RvWindowFetch);
    assert_eq!(diagnostic.cpu, GuestCpu::M68000);
    assert_eq!(diagnostic.access, GuestAccess::Fetch);
    // The prefetch after the 8-byte MOVE at $880200 is the first fetch
    // that the unmapped window answers with open bus.
    assert_eq!(diagnostic.address, 0x88_020a);
    let cause = diagnostic.cause.expect("the RV write is attributed");
    assert_eq!(
        GuestCause { at: 0, ..cause },
        GuestCause {
            pc: Some(0x88_0200),
            address: 0xa1_5107,
            value: 1,
            at: 0,
        }
    );
    assert!(cause.at <= diagnostic.at);
}

#[test]
fn the_documented_work_ram_pattern_reports_nothing() {
    let mut machine = toggles_in_work_ram(1);
    assert_eq!(collect(&mut machine), []);
    // RV=1 made the native ROM word (the BRA at $200) visible to the read.
    assert_eq!(d0(&machine), BRA_SELF);
}

#[test]
fn low_rom_with_rv_clear_is_open_bus_and_only_a_fetch_is_reported() {
    // A data read there is enforced (open bus) but may be a deliberate probe.
    let mut machine = cart(1, &READ_200, &[SENTINEL]);
    assert_eq!(collect(&mut machine), []);
    assert_ne!(d0(&machine), SENTINEL);

    // A program linked low fetches there.
    let found = collect(&mut cart(2, &[0x4ef9, 0, 0x0200], &[BRA_SELF]));
    let fetch = one(&found, Kind::X32LowRomWithoutRv);
    assert_eq!(
        (fetch.cpu, fetch.access, fetch.address, fetch.cause),
        (GuestCpu::M68000, GuestAccess::Fetch, 0x200, None)
    );
}

#[test]
fn vdp_dma_from_unmapped_cartridge_space_is_reported() {
    for (id, rv, source) in [(1, false, 0x400), (2, true, 0x88_0400)] {
        let mut writer = if rv { RV_ON.to_vec() } else { Vec::new() };
        writer.extend(dma_from(source));
        let found = collect(&mut cart(id, &writer, &[]));
        let diagnostic = one(&found, Kind::X32DmaSourceUnmapped);
        assert_eq!(
            (diagnostic.cpu, diagnostic.access, diagnostic.address),
            (GuestCpu::VdpDma, GuestAccess::Read, source),
            "RV={rv}"
        );
    }
    // RV=1 with a plain-map source is the documented pattern, and the
    // TB #12 holes are CPU-only.
    let mut writer = RV_ON.to_vec();
    writer.extend(dma_from(0x400));
    assert_eq!(collect(&mut cart(3, &writer, &[])), []);
    let holes: Vec<_> = super::rv_hole_writer();
    let found = collect(&mut super::live_cart_machine(4, &holes));
    assert!(found.iter().all(|d| d.kind != Kind::X32DmaSourceUnmapped));
}

/// Every-line HINT enabled, then RV=1, then the interrupt mask lowered.
fn hint_under_rv(id: u64, unmask: bool) -> System<S32x> {
    let mut writer = Vec::new();
    for value in [0x8014, 0x8a00, 0x8154] {
        writer.extend([0x33fc, value, 0x00c0, 4]);
    }
    writer.extend(RV_ON);
    if unmask {
        writer.extend([0x46fc, 0x2000]); // MOVE #$2000,SR
    }
    cart(id, &writer, &[])
}

fn collect_long(machine: &mut System<S32x>) -> Vec<GuestDiagnostic> {
    let mut found = collect(machine);
    run(machine, &mut Play, 40_000);
    found.extend(machine.take_guest_diagnostics());
    found
}

#[test]
fn an_interrupt_while_rv_is_set_names_the_rv_write() {
    let found = collect_long(&mut hint_under_rv(1, true));
    let diagnostic = one(&found, Kind::X32InterruptWhileRv);
    assert_eq!(diagnostic.cpu, GuestCpu::M68000);
    // The RV write is the fourth MOVE of the work-RAM writer.
    assert_eq!(diagnostic.cause.and_then(|c| c.pc), Some(WRITER + 24));
    // Masked, the same program takes no interrupt.
    let found = collect_long(&mut hint_under_rv(2, false));
    assert!(found.iter().all(|d| d.kind != Kind::X32InterruptWhileRv));
    // A program that only reads the vector page is not an interrupt.
    let mut writer = RV_ON.to_vec();
    writer.extend([0x3039, 0, 0x0070]); // MOVE.W $000070,D0
    assert_eq!(collect(&mut cart(3, &writer, &[])), []);
}

#[test]
fn a_restore_discards_later_observations_and_keeps_earlier_ones() {
    let mut machine = toggles_in_window(1);
    let mut early = machine.slot();
    run(&mut machine, &mut Play, 131);
    machine.save(&mut early).unwrap();
    run(&mut machine, &mut Play, 9000);
    // Discarded execution: nothing is reported and the kind is free again.
    machine.load(&mut early).unwrap();
    assert_eq!(machine.take_guest_diagnostics(), []);
    run(&mut machine, &mut Play, 9000);
    let mut late = machine.slot();
    machine.save(&mut late).unwrap();
    run(&mut machine, &mut Play, 12_000);
    // A restore to a later cut keeps what happened before it.
    machine.load(&mut late).unwrap();
    let found = machine.take_guest_diagnostics();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, Kind::X32RvWindowFetch);
    run(&mut machine, &mut Play, 12_000);
    assert_eq!(machine.take_guest_diagnostics(), []);
}

#[test]
fn collection_never_changes_the_machine() {
    let mut observed = toggles_in_window(1);
    let mut quiet = toggles_in_window(1);
    quiet.set_guest_diagnostics(false);
    let mut exact = toggles_in_window(1);
    let mut trace = Inspect::trace(Silent, TableKind::Exact);
    let mut slot = observed.slot();
    for cut in CUTS {
        run(&mut observed, &mut Play, cut);
        run(&mut quiet, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        let expected = hash(&mut quiet);
        assert_eq!(hash(&mut observed), expected, "cut {cut}");
        assert_eq!(hash(&mut exact), expected, "cut {cut}");
        // Not saved: a round trip leaves the image identical.
        observed.save(&mut slot).unwrap();
        observed.load(&mut slot).unwrap();
        assert_eq!(hash(&mut observed), expected, "reload at {cut}");
    }
    assert_eq!(quiet.take_guest_diagnostics(), []);
    // The exact run saw the same failure as the Play run.
    assert!(
        exact
            .take_guest_diagnostics()
            .iter()
            .any(|d| d.kind == Kind::X32RvWindowFetch)
    );
}
