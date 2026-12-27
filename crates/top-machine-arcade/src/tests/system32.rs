// SPDX-License-Identifier: MPL-2.0
//! Synthetic V60 and Z80 programs. No production member checks are bypassed.

use super::{Arcade, ArcadeExt, NonZeroU64, Player, REGISTRY, Switch, run};
use crate::{
    ArcadeMachine, CabinetInput, GameDef, LoadOp, LoadedRegions, RegionId, RomEntry, RomFlags,
    RomSetDef, Signature, assemble_regions, drivers::system32::Panel,
};
use alloc::{boxed::Box, vec, vec::Vec};
use top_state::file::Directory;
use top_time::Time;

fn sockets(game: &'static GameDef) -> LoadedRegions {
    // At reset jump to a synthetic routine. Select 320 pixels, light D2
    // and release the Z80, which increments a register in a loop.
    let mut program = vec![0; 0x10_0000];
    program[0xf_fff0..0xf_fff6].copy_from_slice(&[0xd6, 0xf3, 0, 1, 0, 0]);
    let mut code = Vec::new();
    for (at, data) in [
        (0x31_ff01_u32, 0),
        (0x31_ff02, 63), // Just the line-indexed backdrop.
        (0x31_ff5f, 0x80),
        (0x60_01bf, 0x7c), // Blue on the final scanline.
        (0xc0_0006, 4),
        (0xc0_001e, 8),
        (0xc0_001c, 6),
    ] {
        code.extend([0x09, 0x80, 0xf4, data, 0xf3]);
        code.extend(at.to_le_bytes());
    }
    program[256..256 + code.len()].copy_from_slice(&code);
    let sound = [0x04, 0x18, 0xfd];
    assemble(game, &program, &sound)
}

fn assemble(game: &'static GameDef, program: &[u8], sound: &[u8]) -> LoadedRegions {
    let entries = [
        ("program", RegionId::MainCpu, program),
        ("sound", RegionId::AudioCpu, sound),
    ]
    .map(|(name, region, bytes)| {
        let sig = Signature::of(bytes);
        RomEntry {
            name,
            region,
            offset: 0,
            length: sig.length,
            crc32: sig.crc32,
            sha1: sig.sha1,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        }
    });
    let set = Box::leak(Box::new(RomSetDef {
        entries: Box::leak(Box::new(entries)),
        regions: game.set.regions,
        ..RomSetDef::empty("synthetic")
    }));
    let members = [("a", program), ("b", sound)];
    assemble_regions(&REGISTRY.resolve(set).unwrap(), &members[..]).unwrap()
}

#[test]
fn driving_vblank_decimal_countdown_updates_video_while_pcm_runs() {
    // Synthetic countdown. Each blank interrupt subtracts one from a
    // packed byte in work RAM and publishes the result as backdrop red.
    let game = REGISTRY.game("radm").unwrap();
    let mut program = vec![0; 0x10_0000];
    program[0xf_fff0..0xf_fff6].copy_from_slice(&[0xd6, 0xf3, 0, 1, 0, 0]);
    // The controller supplies 0x40 on acknowledge. The CPU adds 64,
    // so vector 0x80 points to the handler through table offset 0x200.
    program[0x200..0x204].copy_from_slice(&0x300_u32.to_le_bytes());
    let mut code = vec![
        0x2d, 0x3f, 0xf4, 0, 0xff, 0x20, 0, // interrupt stack
        0x2d, 0x21, 0xf4, 0, 0x11, 0x20, 0, // r1 points into work RAM
        0x09, 0x80, 0xf4, 0x11, 0x61, // MOV.B #11h,[r1]
    ];
    for (at, data) in [
        (0x31_ff02_u32, 63), // backdrop only
        (0xc0_001c, 6),      // enable display and release sound reset
        (0xd0_0000, 0x40),
        (0xd0_0007, 0),
        (0xd0_0006, 0xfe), // unmask only blank start
    ] {
        code.extend([0x09, 0x80, 0xf4, data, 0xf3]);
        code.extend(at.to_le_bytes());
    }
    code.extend([
        0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0, // PSW.IE
        0, 0x6a, 0xff, // HALT, branch back after RETIU
    ]);
    program[0x100..0x100 + code.len()].copy_from_slice(&code);
    let handler = [
        0x59, 0x01, 0xe1, 0x61, 0, // SUBDC #1,[r1],0
        0x09, 0x80, 0x61, 0xf3, 0, 0, 0x60, 0, // MOV.B [r1],palette
        0x09, 0x80, 0xf4, 0xfe, 0xf3, 7, 0, 0xd0, 0, // acknowledge
        0xea, 0xe0, // RETIU 0
    ];
    program[0x300..0x300 + handler.len()].copy_from_slice(&handler);

    // The Z80 starts a repeating two-sample signal independently.
    let mut sound = Vec::new();
    for (at, value) in [
        (0xd000_u16, 0xfe),
        (0xd001, 0x7e),
        (0xc007, 0xc0),
        (0xc000, 255),
        (0xc001, 15),
        (0xc003, 8),
        (0xc008, 0xfe),
    ] {
        sound.extend([0x3e, value, 0x32]); // LD A,n then LD (nn),A
        sound.extend(at.to_le_bytes());
    }
    sound.push(0x76);
    let regions = assemble(game, &program, &sound);
    let mut system = Arcade::from_game(game, &regions, &[15], None, NonZeroU64::MIN).unwrap();
    let mut tick = 0;
    for red in [0_u32, 0x10, 0x09, 0x08] {
        tick = game.driver.next_frame(tick).unwrap();
        let out = run(&mut system, tick);
        assert!(out.samples.iter().any(|(_, sample)| sample[0] > 0));
        assert!(out.samples.iter().any(|(_, sample)| sample[0] < 0));
        assert_eq!(out.frames[0].1[0], 0xff00_0000 | (red << 19));
    }
}

fn panel(machine: &ArcadeMachine) -> Panel {
    let ArcadeMachine::System32(c) = machine else {
        panic!("wrong board")
    };
    c.panel()
}

#[test]
fn holo_machine_keeps_scan_order_and_the_full_pitch() {
    let game = REGISTRY.game("holo").unwrap();
    let regions = sockets(game);
    let mut system = Arcade::from_game(game, &regions, &[15], None, NonZeroU64::MIN).unwrap();
    let out = run(&mut system, 536_932);
    let rgb = system.machine().frame_rgb().unwrap();
    let bottom = 223 * 416 * 3;
    assert_eq!(&rgb[..3], &[0; 3]);
    assert_eq!(&rgb[bottom..bottom + 3], &[0, 0, 248]);
    let raw = &out.frames[0].1;
    assert_eq!(raw[0], 0xff00_0000);
    assert_eq!(raw[223 * 416], 0xff00_00f8);
    assert_eq!(raw[223 * 416 + 319], 0xff00_00f8);
    assert_eq!(raw[223 * 416 + 320], 0xff00_0000);
}

#[test]
fn radm_panel_eeprom_and_split_replay_across_fractional_frames() {
    let game = REGISTRY.game("radm").unwrap();
    let regions = sockets(game);
    let boot = |kept: &[u8]| Arcade::from_game(game, &regions, &[15], Some(kept), NonZeroU64::MIN);
    assert!(boot(&[0; 127]).is_err());
    let mut system = boot(&[0xa6; 128]).unwrap();
    assert_eq!(panel(system.machine()).steering, 128);
    let sample = Panel {
        steering: 0x81,
        accelerator: 201,
        brake: 37,
        board_test: true,
    };
    system.arcade_set_system32_panel(sample).unwrap();
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = 0x30 | Player::START;
    held.switches.bits = Switch::COIN1 | Switch::SERVICE1 | Switch::TEST;
    system.arcade_set_inputs(held).unwrap();
    let first = run(&mut system, 1717);
    assert!(first.frames.is_empty());
    assert_eq!(system.machine().inputs(), held);
    assert_eq!(panel(system.machine()), sample);
    let ArcadeMachine::System32(c) = system.machine() else {
        unreachable!()
    };
    assert!(c.outputs().start_lamp);
    assert_eq!(c.board.visible_width(), 320);
    let mut scratch = system.state_scratch();
    let mut rewind = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut split = run(&mut system, 536_931);
    assert!(split.frames.is_empty());
    let tail = run(&mut system, 1_073_864);
    split.frames.extend(tail.frames);
    split.samples.extend(tail.samples);
    assert_eq!(split.frames.len(), 2);
    assert_eq!(split.frames[0].0, 536_931);
    assert_eq!(split.frames[1].0, 1_073_863);
    assert_eq!(split.frames[0].1.len(), 416 * 224);
    assert_eq!(first.samples.len() + split.samples.len(), 1600);
    system.arcade_reset().unwrap();
    assert_eq!(system.machine().nvram(), &[0xa6; 128]);
    system.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(run(&mut system, 1_073_864), split);
    let mut restored = boot(&[0; 128]).unwrap();
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), Time::arcade(1717));
    assert_eq!(restored.machine().inputs(), held);
    assert_eq!(panel(restored.machine()), sample);
    assert_eq!(restored.machine().nvram(), &[0xa6; 128]);
    assert_eq!(run(&mut restored, 1_073_864), split);
}

#[test]
fn four_player_pins_and_wiring_identity_survive_equal_socket_bytes() {
    let game = REGISTRY.game("spidman").unwrap();
    let regions = sockets(game);
    let boot = |game| Arcade::from_game(game, &regions, &[15], None, NonZeroU64::MIN);
    let shared = boot(game).unwrap();
    let mut separate = boot(REGISTRY.game("spidmanu").unwrap()).unwrap();
    assert_ne!(shared.arcade_fingerprint(), separate.arcade_fingerprint());
    assert!(boot(REGISTRY.game("radm").unwrap()).is_err());
    for seat in 0..4 {
        for bit in [
            Player::UP,
            Player::DOWN,
            Player::LEFT,
            Player::RIGHT,
            16,
            32,
            Player::START,
        ] {
            let mut input = CabinetInput::IDLE;
            input.players[seat].bits = bit;
            input.switches.bits = 1 << seat;
            separate.arcade_set_inputs(input).unwrap();
            assert_eq!(separate.machine().inputs(), input);
        }
    }
    let mut scratch = shared.state_scratch();
    let mut image = vec![0; shared.arcade_positional_len()];
    shared.arcade_encode(&mut image, &mut scratch).unwrap();
    assert!(separate.arcade_decode(&image, &mut scratch).is_err());
    let (size, count) = shared.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = shared
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let before = separate.machine().inputs();
    assert!(
        separate
            .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
            .is_err()
    );
    assert_eq!(separate.machine().inputs(), before);
    assert_eq!(separate.cut(), Time::arcade(0));
}
