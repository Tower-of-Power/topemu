// SPDX-License-Identifier: MPL-2.0

extern crate std;

use crate::snes::WithMachine;
use alloc::{vec, vec::Vec};

use sha2::{Digest, Sha256};
use top_spc700::{Cycle, Registers};
use top_time::Time;

use super::{
    Board, BootError, BootMode, BusBeat, DebugObserver, DebugRequest, IplError, IplRequest, Memory,
    Snes, SnesDebugExt, SnesExt, SnesRunExt, SnesSample, SnesStateExt, StopOutcome,
    board::PowerOnPolicy,
    ipl::OPEN_IPL,
    tests::{INSTANCE, LOROM, fixture},
};
use crate::System;

const END: Time = Time::snes_master(240_000);
const DEFAULT: DebugRequest<'static> = DebugRequest {
    edges: &[],
    pcs: &[],
    step: false,
    apu_pcs: &[],
    apu_step: false,
    nec_pcs: &[],
    nec_step: false,
    cx4_pcs: &[],
    cx4_step: false,
    st018_pcs: &[],
    st018_step: false,
    resume: None,
};

fn boot(board: Board, program: &[u8]) -> System<Snes> {
    let mut rom = vec![0; 0x8000];
    rom[..program.len()].copy_from_slice(program);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    System::snes_boot(
        board,
        LOROM,
        rom.into_boxed_slice(),
        0,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap()
}

fn store(program: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    program.extend([0xa9, value, 0x8d, lo, hi]); // LDA #value / STA address
}

fn wait_port(program: &mut Vec<u8>, port: u8, value: u8) {
    // LDA #value / CMP $21xx / BNE back to CMP
    program.extend([0xa9, value, 0xcd, port, 0x21, 0xd0, 0xfb]);
}

fn header(program: &mut Vec<u8>, address: u16, mode: u8, command: u8) {
    let [lo, hi] = address.to_le_bytes();
    for (reg, byte) in [
        (0x2142, lo),
        (0x2143, hi),
        (0x2141, mode),
        (0x2140, command),
    ] {
        store(program, reg, byte);
    }
    wait_port(program, 0x40, command);
}

fn upload(program: &mut Vec<u8>, block: &[u8]) -> u8 {
    for (index, &byte) in (0u8..=255).cycle().zip(block) {
        store(program, 0x2141, byte);
        store(program, 0x2140, index);
        wait_port(program, 0x40, index);
    }
    u8::try_from(block.len() % 256)
        .unwrap()
        .wrapping_add(1)
        .max(1)
}

fn audio_fixture(board: Board) -> System<Snes> {
    let mut driver = Vec::new();
    // Fixed echo RAM, latest-sample FIR tap, half volume, and writeback off.
    for (register, value) in [(0x6d, 3), (0x7f, 64), (0x2c, 64), (0x3c, 64), (0x6c, 0x20)] {
        driver.extend([0x8f, register, 0xf2, 0x8f, value, 0xf3]);
    }
    driver.extend([0x8f, 0x5a, 0xf5, 0x8f, 0xa5, 0xf4, 0xff]);
    let mut program = Vec::new();
    wait_port(&mut program, 0x40, 0xaa);
    wait_port(&mut program, 0x41, 0xbb);
    header(&mut program, 0x0300, 7, 0xcc);
    let next = upload(&mut program, &[0x00, 0x20, 0x00, 0xe0]);
    header(&mut program, 0x0200, 1, next);
    let next = upload(&mut program, &driver);
    header(&mut program, 0x0200, 0, next);
    wait_port(&mut program, 0x40, 0xa5);
    wait_port(&mut program, 0x41, 0x5a);
    // P0-TOOLS WRAM mailbox including the uploaded driver length and address.
    for (offset, value) in [
        (1, b'O'),
        (2, b'P'),
        (3, b'S'),
        (4, 1),
        (5, 0x20),
        (8, 0x42),
        (9, 0xa5),
        (10, 0x5a),
        (12, u8::try_from(driver.len()).unwrap()),
        (15, 2),
        (0, b'T'),
    ] {
        store(&mut program, 0x0100 + offset, value);
    }
    program.push(0xdb);
    boot(board, &program)
}

#[derive(Debug, Eq, PartialEq)]
enum Effect {
    Main(BusBeat),
    Spc(Time, Cycle),
    Pcm(SnesSample),
}

#[derive(Default)]
struct Trace(Vec<Effect>);

impl DebugObserver for Trace {
    fn bus(&mut self, beat: BusBeat) {
        self.0.push(Effect::Main(beat));
    }

    fn apu_cycle(&mut self, at: Time, cycle: Cycle) {
        self.0.push(Effect::Spc(at, cycle));
    }

    fn pcm(&mut self, sample: SnesSample) {
        self.0.push(Effect::Pcm(sample));
    }
}

fn run(sys: &mut System<Snes>, target: Time, trace: &mut impl DebugObserver) {
    let target = sys.machine().board.clocks().normalize(target).unwrap();
    assert_eq!(
        sys.run_snes(target, DEFAULT, trace),
        StopOutcome::Reached(target)
    );
}

#[test]
fn mailbox_upload_plays_known_pcm_at_both_native_rates() {
    for board in [Board::Ntsc3Chip213, Board::Ntsc3Chip21332040] {
        let mut sys = audio_fixture(board);
        let mut trace = Trace::default();
        run(&mut sys, END, &mut trace);
        let ram = sys.snes_memory(Memory::Wram);
        assert_eq!(&ram[0x100..0x106], b"TOPS\x01\x20");
        assert_eq!(&ram[0x109..0x10b], &[0xa5, 0x5a]);
        assert_eq!(&ram[0x10c..0x110], &[37, 0, 0, 2]);
        let mut digest = Sha256::new();
        let samples: Vec<_> = trace
            .0
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Pcm(sample) => Some(sample),
                _ => None,
            })
            .collect();
        assert_eq!(samples[0].index, 0);
        assert_eq!(samples[0].stereo, [0; 2]);
        assert_eq!(
            samples.last().unwrap().index,
            u64::try_from(samples.len() - 1).unwrap()
        );
        for sample in &samples[samples.len() - 256..] {
            for side in sample.stereo {
                digest.update(side.to_le_bytes());
            }
        }
        assert_eq!(
            alloc::format!("{:x}", digest.finalize()),
            "929fb7cfe1ba3d25918b6ca176b7352cb672fd18bd818d1e29f1705e2952833a"
        );
    }
}

#[test]
fn irregular_cuts_and_mid_slot_restore_keep_order_and_state() {
    for board in [Board::Ntsc3Chip213, Board::Ntsc3Chip21332040] {
        let mut direct = audio_fixture(board);
        let mut split = audio_fixture(board);
        let mut expected = Trace::default();
        let mut actual = Trace::default();
        let reset = Time::snes_master(120_001);
        assert!(direct.snes_reset_at(reset));
        assert!(split.snes_reset_at(reset));
        run(&mut direct, END, &mut expected);
        for cut in [
            Time::snes_apu(13),
            Time::snes_master(449),
            Time::snes_apu(673),
            Time::snes_apu(40_333),
            Time::snes_apu(45_056),
            Time::snes_master(90_009),
            Time::snes_master(120_001),
            Time::snes_master(120_002),
            Time::snes_apu(190_321),
            END,
        ] {
            run(&mut split, cut, &mut actual);
            let mut slot = split.slot();
            split.save(&mut slot).unwrap();
            split.load(&mut slot).unwrap();
        }
        assert_eq!(actual.0, expected.0);
        let positional = |sys: &System<Snes>| {
            let mut bytes = vec![0; sys.snes_positional_len()];
            sys.save_snes_positional(&mut bytes, &mut sys.state_scratch())
                .unwrap();
            bytes
        };
        assert_eq!(positional(&split), positional(&direct));
    }
}

fn port(sys: &mut System<Snes>, address: u32, byte: u8) {
    let now = sys.machine().state.master;
    run(sys, Time::snes_master(now), &mut ());
    sys.with_machine(|m| m.write(address, byte, now, false));
}

fn wait(sys: &mut System<Snes>, address: u32, byte: u8) {
    for _ in 0..3000 {
        if sys.snes_peek(address) == Some(byte) {
            return;
        }
        let target = Time::snes_master(sys.machine().state.master + 32);
        run(sys, target, &mut ());
    }
    panic!("timeout waiting for {byte:02x} at {address:04x}");
}

fn send_header(sys: &mut System<Snes>, address: u16, mode: u8, command: u8) {
    let [lo, hi] = address.to_le_bytes();
    for (reg, value) in [
        (0x217e, lo),
        (0x217f, hi),
        (0x217d, mode),
        (0x217c, command),
    ] {
        port(sys, reg, value);
    }
    wait(sys, 0x2140, command);
}

#[test]
fn open_ipl_boot_upload_overlay_restart_and_reset() {
    let mut sys = fixture(LOROM);
    assert_eq!(sys.snes_spc_registers().pc, 0xffc0);
    for (address, value) in (0xffc0..=0xffff).zip(OPEN_IPL) {
        assert_eq!(sys.snes_spc_peek(address), value);
    }
    wait(&mut sys, 0x2141, 0xbb);
    assert_eq!(sys.snes_peek(0x2140), Some(0xaa));
    assert!((1600 * 24..=2000 * 24).contains(&sys.machine().state.apu));
    assert_eq!(&sys.snes_memory(Memory::Aram)[..0xf0], &[0; 0xf0]);

    send_header(&mut sys, 0x02fe, 2, 0xcc);
    for index in 0..257u16 {
        let [lo, hi] = index.to_le_bytes();
        port(&mut sys, 0x2141, lo ^ hi);
        port(&mut sys, 0x2140, lo);
        wait(&mut sys, 0x2140, lo);
    }
    assert_eq!(
        &sys.snes_memory(Memory::Aram)[0x03fc..=0x03fe],
        &[254, 255, 1]
    );

    // Disable IPL and write hidden ARAM, then re-enable IPL and jump to reset.
    let restart = [
        0x8f, 0, 0xf1, 0xe8, 0x37, 0xc5, 0xc0, 0xff, 0x8f, 0x80, 0xf1, 0x20, 0x5f, 0xc0, 0xff,
    ];
    send_header(&mut sys, 0x0500, 1, 2);
    for (index, byte) in (0u8..).zip(restart) {
        port(&mut sys, 0x2141, byte);
        port(&mut sys, 0x2140, index);
        wait(&mut sys, 0x2140, index);
    }
    port(&mut sys, 0x2142, 0);
    port(&mut sys, 0x2143, 5);
    port(&mut sys, 0x2141, 0);
    port(&mut sys, 0x2140, 16);
    let StopOutcome::Stopped(entry) = sys.run_snes(
        Time::snes_master(sys.machine().state.master + 50_000),
        DebugRequest {
            apu_pcs: &[0x0500, 0x0503],
            ..DEFAULT
        },
        &mut (),
    ) else {
        panic!("SPC700 must reach its entry breakpoint");
    };
    assert_eq!(entry.reasons.apu_pc, Some(0x0500));
    assert_eq!(
        sys.snes_spc_registers(),
        Registers {
            pc: 0x0500,
            a: 0,
            x: 0,
            y: 0,
            sp: 0xef,
            psw: 2
        }
    );
    let StopOutcome::Stopped(unmapped) = sys.run_snes(
        Time::snes_master(sys.machine().state.master + 50_000),
        DebugRequest {
            apu_pcs: &[0x0500, 0x0503],
            resume: entry.resume,
            ..DEFAULT
        },
        &mut (),
    ) else {
        panic!("SPC700 must reach the instruction after the F1 write");
    };
    assert_eq!(unmapped.reasons.apu_pc, Some(0x0503));
    assert_eq!(sys.snes_spc_peek(0xffc0), 0);
    wait(&mut sys, 0x2140, 0xaa);
    assert_eq!(sys.snes_spc_peek(0xffc0), OPEN_IPL[0]);
    assert_eq!(sys.snes_memory(Memory::Aram)[0xffc0], 0x37);

    let reset = Time::snes_master(sys.machine().state.master);
    assert!(sys.snes_reset_at(reset));
    let after = Board::default().clocks().successor(reset).unwrap();
    run(&mut sys, after, &mut ());
    assert_eq!(sys.snes_spc_registers().pc, 0xffc0);
    assert_eq!(sys.snes_peek(0x2140), Some(0));
    assert_eq!(sys.snes_memory(Memory::Aram)[0xffc0], 0x37);
    wait(&mut sys, 0x2141, 0xbb);
    send_header(&mut sys, 0x0500, 0, 0xcc);
}

#[allow(clippy::result_large_err)]
fn with_ipl(request: IplRequest<'_>, mode: BootMode) -> Result<System<Snes>, BootError> {
    let mut rom = vec![0; 0x8000];
    rom[0] = 0xdb;
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    System::snes_boot_with_ipl(
        Board::default(),
        LOROM,
        rom.into_boxed_slice(),
        0,
        PowerOnPolicy::Zeroed,
        INSTANCE,
        request,
        mode,
    )
}

#[test]
fn boot_modes_fail_before_construction_with_typed_diagnostics() {
    for (request, mode, expected) in [
        (
            IplRequest::StockIpl(None),
            BootMode::Play,
            IplError::MissingStockIpl,
        ),
        (
            IplRequest::StockIpl(Some(&[0; 64])),
            BootMode::Play,
            IplError::InvalidStockIpl,
        ),
        (
            IplRequest::StockIpl(Some(&[0; 63])),
            BootMode::Play,
            IplError::InvalidStockIpl,
        ),
        (
            IplRequest::OpenIpl,
            BootMode::Hardcore,
            IplError::OpenIplIneligible(BootMode::Hardcore),
        ),
        (
            IplRequest::OpenIpl,
            BootMode::Ranked,
            IplError::OpenIplIneligible(BootMode::Ranked),
        ),
        (
            IplRequest::OpenIpl,
            BootMode::Verify,
            IplError::OpenIplIneligible(BootMode::Verify),
        ),
    ] {
        assert_eq!(
            with_ipl(request, mode).err(),
            Some(BootError::Ipl(expected))
        );
    }
}

#[test]
#[ignore = "owner-only: TOP_SNES_STOCK_IPL supplies the hash-inventory image"]
fn stock_ipl_handoff_matches_public_contract() {
    let path = std::env::var_os("TOP_SNES_STOCK_IPL").unwrap();
    let image = std::fs::read(path).unwrap();
    assert_eq!(
        alloc::format!("{:x}", Sha256::digest(&image)),
        "c95f88b299030d5afa55b1031e2b5ef2dff650c4b4e6bb6f8b1359436521278f"
    );
    let mut stock = with_ipl(IplRequest::StockIpl(Some(&image)), BootMode::Play).unwrap();
    let mut open = with_ipl(IplRequest::OpenIpl, BootMode::Play).unwrap();
    assert_ne!(stock.snes_state_identity(), open.snes_state_identity());
    for sys in [&mut stock, &mut open] {
        wait(sys, 0x2141, 0xbb);
        send_header(sys, 0x0200, 0, 0xcc);
        // Execute may already be pending by the time the echo is visible.
        // The IPL's handoff pointer and stack are observable even then.
        assert_eq!(&sys.snes_memory(Memory::Aram)[..2], &[0, 2]);
        assert_eq!(sys.snes_spc_registers().sp, 0xef);
        assert_eq!(sys.snes_peek(0x2140), Some(0xcc));
    }
}

#[test]
fn mirrored_dma_ports_share_latches_and_exact_strobe_timing() {
    let mut sys = fixture(LOROM);
    wait(&mut sys, 0x2141, 0xbb);
    for (direction, address, value) in [(0, 0x10, 0x53), (0x80, 0x11, 0xaa)] {
        let now = sys.machine().state.master;
        run(&mut sys, Time::snes_master(now), &mut ());
        sys.with_machine(|machine| {
            if direction == 0 {
                machine.write(address, value, now, false);
            }
            for (reg, byte) in [
                (0x4300, direction),
                (0x4301, 0x7c),
                (0x4302, address.to_le_bytes()[0]),
                (0x4303, 0),
                (0x4304, 0),
                (0x4305, 1),
                (0x4306, 0),
                (0x420b, 1),
            ] {
                machine.write(reg, byte, now, false);
            }
            machine.state.dma.start(now, 8);
        });
        let mut trace = Trace::default();
        run(&mut sys, Time::snes_master(now + 128), &mut trace);
        assert!(
            trace
                .0
                .iter()
                .any(|effect| matches!(effect, Effect::Main(beat)
            if beat.dma && beat.address == 0x217c && beat.data == value
                && beat.write == (direction == 0)))
        );
    }
    assert_eq!(sys.snes_spc_peek(0xf4), 0x53);
    assert_eq!(sys.snes_peek(0x11), Some(0xaa));
}

#[test]
fn port_after_half_window_stages_until_rollover() {
    let mut sys = fixture(LOROM);
    // NTSC master ticks 10 and 11 straddle the exact APU midpoint at tick 12.
    run(&mut sys, Time::snes_master(10), &mut ());
    port(&mut sys, 0x2140, 0x12);
    assert_eq!(sys.snes_spc_peek(0xf4), 0x12);
    run(&mut sys, Time::snes_master(11), &mut ());
    port(&mut sys, 0x217c, 0x34);
    run(&mut sys, Time::snes_apu(24), &mut ());
    assert_eq!(sys.snes_spc_peek(0xf4), 0x12);
    run(&mut sys, Time::snes_apu(25), &mut ());
    assert_eq!(sys.snes_spc_peek(0xf4), 0x34);
}

#[test]
#[allow(clippy::similar_names)]
fn apu_step_and_listing_use_the_live_ipl() {
    let mut sys = fixture(LOROM);
    let StopOutcome::Stopped(stop) = sys.run_snes(
        Time::snes_apu(24),
        DebugRequest {
            apu_pcs: &[0xffc0],
            ..DEFAULT
        },
        &mut (),
    ) else {
        panic!("missing pending SPC700 breakpoint");
    };
    assert_eq!(stop.reasons.apu_pc, Some(0xffc0));
    assert_eq!(
        sys.snes_spc_disassemble_bytes(0xffc0, &OPEN_IPL[..2])
            .unwrap()
            .1,
        "MOV X,#$EF"
    );
    let StopOutcome::Stopped(step) = sys.run_snes(
        Time::snes_apu(100),
        DebugRequest {
            apu_step: true,
            resume: stop.resume,
            ..DEFAULT
        },
        &mut (),
    ) else {
        panic!("SPC700 must retire the first instruction");
    };
    assert_eq!(
        step.reasons.apu_instruction_retired,
        Some(Time::snes_apu(48))
    );
    assert_eq!(sys.snes_spc_registers().x, 0xef);
}

#[test]
fn embedded_open_ipl_matches_the_assembled_digest() {
    let expected = include_str!("../../../../firmware/snes-ipl/sha256").trim();
    assert_eq!(alloc::format!("{:x}", Sha256::digest(OPEN_IPL)), expected);
}
