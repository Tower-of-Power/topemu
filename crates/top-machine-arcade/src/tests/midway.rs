// SPDX-License-Identifier: MPL-2.0
//! Authored test programs for the four Midway configurations.
use super::{
    Arcade, ArcadeExt, CabinetInput, Directory, NonZeroU64, Player, REGISTRY, Switch, run,
};
use crate::{
    ArcadeMachine, BoardId, GameDef, LoadOp, LoadedRegions, RegionId, RomEntry, RomFlags,
    RomRegion, RomSetDef, Signature, assemble_regions,
    drivers::midway,
    romset::midway::{PIC, PIC_LEN},
};
use alloc::{boxed::Box, vec, vec::Vec};
use top_arcade_midway::FRAME_TICKS;

fn gsp(board: BoardId) -> Vec<u8> {
    let wolf = board == BoardId::MidwayWolfUnit;
    let y_unit = board == BoardId::MidwayYUnit;
    // Configure the raster, set pen zero to orange, arm CMOS and write a marker.
    let mut image = vec![0; 0x10_0000];
    let mut words = Vec::new();
    for (addr, value) in [
        (0xc000_0030u32, if wolf { 505 } else { 252 }),
        (0xc000_0070, 288),
        (0xc000_0050, 20),
        (0xc000_0060, 274),
        (0xc000_0080, 0x9010),
        (if wolf { 0x0188_0000 } else { 0x0180_0000 }, 0x7e00),
        (if y_unit { 0x01c0_0060 } else { 0x0148_0000 }, 0),
        (0x0140_0000, 0x5ca1),
    ] {
        let [a, b, c, d] = addr.to_le_bytes();
        words.extend([
            0x09c0u16,
            value,
            0x0580,
            u16::from_le_bytes([a, b]),
            u16::from_le_bytes([c, d]),
        ]);
    }
    words.push(0xc0ff);
    for (dst, op) in image.chunks_exact_mut(2).zip(words) {
        dst.copy_from_slice(&op.to_le_bytes());
    }
    image[0xf_fffc..].copy_from_slice(&0xff80_0000u32.to_le_bytes());
    image
}

fn sound(adpcm: bool) -> Vec<u8> {
    if adpcm {
        // 6809 writes a constant DAC level and loops.
        let mut bytes = vec![0; 0x5_0000];
        bytes[0x4_c000..0x4_c007].copy_from_slice(&[0x86, 0xc0, 0xb7, 0x28, 0, 0x20, 0xfe]);
        bytes[0x4_fffe..].copy_from_slice(&[0xc0, 0]);
        return bytes;
    }
    // ADSP boot on the even lane. Enable SPORT1 with a two-word
    // autobuffer at 0x3800 and fill it with a nonzero constant.
    let mut data = vec![0xff; 192];
    let ops = [
        0x40_0000u32,
        0x93_ffe0,
        0x37_8000,
        0x34_0014,
        0x34_0028,
        0x40_0020,
        0x93_fef0,
        0x40_0090,
        0x93_ff10,
        0x44_00f0,
        0x93_ff20,
        0x40_c000,
        0x93_fff0,
        0x41_2340,
        0x93_8000,
        0x93_8010,
        0x60_0000,
        0x0d_0cb0,
        0x02_8000,
    ];
    for (slot, op) in data.chunks_exact_mut(8).zip(ops) {
        let [_, a, b, c] = op.to_be_bytes();
        [slot[0], slot[2], slot[4], slot[6]] = [a, b, c, 2];
    }
    data
}

fn fixture(name: &str) -> (&'static GameDef, LoadedRegions) {
    let game = REGISTRY.game(name).unwrap();
    let adpcm = matches!(name, "mk" | "mkla4");
    let program = gsp(game.driver.board_id);
    let sound = sound(adpcm);
    let mut parts = vec![
        (RegionId::MainCpu, program),
        (RegionId::AudioCpu, sound),
        (RegionId::Graphics, vec![0; 4]),
    ];
    if adpcm {
        parts.push((RegionId::Samples, vec![0; 64]));
    }
    if game.driver.board_id == BoardId::MidwayWolfUnit {
        parts.push((PIC, vec![0; PIC_LEN]));
    }
    let mut regions = Vec::new();
    let mut entries = Vec::new();
    let mut members = Vec::new();
    for (id, bytes) in &parts {
        let sig = Signature::of(bytes);
        regions.push(RomRegion {
            id: *id,
            length: bytes.len(),
            erased: 0,
        });
        entries.push(RomEntry {
            name: "socket",
            region: *id,
            offset: 0,
            length: sig.length,
            crc32: sig.crc32,
            sha1: sig.sha1,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        });
        members.push(("socket", bytes.as_slice()));
    }
    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        ..RomSetDef::empty("midway_diag")
    }));
    let diag = Box::leak(Box::new(GameDef {
        title: "Diagnostic",
        driver: game.driver,
        set,
    }));
    let regions = assemble_regions(&REGISTRY.resolve(set).unwrap(), members.as_slice()).unwrap();
    (diag, regions)
}

fn check_ports(machine: &ArcadeMachine, adpcm: bool) {
    let snapshot = match machine {
        ArcadeMachine::MidwayYUnit(c) => c.board.scalars(),
        ArcadeMachine::MidwayTUnit(c) => c.board.scalars(),
        ArcadeMachine::MidwayWolfUnit(c) => c.board.scalars(),
        _ => panic!(),
    };
    let pins = snapshot.inputs();
    assert_eq!(pins.dips, 0xa55a);
    // P1 right, HP, Block. P2 up, HK. Coin 1, start 2, test, service.
    assert_eq!(!pins.ports[0], 0x4138);
    let expected = if adpcm {
        [0x9c71, 0]
    } else if machine.game().driver.board_id == BoardId::MidwayWolfUnit {
        [0x65, 0x71]
    } else {
        [0x71, 0x65]
    };
    assert_eq!([!pins.ports[1], !pins.ports[2]], expected);
}

#[test]
fn midway_cuts_pcm_pixels_inputs_and_cmos_round_trip() {
    for name in ["mkla4", "mk", "mk2", "umk3"] {
        let (game, regions) = fixture(name);
        let boot = |dips: &[u8], kept: Option<&[u8]>| {
            Arcade::from_game(game, &regions, dips, kept, NonZeroU64::MIN)
        };
        let dips = [0x5a, 0xa5];
        assert!(boot(&[0], None).is_err());
        assert!(boot(&dips, Some(&[1])).is_err());
        let mut battery = vec![0x34; game.driver.nvram[0].length];
        let mut live = boot(&dips, Some(&battery)).unwrap();
        let mut held = CabinetInput::IDLE;
        held.players[0].bits = Player::RIGHT | 0x270;
        held.players[1].bits = Player::UP | Player::START | 0x380;
        held.switches.bits = Switch::COIN1 | Switch::TEST | Switch::SERVICE1;
        live.arcade_set_inputs(held).unwrap();
        check_ports(live.machine(), matches!(name, "mk" | "mkla4"));
        let initial = run(&mut live, 10_000_000);
        let partial = live.machine().frame_rgb().unwrap().to_vec();
        assert_eq!(&partial[..3], &[255, 132, 0]);
        assert_eq!(&partial[partial.len() - 3..], &[0; 3]);
        assert_eq!(initial.samples.len(), 399);
        assert_eq!(initial.samples[0].0, 25_000);
        assert!(initial.frames.is_empty());
        battery[..2].copy_from_slice(&0x5ca1u16.to_le_bytes());
        assert_eq!(live.machine().nvram(), battery);
        let mut scratch = live.state_scratch();
        let mut rewind = vec![0; live.arcade_positional_len()];
        live.arcade_encode(&mut rewind, &mut scratch).unwrap();
        let (size, count) = live.arcade_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let used = live.arcade_save_file(&mut file, &mut scratch, &[]).unwrap();
        file.truncate(used);
        let tail = run(&mut live, FRAME_TICKS);
        assert_eq!(tail.samples[0].0, 10_000_000);
        assert_eq!(tail.samples.len() + initial.samples.len(), 877);
        assert!(tail.samples.iter().any(|(_, s)| s[0] != 0), "{name}");
        assert_eq!(tail.frames.len(), 1);
        assert_eq!(tail.frames[0].0, FRAME_TICKS - 1);
        assert_eq!(tail.frames[0].1.len(), 400 * 254);
        assert!(tail.frames[0].1.iter().all(|&p| p == 0xffff_8400), "{name}");
        live.arcade_decode(&rewind, &mut scratch).unwrap();
        assert_eq!(live.machine().frame_rgb().unwrap(), partial);
        assert_eq!(run(&mut live, FRAME_TICKS), tail);
        let mut dir = Directory::new(count);
        let mut wrong = boot(&[0x5a, 0], None).unwrap();
        assert!(
            wrong
                .arcade_load_file(&file, &mut scratch, &mut dir)
                .is_err()
        );
        let mut restored = boot(&dips, None).unwrap();
        assert_eq!(live.arcade_fingerprint(), restored.arcade_fingerprint());
        restored
            .arcade_load_file(&file, &mut scratch, &mut dir)
            .unwrap();
        assert_eq!(restored.machine().inputs(), held);
        assert_eq!(restored.machine().frame_rgb().unwrap(), partial);
        assert_eq!(run(&mut restored, FRAME_TICKS), tail);
        restored.arcade_reset().unwrap();
        assert_eq!(restored.machine().nvram(), battery);
    }
}

#[test]
fn wolf_requires_an_audited_pic_and_the_registered_recipe() {
    let (diag, regions) = fixture("umk3");
    let boot = |g| Arcade::from_game(g, &regions, &[0; 2], None, NonZeroU64::MIN);
    assert!(boot(diag).is_ok());
    assert!(midway::inventory_only(&midway::MK3));
    assert!(!midway::inventory_only(&midway::UMK3));
    assert!(boot(&midway::MK3).is_err());
    assert!(boot(&midway::UMK3).is_err());
}

#[test]
fn truncated_graphics_stack_preserves_cabinet_checkpoint() {
    use top_state::{Put, ScalarState, Stateful};

    #[derive(Default)]
    struct Wire(Vec<u8>);
    impl Put for Wire {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    let (game, regions) = fixture("mk2");
    let mut live = Arcade::from_game(game, &regions, &[0; 2], None, NonZeroU64::MIN).unwrap();
    let mut checkpoint = live.machine().scalars();
    let mut before = Wire::default();
    checkpoint.write_scalars(&mut before);
    let mut held = CabinetInput::IDLE;
    held.switches.bits = Switch::COIN1;
    live.arcade_set_inputs(held).unwrap();
    run(&mut live, 50_000);
    let next = live.machine().scalars();
    let mut wire = Wire::default();
    next.write_scalars(&mut wire);
    assert_eq!(wire.0.len(), live.machine().positional_scalar_len());
    // The final u64 is the empty TMS34010 continuation count (ADR-0097).
    assert!(wire.0.ends_with(&0u64.to_be_bytes()));
    wire.0.pop();
    assert!(checkpoint.read_scalars(&mut &wire.0[..]).is_err());
    wire.0.clear();
    next.write_file_scalars(&mut wire);
    assert_eq!(wire.0.len(), next.file_len());
    wire.0.pop();
    assert!(checkpoint.read_file_scalars(&mut &wire.0[..]).is_err());
    wire.0.clear();
    checkpoint.write_scalars(&mut wire);
    assert_eq!(wire.0, before.0);
}
