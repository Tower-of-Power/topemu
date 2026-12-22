// SPDX-License-Identifier: MPL-2.0
//! Authored Zapper light gun integration tests (`#850`, `S-NES-IO` notes 2–3, 10–11):
//! hit on bright target, miss on dark/off-screen/blanking pixels, driven backdrop in
//! forced blank, luminance-dependent persistence window timing, half/full trigger &
//! 100 ms RC release tail, Port 1/Port 2/Famicom DA-15 wiring, hot-plug at frame cut
//! without restart, and savestate round-trip determinism.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_time::{NesTimingProfile, Time};

use super::{
    DmaArbiter, JoyButton, JoyPortsState, Nes, NesConfig, NesConsoleProfile, NesExpansionDevice,
    NesFrameWorkspace, NesHostEvent, NesHostEventError, NesPortDevice, ZapperTrigger,
    dma::sample_joy_port_no_shift, zapper_luminance_mv, zapper_persistence_dots,
    zapper_trigger_release_ticks,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// Polls $4017 -> $00 and $4016 -> $01 in a tight 17-cycle loop.
const POLL_PORTS_CODE: &[u8] = &[
    0xad, 0x17, 0x40, // LDA $4017
    0x85, 0x00, // STA $00
    0xad, 0x16, 0x40, // LDA $4016
    0x85, 0x01, // STA $01
    0x4c, 0x00, 0xc0, // JMP $C000
];

// Writes strobe 1 then 0 to $4016 and repeatedly reads $4017 -> $00 and $4016 -> $01.
const STROBE_AND_POLL_CODE: &[u8] = &[
    0xa9, 0x01, // LDA #$01
    0x8d, 0x16, 0x40, // STA $4016 (OUT0 = 1)
    0xa9, 0x00, // LDA #$00
    0x8d, 0x16, 0x40, // STA $4016 (OUT0 = 0)
    0xad, 0x17, 0x40, // LDA $4017
    0x85, 0x00, // STA $00
    0xad, 0x16, 0x40, // LDA $4016
    0x85, 0x01, // STA $01
    0x4c, 0x00, 0xc0, // JMP $C000
];

fn make_zapper_rom(code: &[u8]) -> Vec<u8> {
    let mut prg = vec![0xea_u8; 16_384];
    prg[..code.len()].copy_from_slice(code);
    for vec_addr in [0xfffa_u16, 0xfffc, 0xfffe] {
        let off = usize::from(vec_addr - 0xc000);
        prg[off..off + 2].copy_from_slice(&0xc000_u16.to_le_bytes());
    }

    // Tile 0: transparent (backdrop $3F00). Tile 1: solid colour index 1 ($3F01).
    let mut chr = vec![0u8; 8_192];
    for row in 0..8usize {
        chr[16 + row] = 0xff;
    }

    let mut image = Vec::with_capacity(16 + prg.len() + chr.len());
    let mut header = [0u8; 16];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 1;
    header[5] = 1;
    header[6] = 1; // Vertical mirroring
    image.extend_from_slice(&header);
    image.extend_from_slice(&prg);
    image.extend_from_slice(&chr);
    image
}

fn run_to(sys: &mut System<Nes>, target: Time) {
    assert_eq!(
        sys.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

fn run_to_frame_cut(sys: &mut System<Nes>) -> Time {
    let tb = sys.nes_config().profile.timebase();
    let horizon = Time::nes(sys.cut().edge + tb.full_frame_ticks() + tb.ppu_dot_ticks());
    let mut rec = sys.slot();
    let mut eq = sys.slot();
    let mut ws = NesFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let result = sys.nes_run_frame_video(&mut Play, horizon, &mut ws, &mut ());
    assert!(result.frame_cut, "expected VBlank frame cut");
    match result.outcome {
        RunOutcome::Reached(cut) => cut,
        other => panic!("unexpected frame run outcome: {other:?}"),
    }
}

fn advance_to_visible_frame_start(sys: &mut System<Nes>) -> u64 {
    let tb = sys.nes_config().profile.timebase();
    let dot_ticks = tb.ppu_dot_ticks();
    while !(sys.raster_position().line == 0 && sys.raster_position().dot == 0) {
        let next = Time::nes(sys.cut().edge + dot_ticks);
        run_to(sys, next);
    }
    sys.cut().edge
}

fn pixel_tick(frame_start: u64, x: u8, y: u8, timing: NesTimingProfile) -> u64 {
    let dot_ticks = top_time::NesTimebase::new(timing).ppu_dot_ticks();
    frame_start + (u64::from(y) * 341 + u64::from(x) + 1) * dot_ticks
}

fn setup_bright_target_scene(sys: &mut System<Nes>, target_color: u8, mask: u8) {
    // Black backdrop ($0F), bright target tile at col=4, row=3 (x=32..=39, y=24..=31).
    let mut nt = [0u8; 960];
    nt[3 * 32 + 4] = 1;
    assert!(tamper(sys, |m| m.ppu.ciram.write(0, &nt)));
    assert!(tamper(sys, |m| m.ppu.palette.set(0, 0x0f)));
    assert!(tamper(sys, |m| m.ppu.palette.set(1, target_color)));
    tamper(sys, |m| m.ppu.state.ctrl = 0x00);
    tamper(sys, |m| m.ppu.state.mask = mask);
}

fn save_file(sys: &System<Nes>) -> Vec<u8> {
    let mut tools = sys.nes_file_tools().unwrap();
    let mut buf = vec![0u8; tools.size_bound()];
    let len = sys.nes_save_file(&mut buf, &mut tools).unwrap();
    buf.truncate(len);
    buf
}

#[test]
fn zapper_hits_bright_target_with_exact_persistence_window() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);
    for (color, expected_lines) in [(0x30_u8, 26_u64), (0x10, 24), (0x00, 19)] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        let cut = run_to_frame_cut(&mut sys);
        setup_bright_target_scene(&mut sys, color, 0x0a);

        // Attach Zapper on Port 2 at the unexecuted VBlank cut and aim at target (32, 24).
        sys.nes_push_event(
            cut,
            NesHostEvent::AttachPort {
                port: 1,
                device: NesPortDevice::Zapper,
            },
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::Zapper {
                port: 1,
                x: 32,
                y: 24,
                offscreen: false,
                trigger: ZapperTrigger::Released,
            },
        )
        .unwrap();

        let frame_start = advance_to_visible_frame_start(&mut sys);
        let hit_at = pixel_tick(frame_start, 32, 24, NesTimingProfile::Ntsc);
        let duration = expected_lines * 341 * 8;

        // Strictly before aimed dot: dark (D3 == 1).
        run_to(&mut sys, Time::nes(hit_at));
        assert_ne!(sys.peek_cpu(0x4017) & 0x08, 0, "color={color:#04x}");
        assert_ne!(sys.peek_cpu(0x0000) & 0x08, 0, "color={color:#04x}");

        // Immediately after aimed dot fires at `hit_at`: light detected (D3 == 0).
        run_to(&mut sys, Time::nes(hit_at + 1));
        assert_eq!(sys.peek_cpu(0x4017) & 0x08, 0, "color={color:#04x}");
        assert_eq!(
            sys.nes_zapper_state(1).unwrap().light_until,
            hit_at + duration
        );

        // CPU polling loop observes D3 == 0 in WRAM $00.
        run_to(&mut sys, Time::nes(hit_at + 512));
        assert_eq!(sys.peek_cpu(0x0000) & 0x08, 0, "color={color:#04x}");

        // Tick before expiry: still detected (D3 == 0).
        run_to(&mut sys, Time::nes(hit_at + duration - 1));
        assert_eq!(sys.peek_cpu(0x4017) & 0x08, 0, "color={color:#04x}");

        // Exact expiry tick: back to darkness (D3 == 1).
        run_to(&mut sys, Time::nes(hit_at + duration));
        assert_ne!(sys.peek_cpu(0x4017) & 0x08, 0, "color={color:#04x}");
        assert_eq!(sys.nes_zapper_state(1).unwrap().light_until, 0);

        // CPU polling loop observes D3 == 1 again after expiry.
        run_to(&mut sys, Time::nes(hit_at + duration + 512));
        assert_ne!(sys.peek_cpu(0x0000) & 0x08, 0, "color={color:#04x}");
    }
}

#[test]
fn zapper_misses_dark_and_offscreen_pixels() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);

    // 1. Dark chromatic target ($01, 110 mV <= 128 mV) and black backdrop ($0F) miss.
    for (x, y, color) in [(32, 24, 0x01_u8), (10, 10, 0x30_u8)] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        let cut = run_to_frame_cut(&mut sys);
        setup_bright_target_scene(&mut sys, color, 0x0a);
        sys.nes_push_event(
            cut,
            NesHostEvent::AttachPort {
                port: 1,
                device: NesPortDevice::Zapper,
            },
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::Zapper {
                port: 1,
                x,
                y,
                offscreen: false,
                trigger: ZapperTrigger::Released,
            },
        )
        .unwrap();
        let frame_start = advance_to_visible_frame_start(&mut sys);
        let at = pixel_tick(frame_start, x, y, NesTimingProfile::Ntsc);
        run_to(&mut sys, Time::nes(at + 1));
        assert_ne!(sys.peek_cpu(0x4017) & 0x08, 0);
    }

    // 2. Off-screen aim never detects light and immediately clears a live optical pulse.
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let cut = run_to_frame_cut(&mut sys);
    setup_bright_target_scene(&mut sys, 0x30, 0x0a);
    sys.nes_push_event(
        cut,
        NesHostEvent::AttachPort {
            port: 1,
            device: NesPortDevice::Zapper,
        },
    )
    .unwrap();
    sys.nes_push_event(
        cut,
        NesHostEvent::Zapper {
            port: 1,
            x: 32,
            y: 24,
            offscreen: false,
            trigger: ZapperTrigger::Released,
        },
    )
    .unwrap();
    let frame_start = advance_to_visible_frame_start(&mut sys);
    let hit_at = pixel_tick(frame_start, 32, 24, NesTimingProfile::Ntsc);
    run_to(&mut sys, Time::nes(hit_at + 1));
    assert_eq!(sys.peek_cpu(0x4017) & 0x08, 0);

    let clear_at = Time::nes(hit_at + 100);
    sys.nes_push_event(
        clear_at,
        NesHostEvent::Zapper {
            port: 1,
            x: 0,
            y: 0,
            offscreen: true,
            trigger: ZapperTrigger::Released,
        },
    )
    .unwrap();
    run_to(&mut sys, Time::nes(hit_at + 101));
    assert_ne!(sys.peek_cpu(0x4017) & 0x08, 0);
    assert_eq!(sys.nes_zapper_state(1).unwrap().light_until, 0);
}

#[test]
fn zapper_sees_forced_blank_backdrop_and_ignores_pal_blanking_gate() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);

    // 1. Driven white backdrop ($30) in forced blank (rendering off) inside 256x240 hits.
    {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        let cut = run_to_frame_cut(&mut sys);
        assert!(tamper(&mut sys, |m| m.ppu.palette.set(0, 0x30)));
        tamper(&mut sys, |m| m.ppu.state.mask = 0x00); // Rendering disabled (forced blank)
        sys.nes_push_event(
            cut,
            NesHostEvent::AttachPort {
                port: 1,
                device: NesPortDevice::Zapper,
            },
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::Zapper {
                port: 1,
                x: 64,
                y: 40,
                offscreen: false,
                trigger: ZapperTrigger::Released,
            },
        )
        .unwrap();
        let frame_start = advance_to_visible_frame_start(&mut sys);
        let hit_at = pixel_tick(frame_start, 64, 40, NesTimingProfile::Ntsc);
        run_to(&mut sys, Time::nes(hit_at + 1));
        assert_eq!(sys.peek_cpu(0x4017) & 0x08, 0);
    }

    // 2. PAL RP2C07 timed black border gate (line 0 and outer 2 pixels) contributes no light,
    //    while an inner PAL pixel uses 10-tick dot scaling.
    let mut sys = System::<Nes>::nes_power_on(NesConfig::pal(), &rom, INSTANCE).unwrap();
    let cut = run_to_frame_cut(&mut sys);
    assert!(tamper(&mut sys, |m| m.ppu.palette.set(0, 0x30)));
    tamper(&mut sys, |m| m.ppu.state.mask = 0x00);
    sys.nes_push_event(
        cut,
        NesHostEvent::AttachPort {
            port: 1,
            device: NesPortDevice::Zapper,
        },
    )
    .unwrap();
    sys.nes_push_event(
        cut,
        NesHostEvent::Zapper {
            port: 1,
            x: 10,
            y: 0,
            offscreen: false,
            trigger: ZapperTrigger::Released,
        },
    )
    .unwrap();
    let frame_start = advance_to_visible_frame_start(&mut sys);
    let blank_at = pixel_tick(frame_start, 10, 0, NesTimingProfile::Pal);
    run_to(&mut sys, Time::nes(blank_at + 1));
    assert_ne!(sys.peek_cpu(0x4017) & 0x08, 0);

    let reaim_at = Time::nes(blank_at + 20);
    sys.nes_push_event(
        reaim_at,
        NesHostEvent::Zapper {
            port: 1,
            x: 10,
            y: 2,
            offscreen: false,
            trigger: ZapperTrigger::Released,
        },
    )
    .unwrap();
    let pal_hit = pixel_tick(frame_start, 10, 2, NesTimingProfile::Pal);
    run_to(&mut sys, Time::nes(pal_hit + 1));
    assert_eq!(sys.peek_cpu(0x4017) & 0x08, 0);
    assert_eq!(
        sys.nes_zapper_state(1).unwrap().light_until,
        pal_hit + 26 * 341 * 10
    );
}

#[test]
fn zapper_emphasis_and_grayscale_modulate_persistence_deterministically() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let cut = run_to_frame_cut(&mut sys);
    // Color $01 (dark blue, 110 mV dark normally) with grayscale bit 0 set becomes $00 (304 mV)!
    // Add all 3 emphasis bits ($E0) -> 188 mV, shorter persistence than unattenuated $00.
    setup_bright_target_scene(&mut sys, 0x01, 0xeb); // BG + left-8 + grayscale + R/G/B emphasis
    sys.nes_push_event(
        cut,
        NesHostEvent::AttachPort {
            port: 1,
            device: NesPortDevice::Zapper,
        },
    )
    .unwrap();
    sys.nes_push_event(
        cut,
        NesHostEvent::Zapper {
            port: 1,
            x: 32,
            y: 24,
            offscreen: false,
            trigger: ZapperTrigger::Released,
        },
    )
    .unwrap();
    let frame_start = advance_to_visible_frame_start(&mut sys);
    let hit_at = pixel_tick(frame_start, 32, 24, NesTimingProfile::Ntsc);
    run_to(&mut sys, Time::nes(hit_at + 1));

    let expected_dots = u64::from(zapper_persistence_dots(zapper_luminance_mv(0x00, 0b111)));
    assert!(expected_dots > 0 && expected_dots < 19 * 341);
    assert_eq!(
        sys.nes_zapper_state(1).unwrap().light_until,
        hit_at + expected_dots * 8
    );
}

#[test]
fn zapper_trigger_half_full_rc_tail_and_strobe_independence() {
    let rom = make_zapper_rom(STROBE_AND_POLL_CODE);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let tail = zapper_trigger_release_ticks(NesTimingProfile::Ntsc);

    sys.nes_push_event(
        Time::nes(0),
        NesHostEvent::AttachPort {
            port: 1,
            device: NesPortDevice::Zapper,
        },
    )
    .unwrap();
    // Half pull at tick 200 -> D4 stays 1 across CPU reads and $4016 strobes.
    sys.nes_push_event(
        Time::nes(200),
        NesHostEvent::Zapper {
            port: 1,
            x: 0,
            y: 0,
            offscreen: true,
            trigger: ZapperTrigger::Half,
        },
    )
    .unwrap();
    run_to(&mut sys, Time::nes(5_000));
    assert_ne!(sys.peek_cpu(0x4017) & 0x10, 0);
    assert_ne!(sys.peek_cpu(0x0000) & 0x10, 0);

    // Full pull at tick 6_000 -> starts 100 ms RC release tail and disarms until Released.
    let full_at = 6_000_u64;
    sys.nes_push_event(
        Time::nes(full_at),
        NesHostEvent::Zapper {
            port: 1,
            x: 0,
            y: 0,
            offscreen: true,
            trigger: ZapperTrigger::Full,
        },
    )
    .unwrap();
    run_to(&mut sys, Time::nes(full_at + tail - 1));
    assert_ne!(sys.peek_cpu(0x4017) & 0x10, 0);
    run_to(&mut sys, Time::nes(full_at + tail));
    assert_eq!(sys.peek_cpu(0x4017) & 0x10, 0);

    // Full -> Half while disarmed must not re-assert D4.
    let half_disarmed = full_at + tail + 24;
    sys.nes_push_event(
        Time::nes(half_disarmed),
        NesHostEvent::Zapper {
            port: 1,
            x: 0,
            y: 0,
            offscreen: true,
            trigger: ZapperTrigger::Half,
        },
    )
    .unwrap();
    run_to(&mut sys, Time::nes(half_disarmed + 24));
    assert_eq!(sys.peek_cpu(0x4017) & 0x10, 0);

    // Released re-arms; direct Released -> Full asserts and starts 100 ms tail on that tick.
    let rel_at = half_disarmed + 48;
    let direct_full = rel_at + 48;
    sys.nes_push_event(
        Time::nes(rel_at),
        NesHostEvent::Zapper {
            port: 1,
            x: 0,
            y: 0,
            offscreen: true,
            trigger: ZapperTrigger::Released,
        },
    )
    .unwrap();
    sys.nes_push_event(
        Time::nes(direct_full),
        NesHostEvent::Zapper {
            port: 1,
            x: 0,
            y: 0,
            offscreen: true,
            trigger: ZapperTrigger::Full,
        },
    )
    .unwrap();
    run_to(&mut sys, Time::nes(direct_full + 1));
    assert_ne!(sys.peek_cpu(0x4017) & 0x10, 0);
    assert_eq!(
        sys.nes_zapper_state(1).unwrap().trigger_clear_at,
        direct_full + tail
    );
}

#[test]
fn zapper_port1_nes_drives_4016_and_refuses_da15() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    assert_eq!(
        sys.nes_push_event(
            Time::nes(0),
            NesHostEvent::AttachExpansion(NesExpansionDevice::Zapper),
        ),
        Err(NesHostEventError::Unsupported)
    );
    let cut = run_to_frame_cut(&mut sys);
    setup_bright_target_scene(&mut sys, 0x30, 0x0a);
    sys.nes_push_event(
        cut,
        NesHostEvent::AttachPort {
            port: 0,
            device: NesPortDevice::Zapper,
        },
    )
    .unwrap();
    sys.nes_push_event(
        cut,
        NesHostEvent::Zapper {
            port: 0,
            x: 32,
            y: 24,
            offscreen: false,
            trigger: ZapperTrigger::Half,
        },
    )
    .unwrap();
    let frame_start = advance_to_visible_frame_start(&mut sys);
    let hit_at = pixel_tick(frame_start, 32, 24, NesTimingProfile::Ntsc);
    run_to(&mut sys, Time::nes(hit_at + 1));
    // $4016: D3 == 0 (light), D4 == 1 (trigger), D0 == 0 (no pad on J1).
    assert_eq!(sys.peek_cpu(0x4016) & 0x19, 0x10);
    // $4017: untouched standard pad (no Zapper on J2).
    assert_eq!(sys.peek_cpu(0x4017) & 0x18, 0x00);
}

#[test]
fn zapper_famicom_da15_coexists_with_pad2_and_refuses_jack_zapper() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);
    for profile in [NesConsoleProfile::FamicomRf, NesConsoleProfile::AvFamicom] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::new(profile), &rom, INSTANCE).unwrap();
        assert_eq!(
            sys.nes_push_event(
                Time::nes(0),
                NesHostEvent::AttachPort {
                    port: 1,
                    device: NesPortDevice::Zapper,
                },
            ),
            Err(NesHostEventError::Unsupported)
        );
        assert_eq!(
            sys.nes_push_event(
                Time::nes(0),
                NesHostEvent::Zapper {
                    port: 0,
                    x: 10,
                    y: 10,
                    offscreen: false,
                    trigger: ZapperTrigger::Half,
                },
            ),
            Err(NesHostEventError::Unsupported)
        );
        sys.nes_push_event(
            Time::nes(0),
            NesHostEvent::AttachExpansion(NesExpansionDevice::Zapper),
        )
        .unwrap();
        sys.nes_push_event(
            Time::nes(0),
            NesHostEvent::Pad {
                port: 1,
                buttons: JoyButton::A as u8,
            },
        )
        .unwrap();
        sys.nes_push_event(
            Time::nes(0),
            NesHostEvent::Zapper {
                port: 1,
                x: 0,
                y: 0,
                offscreen: true,
                trigger: ZapperTrigger::Half,
            },
        )
        .unwrap();
        let cut = run_to_frame_cut(&mut sys);
        assert!(cut.edge > 0);
        assert_eq!(sys.nes_port_device(1), NesPortDevice::StandardPad);
        assert_eq!(sys.nes_expansion_device(), NesExpansionDevice::Zapper);
        // Set strobe high so live Pad 2 A bit appears on D0 alongside DA-15 Zapper D3/D4.
        tamper(&mut sys, |m| m.joy.out_latched = 1);
        assert_eq!(sys.peek_cpu(0x4017) & 0x19, 0x19);
    }
}

#[test]
fn zapper_hot_plug_at_frame_cut_preserves_running_game_and_state() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();

    // Advance mid-frame and write a sentinel into WRAM to prove no game restart occurs.
    run_to(&mut sys, Time::nes(5_000));
    assert!(tamper(&mut sys, |m| m.wram.set(0x0100, 0x5a)));
    assert_eq!(sys.nes_port_device(1), NesPortDevice::StandardPad);
    assert_eq!(sys.peek_cpu(0x4017) & 0x18, 0x00);

    // Queue hot-plug for the next unexecuted VBlank frame cut.
    let next_cut = sys.next_frame_cut();
    sys.nes_push_event(
        next_cut,
        NesHostEvent::AttachPort {
            port: 1,
            device: NesPortDevice::Zapper,
        },
    )
    .unwrap();

    // Stopping at the exclusive VBlank frame cut still shows the old StandardPad attachment.
    let stopped_cut = run_to_frame_cut(&mut sys);
    assert_eq!(stopped_cut, next_cut);
    assert!(sys.nes_at_frame_cut());
    assert_eq!(sys.nes_port_device(1), NesPortDevice::StandardPad);
    assert_eq!(sys.peek_cpu(0x4017) & 0x18, 0x00);
    let cut_snapshot = save_file(&sys);

    // Resume by 1 tick: Phase 0 consumes the queued hot-plug before PPU/CPU effects.
    let m2_before = sys.m2_cycle();
    run_to(&mut sys, Time::nes(stopped_cut.edge + 1));
    assert_eq!(sys.nes_port_device(1), NesPortDevice::Zapper);
    assert_eq!(sys.peek_cpu(0x4017) & 0x18, 0x08); // Dark Zapper D3 == 1, D4 == 0
    assert_eq!(sys.peek_cpu(0x0100), 0x5a); // WRAM preserved (no restart)
    assert!(sys.m2_cycle() >= m2_before);

    // Restoring the frame-cut snapshot and resuming reproduces the exact hot-plug transition.
    let mut restored = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let mut tools = restored.nes_file_tools().unwrap();
    restored.nes_load_file(&cut_snapshot, &mut tools).unwrap();
    assert_eq!(restored.nes_port_device(1), NesPortDevice::StandardPad);
    run_to(&mut restored, Time::nes(stopped_cut.edge + 1));
    assert_eq!(restored.nes_port_device(1), NesPortDevice::Zapper);
    assert_eq!(save_file(&restored), save_file(&sys));

    // Hot-unplug back to StandardPad at the next frame cut removes Zapper drive.
    let unplug_cut = sys.next_frame_cut();
    sys.nes_push_event(
        unplug_cut,
        NesHostEvent::AttachPort {
            port: 1,
            device: NesPortDevice::StandardPad,
        },
    )
    .unwrap();
    assert_eq!(run_to_frame_cut(&mut sys), unplug_cut);
    assert_eq!(sys.nes_port_device(1), NesPortDevice::Zapper);
    run_to(&mut sys, Time::nes(unplug_cut.edge + 1));
    assert_eq!(sys.nes_port_device(1), NesPortDevice::StandardPad);
    assert_eq!(sys.peek_cpu(0x4017) & 0x18, 0x00);
    assert_eq!(sys.peek_cpu(0x0100), 0x5a);
}

#[test]
fn zapper_savestate_round_trip_and_determinism_mid_pulse_and_trigger_tail() {
    let rom = make_zapper_rom(POLL_PORTS_CODE);
    let build = || System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();

    let mut straight = build();
    let mut split = build();
    for sys in [&mut straight, &mut split] {
        let cut = run_to_frame_cut(sys);
        setup_bright_target_scene(sys, 0x30, 0x0a);
        sys.nes_push_event(
            cut,
            NesHostEvent::AttachPort {
                port: 1,
                device: NesPortDevice::Zapper,
            },
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::Zapper {
                port: 1,
                x: 32,
                y: 24,
                offscreen: false,
                trigger: ZapperTrigger::Full,
            },
        )
        .unwrap();
    }

    let frame_start = advance_to_visible_frame_start(&mut straight);
    let split_frame_start = advance_to_visible_frame_start(&mut split);
    assert_eq!(frame_start, split_frame_start);

    let hit_at = pixel_tick(frame_start, 32, 24, NesTimingProfile::Ntsc);
    let mid_cut = Time::nes(hit_at + 10_000);
    let end = Time::nes(hit_at + 26 * 341 * 8 + 5_000);

    run_to(&mut straight, end);
    run_to(&mut split, mid_cut);
    assert_eq!(split.peek_cpu(0x4017) & 0x18, 0x10); // Light detected (D3=0) + RC tail (D4=1)

    // Portable File round-trip mid-pulse and mid-trigger-tail.
    let file_bytes = save_file(&split);
    let mut from_file = build();
    let mut tools = from_file.nes_file_tools().unwrap();
    from_file.nes_load_file(&file_bytes, &mut tools).unwrap();
    assert_eq!(from_file.cut(), mid_cut);
    assert_eq!(from_file.nes_zapper_state(1), split.nes_zapper_state(1));
    run_to(&mut from_file, end);
    assert_eq!(save_file(&from_file), save_file(&straight));

    // Positional round-trip mid-pulse and mid-trigger-tail.
    let mut scratch = split.state_scratch();
    let mut pos_bytes = vec![0u8; split.nes_positional_len()];
    split.nes_encode(&mut pos_bytes, &mut scratch).unwrap();
    let mut from_pos = build();
    from_pos.nes_decode(&pos_bytes, &mut scratch).unwrap();
    run_to(&mut from_pos, end);
    assert_eq!(save_file(&from_pos), save_file(&straight));

    // Tampered expired optical deadline in a File snapshot must be rejected atomically.
    let mut tampered = split;
    tamper(&mut tampered, |m| {
        m.joy.zappers[1].light_until = mid_cut.edge;
    });
    let bad_file = save_file(&tampered);
    let mut guard = build();
    let before = save_file(&guard);
    let mut guard_tools = guard.nes_file_tools().unwrap();
    assert!(guard.nes_load_file(&bad_file, &mut guard_tools).is_err());
    assert_eq!(save_file(&guard), before);
}

#[test]
fn zapper_hot_plug_while_oe_low_preserves_sampled_byte_and_skips_spurious_shift() {
    let profile = NesConsoleProfile::Nes001;
    let mut joy = JoyPortsState::cold();
    let mut dma = DmaArbiter::cold();

    // Load Port 2 standard pad with A pressed (bit 0 = 1) and enter an active /OE2 pulse.
    joy.set_pad(1, JoyButton::A as u8);
    joy.write_4016(1);
    joy.commit_out_on_put(profile);
    joy.write_4016(0);
    joy.commit_out_on_put(profile);
    assert_eq!(sample_joy_port_no_shift(&mut joy, 1, profile, 0x40), 0x41);
    dma.finish_cycle_oe(&mut joy, profile, 0x02);
    assert_eq!(dma.state.oe_active, 0x02);

    // Hot-plug Zapper onto Port 2 while /OE2 is still low: held pad sample (D0=1, D3=0)
    // must persist through the pulse until /OE2 releases.
    joy.attach_port(1, NesPortDevice::Zapper, dma.state.oe_active, profile);
    assert_eq!(joy.oe_hold_mask, 0x02);
    assert_eq!(sample_joy_port_no_shift(&mut joy, 1, profile, 0x40), 0x41);
    dma.finish_cycle_oe(&mut joy, profile, 0x02);
    assert_eq!(joy.oe_hold_mask, 0x02);

    // Releasing /OE2 clears the hold latch and exposes the newly attached dark Zapper (D3=1).
    dma.finish_cycle_oe(&mut joy, profile, 0x00);
    assert_eq!(joy.oe_hold_mask, 0x00);
    assert_eq!(sample_joy_port_no_shift(&mut joy, 1, profile, 0x40), 0x48);
    dma.finish_cycle_oe(&mut joy, profile, 0x02);

    // Hot-plug StandardPad back onto Port 2 while /OE2 is low: dark Zapper byte (D3=1)
    // stays held through the pulse, and releasing /OE2 must NOT shift the fresh pad.
    joy.attach_port(1, NesPortDevice::StandardPad, dma.state.oe_active, profile);
    assert_eq!(joy.oe_hold_mask, 0x02);
    assert_eq!(sample_joy_port_no_shift(&mut joy, 1, profile, 0x40), 0x48);
    dma.finish_cycle_oe(&mut joy, profile, 0x00);
    assert_eq!(joy.oe_hold_mask, 0x00);
    assert_eq!(joy.shifts_done[1], 0);
    assert_eq!(sample_joy_port_no_shift(&mut joy, 1, profile, 0x40), 0x40);
}
