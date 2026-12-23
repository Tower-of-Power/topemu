// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;
use top_state::{
    Form, MachineIdentity, Scratch, Slot, Stateful, Synced, decode, encode, load, save, size_bound,
};
use top_vdp::{
    Access, Config, Control, Level4Ack, PalInterlace, PortRead, Ports, Region, VideoHackDefaults,
};
fn ports() -> Ports {
    let mut p = Ports::new(
        Config {
            region: Region::Ntsc,
            pal_interlace: PalInterlace::Fixed313,
            level4_ack: Level4Ack::Horizontal,
        },
        42,
    );
    p.write_control(0x8144);
    p.write_control(0x8f02);
    p
}
fn command(p: &mut Ports, first: u16, second: u16) {
    assert_eq!(p.write_control(first), Control::FirstWord);
    assert!(matches!(p.write_control(second), Control::Command { .. }));
}
#[test]
fn control_dma_query_tracks_the_command_latch_and_enable() {
    for enabled in [false, true] {
        for second in [false, true] {
            for dma in [false, true] {
                let mut p = ports();
                p.write_control(0x8144 | if enabled { 16 } else { 0 });
                if second {
                    p.write_control(0x4000);
                }
                let word = if dma { 0x80 } else { 0 };
                let starts = p.control_starts_dma(word);
                assert_eq!(starts, enabled && second && dma);
                p.write_control(word);
                assert_eq!(p.dma_phase() != top_vdp::DmaPhase::Idle, starts);
            }
        }
    }
}
#[test]
fn command_halves_status_and_latch() {
    let mut p = ports();
    assert_eq!(p.write_control(0x7abc), Control::FirstWord);
    assert_eq!(
        p.write_control(0x8c87),
        Control::Command {
            address: 0x1fabc,
            code: 1
        }
    );
    assert_eq!(p.write_control(0x4000), Control::FirstWord);
    assert_eq!(p.read_status(0xfc00, false), 0xfe04);
    assert_eq!(p.write_control(0x8100), Control::Register);
    assert_ne!(p.read_status(0, false) & 8, 0);
    assert_eq!(p.write_control(0x8c81), Control::Ignored);
    p.write_control(0x8002);
    let hv = p.raster().hv();
    for _ in 0..20 {
        p.tick_pixel();
    }
    assert_eq!(p.raster().hv(), hv);
    p.hl_falling();
    assert_eq!(p.raster().hv(), 10);
}

#[test]
fn fifo_waits_two_byte_pops_and_read_ahead() {
    let mut p = ports();
    command(&mut p, 0x4000, 0x40); // CD4 ignored on write.
    for i in 0..4 {
        assert!(p.write_data(0x1234 + i));
    }
    assert!(!p.write_data(0xbeef));
    // U-0102 single-source: three slot edges; only external slots pop.
    for access in [
        Access::External,
        Access::External,
        Access::Refresh,
        Access::External,
    ] {
        p.service_slot(access);
        assert_eq!(p.read_status(0, false) & 0x300, 0x100);
    }
    p.service_slot(Access::External);
    assert!(p.write_data(0xbeef));
    for _ in 0..8 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.read_status(0, false) & 0x300, 0x200);
    command(&mut p, 0, 0);
    for want in [0x1234, 0x1235, 0x1236, 0x1237, 0xbeef] {
        p.service_slot(Access::External);
        assert_eq!(p.read_data(), PortRead::Wait);
        p.service_slot(Access::External);
        assert_eq!(p.read_data(), PortRead::Word(want));
    }
    command(&mut p, 0, 0x40);
    assert_eq!(p.read_data(), PortRead::Locked);
    command(&mut p, 0, 0);
    assert_eq!(p.read_data(), PortRead::Locked);
}
#[test]
fn shadowed_palette_bits_and_word_address_aliases() {
    let mut p = ports();
    for (first, write_code, read_code, mask) in
        [(0xc000, 0, 0x20, 0x0eee), (0x4000, 0x10, 0x10, 0x03ff)]
    {
        command(&mut p, first + 3, write_code);
        assert!(p.write_data(0x5555));
        command(&mut p, 0x4000, 0);
        assert!(p.write_data(0xaaaa));
        for _ in 0..5 {
            p.service_slot(Access::External);
        }
        command(&mut p, 2, read_code);
        p.service_slot(Access::External);
        assert_eq!(
            p.read_data(),
            PortRead::Word((0x5555 & mask) | (0xaaaa & !mask))
        );
    }
}
fn contents(p: &Ports) -> Vec<u8> {
    let mut all = Vec::new();
    p.blocks(|b| all.extend_from_slice(b.bytes()));
    all
}

fn exercise(p: &mut Ports, mut seed: u32) {
    for _ in 0..4096 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [op, index, high, low] = seed.to_le_bytes();
        let word = u16::from_be_bytes([high, low]);
        match low & 15 {
            0 => {
                p.write_control(word);
            }
            1 => {
                p.write_control(0x8000 | (u16::from(index & 31) << 8) | u16::from(high));
            }
            2 => {
                p.write_data(word);
            }
            3 => {
                p.service_slot(Access::External);
            }
            4 => {
                p.service_slot(Access::Refresh);
            }
            5 => {
                p.hl_falling();
            }
            6 => {
                p.read_status(word, low & 1 != 0);
            }
            7 => {
                p.acknowledge(op & 6);
            }
            8 => {
                // Select a valid prefetch command so reads do not terminate the entire stream.
                p.read_status(word, false);
                p.write_control(u16::from(index));
                p.write_control(u16::from(high & 0x30));
                p.read_data();
            }
            9 => {
                p.service_bus_slot(Access::External, |_| Some(word));
            }
            _ => {
                p.tick_pixel();
            }
        }
    }
}
#[test]
fn deterministic_restore_mid_fifo_write() {
    let id = MachineIdentity {
        fingerprint: [1; 16],
        behaviour_epoch: 1,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let mut m = Synced::new(ports(), NonZeroU64::MIN, &id).unwrap();
    command(&mut m.sys, 0x4000, 0);
    m.sys.write_data(0x1234);
    for _ in 0..3 {
        m.sys.service_slot(Access::External);
    }
    let mut snap = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut snap).unwrap();
    let mut wire = vec![0; size_bound(&m)];
    let mut scratch = Scratch::new(m.sys.scalars());
    encode(&m, Form::Positional, &mut wire, &mut scratch).unwrap();
    for seed in [745, 0, 42, 0xfeed_beef] {
        load(&mut m, &mut snap).unwrap();
        exercise(&mut m.sys, seed);
        let expected = (m.sys.scalars(), contents(&m.sys));
        decode(&mut m, Form::Positional, &wire, &mut scratch).unwrap();
        exercise(&mut m.sys, seed);
        assert_eq!((m.sys.scalars(), contents(&m.sys)), expected);
        // A positional decode starts a new lineage. Refresh the reusable slot.
        decode(&mut m, Form::Positional, &wire, &mut scratch).unwrap();
        save(&mut m, &mut snap).unwrap();
    }
}

#[test]
fn dma_bus_grant_refresh_pair_and_early_release() {
    let mut p = ports();
    for word in [0x8114, 0x9302, 0x9400, 0x95ff, 0x96ff, 0x9741] {
        p.write_control(word);
    }
    command(&mut p, 0x4000, 0x80);
    assert!(p.bus_request());
    for access in [
        Access::External,
        Access::External,
        Access::Refresh,
        Access::SpritePattern,
    ] {
        p.service_bus_slot(access, |_| panic!("premature DMA source"));
    }
    let mut addresses = Vec::new();
    for _ in 0..2 {
        p.service_bus_slot(Access::SpritePattern, |a| {
            addresses.push(a);
            Some(0xabcd)
        });
    }
    assert_eq!(addresses, [0x83_fffe, 0x82_0000]);
    assert!(!p.bus_request());
    assert_eq!(p.read_status(0, false) & 0x202, 0);
    for _ in 0..8 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.read_status(0, false) & 0x202, 0x200);
    command(&mut p, 2, 0);
    for _ in 0..2 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.read_data(), PortRead::Word(0xabcd));
}
#[test]
fn fill_seed_extra_word_then_copy_lane() {
    let mut p = ports();
    for word in [0x8114, 0x8f01, 0x9302, 0x9780] {
        p.write_control(word);
    }
    command(&mut p, 0x4000, 0x80);
    assert!(p.write_data(0xabcd));
    for _ in 0..6 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.read_status(0, false) & 2, 0);
    // Seed at 0/1, then high byte written at (1 XOR 1) and (2 XOR 1).
    let image = contents(&p);
    assert_eq!([image[0], image[1], image[3]], [0xab, 0xab, 0xab]);
    for word in [0x9302, 0x9501, 0x9600, 0x97c0] {
        p.write_control(word);
    }
    command(&mut p, 0x4020, 0xc0);
    for _ in 0..3 {
        p.service_slot(Access::External);
    }
    assert_ne!(p.read_status(0, false) & 2, 0);
    p.service_slot(Access::External);
    assert_eq!(p.read_status(0, false) & 2, 0);
    assert_eq!(&contents(&p)[0x20..0x22], &[0xab, 0xab]);
}

#[test]
fn source_high_hazard_is_reported_to_composition() {
    let mut p = ports();
    p.write_control(0x9700);
    p.write_control(0x4000);
    assert_eq!(p.write_control(0), Control::DmaSourceHazard);
}
#[test]
fn model1_remap_and_byte_read_use_different_lanes() {
    let mut p = ports();
    p.write_control(0x8184);
    command(&mut p, 0x4402, 4);
    p.write_data(0x55aa);
    for _ in 0..3 {
        p.service_slot(Access::External);
    }
    // A16 becomes physical bit 15, A10 becomes bit 1, A1 inverted becomes bit 0.
    assert_eq!(contents(&p)[0x8002], 0xaa);
    command(&mut p, 0x0403, 4);
    p.service_slot(Access::External);
    assert_eq!(p.read_data(), PortRead::Word(0xaaaa));
    p.write_control(0x8104);
    command(&mut p, 0x0003, 0x32);
    p.service_slot(Access::External);
    assert_eq!(p.read_data(), PortRead::Word(0x55aa));
}

#[test]
fn zero_length_transfer_runs_all_65536_beats_with_backpressure() {
    let mut p = ports();
    for word in [0x8114, 0x9300, 0x9400, 0x9701] {
        p.write_control(word);
    }
    command(&mut p, 0xc000, 0x80);
    let mut words = 0u32;
    for _ in 0..32 {
        p.service_bus_slot(Access::SpritePattern, |_| None);
    }
    for _ in 0..20 {
        p.service_bus_slot(Access::SpritePattern, |_| {
            words += 1;
            Some(0)
        });
    }
    assert_eq!(words, 4);
    for _ in 4..65_536 {
        p.service_bus_slot(Access::External, |_| {
            words += 1;
            Some(0)
        });
    }
    assert_eq!(words, 65_536);
    assert!(!p.bus_request());
}

#[test]
fn invalid_write_costs_slots_without_touching_memory() {
    let mut p = ports();
    let initial = contents(&p);
    for (code, slots) in [(0x20, 2), (0x10, 1)] {
        command(&mut p, 4, code);
        assert!(p.write_data(0x7777));
        for _ in 0..2 {
            p.service_slot(Access::Refresh);
        }
        for _ in 0..slots {
            assert_eq!(p.read_status(0, false) & 0x200, 0);
            p.service_slot(Access::External);
        }
        assert_ne!(p.read_status(0, false) & 0x200, 0);
    }
    assert_eq!(contents(&p), initial);
}

#[test]
fn debug_storage_does_not_consume_fifo_dma_latch_or_sprite_flags() {
    let mut p = ports();
    p.write_control(0x8570); // SAT at $E000, H32.
    command(&mut p, 0x6000, 3);
    for index in 0..17_u16 {
        for word in [
            138,
            if index < 16 { index + 1 } else { 0 },
            0,
            128 + index * 8,
        ] {
            assert!(p.write_data(word));
            for _ in 0..4 {
                p.service_slot(Access::External);
            }
        }
    }
    p.write_control(0x8002); // Arm and capture the HV latch before raster movement.
    let latched = p.raster().hv();
    for _ in 0..420 * 14 {
        p.step_video(top_vdp::VideoHacks::DEFAULT, &mut (), |_| None)
            .unwrap();
    }
    assert_eq!(p.raster().hv(), latched);
    assert_ne!(
        p.inspect_ports().status & 0x40,
        0,
        "17 H32 sprites overflow a line"
    );
    command(&mut p, 0x4000, 0);
    p.write_data(0x1234);
    // Leave a partially consumed FIFO entry and a live first command word.
    p.service_slot(Access::External);
    p.write_control(0x4002);
    let before = (p.scalars(), contents(&p));
    for _ in 0..3 {
        let v = p.debug_view();
        assert_eq!(
            (v.vram.len(), v.cram.len(), v.vsram.len()),
            (65536, 128, 80)
        );
        assert_eq!(v.sat_cache.len(), 80);
        assert!(v.sprite_selected.len() <= 20);
    }
    assert_eq!((p.scalars(), contents(&p)), before);
    // The DMA engine is also observable while active, without advancing it.
    p.read_status(0, false);
    for word in [0x8114, 0x9302, 0x9400, 0x9500, 0x9600, 0x9700] {
        p.write_control(word);
    }
    command(&mut p, 0x4000, 0x80);
    let before = (p.scalars(), contents(&p));
    let _ = p.debug_view();
    assert_eq!((p.scalars(), contents(&p)), before);
}
