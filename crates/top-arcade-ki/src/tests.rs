// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures. Board wiring and timing expectations are
//! single-source (MAME) or provisional as numbered in the crate notes.

use crate::{
    Board, Disk, Event, FRAME_TICKS, Geometry, Inputs, LINE_TICKS, Player, Profile, VBLANK, WIDTH,
    ide::Ide,
};
use alloc::{sync::Arc, vec, vec::Vec};
use top_r4600::{RESET_VECTOR, cp0};
use top_state::StateError;

const ATA: u64 = 0x1000_0100;
const PROFILES: [Profile; 3] = [Profile::Ki, Profile::Ki2, Profile::Ki2Kit];

fn disk(slots: u32) -> Disk {
    let mut bytes = vec![0; 8 * 512];
    for (i, pair) in bytes.chunks_exact_mut(2).enumerate() {
        pair.copy_from_slice(&u16::try_from(i).unwrap().to_le_bytes());
    }
    let mut id = [0; 256];
    id[27] = 0x4142;
    id[255] = 0x1234;
    Disk::new(
        bytes.into(),
        Geometry {
            cylinders: 2,
            heads: 2,
            sectors: 2,
        },
        Some(Arc::new(id)),
        slots,
    )
    .unwrap()
}

// A four-word signed ramp in internal DM. Bootstrap jumps past the
// IRQ2 handler, which consumes a command and returns it through AX1.
fn sound_rom() -> Arc<[u8]> {
    let mut program = vec![0x18_008f_u32, 0, 0, 0, 0x83_4001, 0x93_4001, 0x0a_001f, 0];
    program.extend([0x40_0000, 0x93_ffe0, 0x37_8000, 0x34_0014, 0x34_0048]);
    for sample in [-300_i16, -100, 100, 300] {
        let bits = u16::from_le_bytes(sample.to_le_bytes());
        program.push(0xa0_0000 | (u32::from(bits) << 4));
    }
    for (address, value) in [(0x3ff2, 0x400f), (0x3ff1, 9), (0x3fef, 2), (0x3fff, 0xc00)] {
        program.extend([0x40_0000 | (value << 4), 0x90_0000 | (address << 4)]);
    }
    // Read the first word with postincrement, start TX1, enable IRQ2.
    program.extend([0x60_0000, 0x0d_0cb0, 0x3c_0203, 0x02_8000, 0x18_01cf]);
    let mut bytes = vec![0xff; 32 * 8];
    for (word, dest) in program.into_iter().zip(bytes.chunks_exact_mut(8)) {
        let [_, hi, mid, lo] = word.to_be_bytes();
        dest[0] = hi;
        dest[2] = mid;
        dest[4] = lo;
    }
    bytes[6] = 3;
    bytes.into()
}

fn board(profile: Profile, program: &[u32]) -> Board {
    let mut boot = vec![0; 0x8_0000];
    for (word, dest) in program.iter().zip(boot.chunks_exact_mut(4)) {
        dest.copy_from_slice(&word.to_le_bytes());
    }
    Board::new(profile, boot.into(), sound_rom(), disk(1)).unwrap()
}

fn boot_program(profile: Profile) -> Vec<u32> {
    let [page, reset, trigger, data]: [u32; 4] = if profile == Profile::Ki2 {
        [0x98, 0x90, 0x80, 0xa0]
    } else {
        [0x80, 0x88, 0x90, 0x98]
    };
    // LBU status, ANDI DRQ, BEQ back, delay slot.
    let poll = [0x9027_0138_u32, 0x30e7_0008, 0x10e0_fffd, 0];
    let mut code: Vec<u32> = vec![
        0x3c01_b000,
        0x3c02_a003,
        0x3c03_a006,
        0x3c04_a800,
        0x9425_0000 | page,
        0xa485_0000, // report P1 through DRAM
        0x2406_0001,
        0xac26_0000 | reset,
        0x3406_9d35,
        0xa426_0000 | data,
        0x2406_0002,
        0xac26_0000 | trigger,
        0x2406_0020,
        0xa026_0138, // read CHS 0/0/1
        0x2408_0100,
    ];
    code.extend(poll);
    code.extend([
        0x9429_0100,
        0xa489_0002,
        0x2484_0002,
        0x2508_ffff,
        0x1500_fffb,
        0,
        0xa449_190a, // word 255 to (5,10) on page zero
        0x340a_7c00,
        0xa46a_990a, // blue on page one
        0x2406_0002,
        0xa026_0118,
        0x2406_0001,
        0xa026_0110,
        0x2406_0030,
        0xa026_0138,
        0x2408_0100,
    ]);
    code.extend(poll);
    code.extend([
        0xa429_0100,
        0x2508_ffff,
        0x1500_fffd,
        0, // write 256 copies
        0x2406_0400,
        0x4086_6000,
        0x4200_0020, // WAIT for IP2
        0x2406_0004,
        0xac26_0000 | page,
        0x4080_6000,
        0x4200_0020,
    ]);
    code
}

#[test]
fn reset_program_and_mid_sector_replay_on_every_population() {
    for profile in PROFILES {
        let mut machine = board(profile, &boot_program(profile));
        machine.set_inputs(Inputs {
            players: [Player(Player::QUICK_KICK), Player(0)],
            ..Inputs::default()
        });
        let mut start = Vec::new();
        machine.run_until(7501, |tick, event| start.push((tick, event)));
        assert!(
            start
                .iter()
                .any(|&(_, event)| event == Event::Interrupts(2))
        );
        assert_eq!(&machine.bus.dram[..6], &[0xf7, 0xff, 0, 0, 1, 0]);
        assert!((1..256).contains(&machine.cpu().regs.get(8)));
        assert_eq!(machine.bus.load(ATA + 0x70, 1), 0x48);
        let cut = machine.checkpoint();
        let mut expected = Vec::new();
        for replay in [false, true] {
            let mut events = Vec::new();
            if replay {
                machine.reset();
                machine.restore(&cut).unwrap();
                for end in [7502, 7503, 7504, 12_500, 33_517, VBLANK, VBLANK + 1] {
                    machine.run_until(end, |tick, event| events.push((tick, event)));
                }
            }
            machine.run_until(VBLANK + 100, |tick, event| events.push((tick, event)));
            if replay {
                assert_eq!(expected, events);
            } else {
                expected.clone_from(&events);
            }
            assert!(events.contains(&(VBLANK, Event::VBlank)));
            assert!(events.contains(&(VBLANK, Event::Interrupts(3))));
            assert_eq!(machine.cpu().cp0.read(cp0::CAUSE) & 0x0c00, 0x0c00);
            assert_eq!(machine.take_reply(), Some(0x9d35));
            let ramp: Vec<_> = events
                .iter()
                .filter_map(|&(_, event)| match event {
                    Event::Native(n) => Some(n),
                    _ => None,
                })
                .take(5)
                .collect();
            assert_eq!(ramp, [-300, -100, 100, 300, -300]);
            assert!(
                events
                    .iter()
                    .any(|&(_, e)| matches!(e, Event::Stereo(_, [l, r]) if l != 0 && l == r))
            );
            assert_eq!(&machine.bus.dram[512..514], &[0xff, 0]);
            assert_eq!(machine.bus.video.page, 4);
            let pos = 4 * (10 * WIDTH + 5);
            assert_eq!(&machine.frame_rgba()[pos..pos + 4], &[255, 57, 0, 255]);
            assert_eq!(&machine.bus.sram[0x5990a..0x5990c], &[0, 0x7c]);
            assert_eq!(machine.overlay().len(), 532);
            assert_eq!(&machine.overlay()[12..20], &1_u64.to_be_bytes());
            assert_eq!(&machine.overlay()[20..24], &[0xff, 1, 0xfe, 1]);
            assert_eq!(machine.bus.load(ATA + 0x38, 1), 0x40);
            assert_eq!(machine.bus.interrupts(), 1);
        }
    }
}

fn clocks(ide: &mut Ide, count: usize) {
    for _ in 0..count {
        ide.clock();
    }
}

fn command(ide: &mut Ide, byte: u16) {
    ide.write(0x38, byte);
    clocks(ide, 999);
    assert_eq!(ide.read(0x70), 0x80);
    assert_eq!(ide.read(0), 0xffff);
    clocks(ide, 1);
}

#[test]
fn identify_selection_and_irq_acknowledgement() {
    let mut ide = Ide::new(disk(1), false).unwrap();
    ide.write(0x30, 0xb0);
    ide.write(0x38, 0xec);
    assert_eq!(ide.read(0x38), 0xffff);
    ide.write(0x30, 0xa0);
    ide.write(0x70, 2);
    command(&mut ide, 0xec);
    assert_eq!(ide.read(0x70), 0x48);
    assert!(!ide.irq());
    ide.write(0x70, 0);
    assert!(ide.irq());
    assert_eq!(ide.read(0x3c), 0x48);
    assert!(!ide.irq());
    for i in 0..256 {
        let expected = match i {
            27 => 0x4142,
            255 => 0x1234,
            _ => 0,
        };
        assert_eq!(ide.read(4), expected);
    }
    assert_eq!(ide.read(0), 0xffff);
    assert_eq!(ide.read(0x38), 0x40);
    let bare = Disk::new(
        vec![0; 512].into(),
        Geometry {
            cylinders: 1,
            heads: 1,
            sectors: 1,
        },
        None,
        1,
    )
    .unwrap();
    let mut target = Ide::new(bare, false).unwrap();
    command(&mut target, 0xec);
    assert_eq!(target.read(0x38), 0x41);
    assert_eq!(target.read(8), 4);
}

#[test]
fn chs_rollover_lba_zero_count_and_software_reset() {
    let mut ide = Ide::new(disk(1), false).unwrap();
    ide.write(0x30, 0xa1);
    ide.write(0x18, 2);
    ide.write(0x10, 2);
    command(&mut ide, 0x20);
    assert_eq!(ide.read(0x38), 0x48);
    for value in 768..1024 {
        assert_eq!(ide.read(0), value);
    }
    assert_eq!(ide.read(0x70), 0x80);
    clocks(&mut ide, 40);
    assert!(ide.irq());
    assert_eq!(ide.read(0x18), 1);
    assert_eq!(ide.read(0x20), 1);
    assert_eq!(ide.read(0x30), 0xa0);
    for value in 1024..1280 {
        assert_eq!(ide.read(0), value);
    }
    assert_eq!(ide.read(0x10), 0);
    assert_eq!(ide.read(0x18), 1);
    ide.write(0x20, 0);
    ide.write(0x30, 0xe0);
    ide.write(0x18, 7);
    command(&mut ide, 0x20);
    for value in 1792..2048 {
        assert_eq!(ide.read(0), value);
    }
    assert_eq!(ide.read(0x10), 255);
    clocks(&mut ide, 40);
    assert_eq!(ide.read(0x38), 0x41);
    assert_eq!(ide.read(8), 0x10);
    ide.write(0x18, 0);
    command(&mut ide, 0x20);
    assert!(ide.irq());
    assert_eq!(ide.read(0), 0);
    ide.write(0x70, 4);
    clocks(&mut ide, 3000);
    assert!(!ide.irq());
    assert_eq!(ide.read(0x38), 0x80);
    ide.write(0x70, 0);
    assert_eq!(ide.read(0x38), 0x40);
    assert_eq!(ide.read(0x30), 0xa0);
}

#[test]
fn interrupted_writes_overlay_exhaustion_and_cold_mount() {
    let mut machine = board(Profile::Ki, &[]);
    command(&mut machine.bus.ide, 0x30);
    assert!(!machine.bus.ide.irq());
    for _ in 0..255 {
        machine.bus.store(ATA, 0xcafe, 0x03);
    }
    let cut = machine.checkpoint();
    machine.reset();
    assert_eq!(machine.cpu().regs.pc, RESET_VECTOR);
    assert_eq!(machine.overlay().len(), 12);
    machine.restore(&cut).unwrap();
    machine.bus.store(ATA + 4, 0xbeef, 0x03);
    clocks(&mut machine.bus.ide, 9999);
    assert_eq!(machine.overlay().len(), 12);
    machine.bus.ide.clock();
    assert!(machine.bus.ide.irq());
    let saved = machine.overlay().to_vec();
    machine.reset();
    assert_eq!(machine.overlay(), saved);
    let ide = &mut machine.bus.ide;
    ide.write(0x18, 2);
    command(ide, 0x30);
    for _ in 0..256 {
        ide.write(0, 0);
    }
    clocks(ide, 10_000);
    assert_eq!(ide.read(0x38), 0x41);
    assert_eq!(machine.overlay(), saved);

    let mut cold = board(Profile::Ki, &[]);
    cold.mount_overlay(&saved).unwrap();
    command(&mut cold.bus.ide, 0x20);
    for _ in 0..255 {
        assert_eq!(cold.bus.load(ATA, 2), 0xcafe);
    }
    assert_eq!(cold.bus.load(ATA, 2), 0xbeef);
    cold.bus.ide.write(0x10, 1);
    command(&mut cold.bus.ide, 0x30);
    for value in 0..256 {
        cold.bus.ide.write(0, value);
    }
    clocks(&mut cold.bus.ide, 10_000);
    assert_eq!(cold.overlay().len(), 12);
}

#[test]
fn kit_only_observes_lower_alias_and_keeps_latches_across_deselection() {
    for profile in PROFILES {
        let mut machine = board(profile, &[]);
        let bus = &mut machine.bus;
        bus.store(ATA + 0x30, 0xfa, 0x01);
        assert_eq!(bus.load(ATA + 0x34, 1), 0xfa);
        if profile == Profile::Ki2Kit {
            assert_eq!(bus.load(ATA + 0x30, 1), 0x5a);
            for count in 1_u64..=16 {
                bus.store(ATA + 0x30, 0xb5, 0x01);
                let value = 0x10 | (0x0f ^ (count & 0x0f));
                assert_eq!(bus.load(ATA + 0x30, 1), value);
                assert_eq!(bus.load(ATA + 0x30, 1), value);
                bus.store(ATA + 0x30, 0xa0, 0x01);
                assert_eq!(bus.load(ATA + 0x30, 1), 0xa0);
            }
            bus.store(ATA + 0x34, 0xb7, 0x01);
            assert_eq!(bus.load(ATA + 0x30, 1), 0xb7);
        } else {
            assert_eq!(bus.load(ATA + 0x30, 1), 0xfa);
        }
    }
}

#[test]
fn door_controls_dips_and_coin_output_have_separate_polarity() {
    let mut machine = board(Profile::Ki2, &[]);
    let mut inputs = Inputs {
        players: [
            Player(Player::UP | Player::START | Player::FIERCE_KICK),
            Player(Player::RIGHT | Player::MEDIUM_PUNCH),
        ],
        switches: Inputs::TEST
            | Inputs::COIN1
            | Inputs::COIN3
            | Inputs::BILL
            | Inputs::SERVICE
            | Inputs::VOLUME_DOWN,
        dips: [0xff; 2],
    };
    machine.set_inputs(inputs);
    assert_eq!(machine.bus.load(0x1000_0098, 2), 0xd39f);
    assert_eq!(machine.bus.load(0x1000_0090, 2), 0xbdfd);
    assert_eq!(machine.bus.load(0x1000_0080, 2), 0xffff);
    inputs.switches |= Inputs::DOOR_OPEN;
    for bit in 0..16 {
        let dips = !(1_u16 << bit);
        inputs.dips = dips.to_le_bytes();
        machine.set_inputs(inputs);
        assert_eq!(machine.bus.load(0x1000_0088, 2), u64::from(dips));
    }
    assert_eq!(machine.bus.load(0x1000_0098, 2), 0x439f);
    assert_eq!(machine.bus.load(0x1000_0090, 2), 0x1dfd);
    assert_eq!(machine.bus.load(0x1000_0080, 2), 0xfff7);
    machine.bus.store(0x1000_00b0, 1, 0x0f);
    assert_eq!(machine.coin_output(), 0);
    machine.bus.store(0x1000_00b8, 0xfeed_beef, 0x05);
    assert_eq!(machine.coin_output(), 0x00ed_00ef);
    assert_eq!(machine.inputs(), inputs);
}

#[test]
fn held_strobe_partial_stores_and_reset_during_boot() {
    let mut machine = board(Profile::Ki, &[0x4200_0020]);
    machine.bus.store(0x1000_0088, 1, 0x01);
    machine.bus.store(0x1000_0099, 0xab, 0x01);
    machine.bus.store(0x1000_0098, 0xcd, 0x01);
    machine.bus.store(0x1000_0090, 2, 0x01);
    machine.bus.store(0x1000_0098, 0x5555, 0x03);
    machine.bus.store(0x1000_0090, 2, 0x01);
    assert_eq!(machine.bus.load(0x1000_0090, 1), 0xfd);
    assert_eq!(machine.bus.sound.dcs.peek_dm(0x3400), 0xabcd);
    machine.run_until(101, |_, _| {});
    let cut = machine.checkpoint();
    machine.bus.store(0x1000_0088, 0, 0x01);
    assert_eq!(machine.sound_status(), 0x0c00);
    machine.restore(&cut).unwrap();
    machine.run_until(6000, |_, _| {});
    assert_eq!(machine.bus.load(0x1000_0090, 1), 0xff);
    assert_eq!(machine.take_reply(), Some(0xabcd));
    machine.bus.store(0x1000_0090, 0, 0x01);
    machine.bus.store(0x1000_0090, 2, 0x01);
    machine.run_until(6400, |_, _| {});
    assert_eq!(machine.take_reply(), Some(0x5555));
}

#[test]
fn wide_memory_and_per_dot_page_selection() {
    let mut machine = board(Profile::Ki, &[0x4200_0020]);
    let bus = &mut machine.bus;
    for end in [0x7_fff8, 0x087f_fff8] {
        bus.store(end, 0x0123_4567_89ab_cdef, 0xff);
        bus.store(end, 0, 0x81);
        assert_eq!(bus.load(end, 8), 0x0023_4567_89ab_cd00);
        assert_eq!(bus.load(end + 0x1_0000_0000, 8), u64::MAX);
    }
    bus.store(0x1fc0_0000, 0, 0x0f);
    assert_eq!(bus.load(0x1fc0_0000, 4), 0x4200_0020);
    bus.store(0x30000, 0x801f, 0x03);
    bus.store(0x58002, 0x03e0, 0x03);
    bus.store(0x58280, 0x7c00, 0x03);
    bus.store(0x7d7fe, 0xffff, 0x03);
    bus.store(0x7d800, 0x1234, 0x03);
    machine.run_until(48, |_, _| {});
    machine.bus.store(0x1000_0080, 4, 0x01);
    machine.run_until(VBLANK, |_, _| {});
    assert_eq!(machine.bus.interrupts(), 0);
    machine.run_until(VBLANK + 1, |_, _| {});
    let pixels = machine.frame_rgba();
    assert_eq!(&pixels[..8], &[255, 0, 0, 255, 0, 255, 0, 255]);
    assert_eq!(&pixels[1280..1284], &[0, 0, 255, 255]);
    assert_eq!(&pixels[pixels.len() - 4..], &[255; 4]);
    assert_eq!(machine.bus.load(0x7d800, 2), 0x1234);
    assert_eq!(LINE_TICKS, 19_488);
    assert_eq!(FRAME_TICKS, 5_086_368);
    machine.run_until(FRAME_TICKS, |_, _| {});
    assert_eq!(machine.bus.interrupts(), 1);
    machine.run_until(FRAME_TICKS + 1, |_, _| {});
    assert_eq!(machine.bus.interrupts(), 0);
}

#[test]
fn incompatible_cuts_do_not_modify_the_machine() {
    let mut machine = board(Profile::Ki2, &[0x4200_0020]);
    machine.run_until(17, |_, _| {});
    for other in [
        board(Profile::Ki2Kit, &[0x4200_0020]),
        board(Profile::Ki2, &[0]),
    ] {
        assert_eq!(
            machine.restore(&other.checkpoint()),
            Err(StateError::Identity)
        );
        assert_eq!(machine.tick(), 17);
        assert_eq!(machine.cpu().regs.pc, RESET_VECTOR + 4);
    }
}

#[test]
fn task_file_aliases_do_not_duplicate_or_invent_pio_transfers() {
    let mut machine = board(Profile::Ki, &[]);
    let bus = &mut machine.bus;
    bus.store(ATA + 0x3c, 0x20, 0x01);
    clocks(&mut bus.ide, 1000);
    assert_eq!(bus.load(ATA + 0x39, 1), 0xff);
    assert_eq!(bus.interrupts(), 2);
    assert_eq!(bus.load(ATA, 1), 0xff);
    assert_eq!(bus.load(ATA, 8) & 0xffff, 0);
    assert_eq!(bus.load(ATA + 4, 4) & 0xffff, 1);
    assert_eq!(bus.load(ATA, 2), 2);
    assert_eq!(bus.load(ATA + 0x3c, 1), 0x48);
    assert_eq!(bus.interrupts(), 0);
}

#[test]
fn translated_geometry_and_multi_sector_write_request() {
    let mut ide = Ide::new(disk(2), false).unwrap();
    ide.write(0x10, 4);
    command(&mut ide, 0x91);
    assert_eq!(ide.read(0x38), 0x40);
    ide.write(0x10, 2);
    ide.write(0x18, 4);
    command(&mut ide, 0x30);
    assert_eq!(ide.read(0x70), 0x48);
    assert!(!ide.irq());
    for _ in 0..256 {
        ide.write(0, 0xfeed);
    }
    clocks(&mut ide, 10_039);
    assert_eq!(ide.read(0x70), 0x80);
    assert!(!ide.irq());
    ide.clock();
    assert!(ide.irq());
    assert_eq!(ide.read(0x38), 0x48);
    assert_eq!(ide.read(0x20), 1);
    assert_eq!(ide.read(0x18), 1);
    for _ in 0..256 {
        ide.write(0, 0xcafe);
    }
    clocks(&mut ide, 10_000);
    assert!(ide.irq());
    assert_eq!(ide.read(0x38), 0x40);
    assert_eq!(ide.read(0x10), 0);
    assert_eq!(&ide.overlay.body()[12..20], &3_u64.to_be_bytes());
    assert_eq!(&ide.overlay.body()[532..540], &4_u64.to_be_bytes());
}
