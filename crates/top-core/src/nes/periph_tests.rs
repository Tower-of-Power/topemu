// SPDX-License-Identifier: MPL-2.0
//! Authored NES/Famicom peripheral integration tests (`#851`, `S-NES-IO` notes 1, 4–11):
//! Four Score, Hori 4 Players Adapter, Arkanoid Vaus (NES jack & DA-15), Power Pad
//! (Side A & Side B), Family Trainer (Side A & Side B), RF Famicom microphone,
//! passive SNES Mouse adapter (J1/J2 D0 & DA-15 D1), connector matrix & Family BASIC
//! DA-15 exclusion, `/OE`-low hot-plug preservation, DPCM DMA interaction, and
//! File/Positional/Core1Snapshot savestate round-trips.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_time::{NesTimingProfile, Time};

use super::{
    Core1Snapshot, DmaArbiter, FourScoreState, JoyButton, JoyPortsState, MicInputMode,
    MultitapMode, Nes, NesConfig, NesConsoleProfile, NesExpansionDevice, NesFrameWorkspace,
    NesHostEvent, NesHostEventError, NesPortDevice, ScriptedDmcEvent, ScriptedDmcRequester,
    VAUS_MAX_POS, VAUS_MIN_POS, dma::sample_joy_port_no_shift, four_score_turbo_half_period_ticks,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// Infinite JMP loop for register/port-driven tests.
const IDLE_CODE: &[u8] = &[0x4c, 0x00, 0xc0];

fn make_rom(code: &[u8]) -> Vec<u8> {
    let mut prg = vec![0xea_u8; 16_384];
    prg[..code.len()].copy_from_slice(code);
    for vec_addr in [0xfffa_u16, 0xfffc, 0xfffe] {
        let off = usize::from(vec_addr - 0xc000);
        prg[off..off + 2].copy_from_slice(&0xc000_u16.to_le_bytes());
    }
    let chr = vec![0u8; 8_192];
    let mut image = Vec::with_capacity(16 + prg.len() + chr.len());
    let mut header = [0u8; 16];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 1;
    header[5] = 1;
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

fn save_file(sys: &System<Nes>) -> Vec<u8> {
    let mut tools = sys.nes_file_tools().unwrap();
    let mut bytes = vec![0u8; tools.size_bound()];
    let written = sys.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(written);
    bytes
}

#[test]
fn four_score_4p_serial_and_atomic_attach_detach() {
    let rom = make_rom(IDLE_CODE);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let cut = run_to_frame_cut(&mut sys);

    // Attaching Four Score on port 0 atomically occupies J1+J2 at the frame cut.
    sys.nes_push_event(
        cut,
        NesHostEvent::AttachPort {
            port: 0,
            device: NesPortDevice::FourScore,
        },
    )
    .unwrap();
    for (socket, buttons) in [(0, 0x05u8), (1, 0x0a), (2, 0x50), (3, 0xa0)] {
        sys.nes_push_event(cut, NesHostEvent::FourScorePad { socket, buttons })
            .unwrap();
    }

    // Before consuming cut, old standard pads are still attached.
    assert_eq!(sys.nes_port_device(0), NesPortDevice::StandardPad);
    assert_eq!(sys.nes_port_device(1), NesPortDevice::StandardPad);
    let devices = ([NesPortDevice::FourScore; 2], NesExpansionDevice::Unplugged);
    assert_eq!(sys.nes_effective_devices(), devices);

    let cut2 = run_to_frame_cut(&mut sys);
    assert_eq!(sys.nes_port_device(0), NesPortDevice::FourScore);
    assert_eq!(sys.nes_port_device(1), NesPortDevice::FourScore);
    assert_eq!(sys.nes_four_score_state().unwrap().turbo_origin, cut.edge);

    // Verify 4P serial reports directly via JoyPortsState at cut2.
    let profile = NesConsoleProfile::Nes001;
    let mut joy = sys.machine().joy;
    joy.write_4016(1);
    joy.commit_out_on_put(profile);
    joy.write_4016(0);
    joy.commit_out_on_put(profile);
    let mut lane0 = [0u8; 25];
    let mut lane1 = [0u8; 25];
    for i in 0..25usize {
        lane0[i] = joy.read_port_at(0, profile, 0x40, cut2.edge, 1) & 1;
        lane1[i] = joy.read_port_at(1, profile, 0x40, cut2.edge, 1) & 1;
    }
    assert_eq!(&lane0[16..24], &[0, 0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(&lane1[16..24], &[0, 0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(lane0[24], 1);
    assert_eq!(lane1[24], 1);

    // Detaching port 0 atomically clears Four Score from both J1 and J2.
    sys.nes_push_event(
        cut2,
        NesHostEvent::AttachPort {
            port: 0,
            device: NesPortDevice::StandardPad,
        },
    )
    .unwrap();
    let _ = run_to_frame_cut(&mut sys);
    assert_eq!(sys.nes_port_device(0), NesPortDevice::StandardPad);
    assert_eq!(sys.nes_port_device(1), NesPortDevice::Unplugged);
    assert!(sys.nes_four_score_state().is_none());
}

#[test]
fn four_score_2p_turbo_cadence_and_savestate_round_trip() {
    let rom = make_rom(IDLE_CODE);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let cut = run_to_frame_cut(&mut sys);
    sys.nes_push_event(
        cut,
        NesHostEvent::AttachPort {
            port: 0,
            device: NesPortDevice::FourScore,
        },
    )
    .unwrap();
    let cut2 = run_to_frame_cut(&mut sys);
    sys.nes_push_event(
        cut2,
        NesHostEvent::FourScoreConfig {
            mode: MultitapMode::TwoPlayer,
            turbo_a: true,
            turbo_b: false,
        },
    )
    .unwrap();
    let half = four_score_turbo_half_period_ticks(NesTimingProfile::Ntsc);
    let _ = run_to_frame_cut(&mut sys);
    let fs = sys.nes_four_score_state().unwrap();
    assert_eq!(fs.pending_mode, MultitapMode::TwoPlayer);
    assert!(fs.turbo_suppressed(cut.edge + half, NesTimingProfile::Ntsc));

    let file_bytes = save_file(&sys);
    let mut restored = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let mut tools = restored.nes_file_tools().unwrap();
    restored.nes_load_file(&file_bytes, &mut tools).unwrap();
    assert_eq!(restored.nes_four_score_state(), sys.nes_four_score_state());
}

#[test]
fn hori_4_players_on_famicom_and_av_famicom_keeps_console_d0_independent() {
    let rom = make_rom(IDLE_CODE);
    for profile in [NesConsoleProfile::FamicomRf, NesConsoleProfile::AvFamicom] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::new(profile), &rom, INSTANCE).unwrap();
        let cut = run_to_frame_cut(&mut sys);
        sys.nes_push_event(
            cut,
            NesHostEvent::AttachExpansion(NesExpansionDevice::Hori4Players),
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::Pad {
                port: 0,
                buttons: 0x01,
            },
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::Pad {
                port: 1,
                buttons: 0x02,
            },
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::HoriPad {
                socket: 0,
                buttons: 0x81,
            },
        )
        .unwrap();
        sys.nes_push_event(
            cut,
            NesHostEvent::HoriPad {
                socket: 2,
                buttons: 0x04,
            },
        )
        .unwrap();
        let _ = run_to_frame_cut(&mut sys);
        assert_eq!(sys.nes_expansion_device(), NesExpansionDevice::Hori4Players);

        let mut joy = sys.machine().joy;
        joy.write_4016(1);
        joy.commit_out_on_put(profile);
        joy.write_4016(0);
        joy.commit_out_on_put(profile);
        let mut d0 = [0u8; 25];
        let mut d1_p0 = [0u8; 25];
        let mut d1_p1 = [0u8; 25];
        for i in 0..25usize {
            let b0 = joy.read_port(0, profile, 0x40);
            let b1 = joy.read_port(1, profile, 0x40);
            d0[i] = b0 & 0x01;
            d1_p0[i] = (b0 >> 1) & 0x01;
            d1_p1[i] = (b1 >> 1) & 0x01;
        }
        // Console D0 pad 1 reads A=1, rest 0, then trailing 1s after 8 bits.
        assert_eq!(d0[0], 1);
        assert_eq!(d0[1], 0);
        assert_eq!(d0[8], 1);
        // Hori $4016 D1: socket 1 (0x81), socket 3 (0x04), signature 00100000, then 1.
        assert_eq!(d1_p0[0], 1);
        assert_eq!(d1_p0[7], 1);
        assert_eq!(d1_p0[10], 1);
        assert_eq!(&d1_p0[16..24], &[0, 0, 1, 0, 0, 0, 0, 0]);
        assert_eq!(d1_p0[24], 1);
        // Hori $4017 D1 signature 00010000.
        assert_eq!(&d1_p1[16..24], &[0, 0, 0, 1, 0, 0, 0, 0]);
    }
}

#[test]
fn vaus_nes_jack_and_famicom_da15_shift_while_out0_high_and_av_coexistence() {
    // 1. NES jack J2: D3 fire parallel, D4 serial position shifted even while OUT0 high.
    let nes = NesConsoleProfile::Nes001;
    let mut joy = JoyPortsState::cold();
    joy.attach_port(1, NesPortDevice::Vaus, 0, nes);
    joy.set_vaus(1, 0x62, true);
    joy.write_4016(1);
    joy.commit_out_on_put(nes);
    joy.write_4016(0);
    joy.commit_out_on_put(nes);

    // Read 2 bits while OUT0 low, raise OUT0 high, read 2 more bits (MUST still shift!).
    let expected = !0x62u8;
    let mut bits = 0u8;
    for i in 0..8usize {
        if i == 2 {
            joy.write_4016(1);
            joy.commit_out_on_put(nes);
        }
        let b = joy.read_port(1, nes, 0x40);
        assert_eq!(b & 0x08, 0x08, "fire D3 stays parallel high");
        bits = (bits << 1) | ((b >> 4) & 1);
    }
    assert_eq!(bits, expected);
    // Clamping checks at endpoints.
    joy.set_vaus(1, 0x00, false);
    assert_eq!(joy.vaus[1].position, VAUS_MIN_POS);
    joy.set_vaus(1, 0xff, false);
    assert_eq!(joy.vaus[1].position, VAUS_MAX_POS);

    // 2. AV Famicom DA-15 Vaus coexists with Port 2 StandardPad on D0,
    // and reading $4016 D1 (fire) does NOT shift $4017 D1 (position).
    let av = NesConsoleProfile::AvFamicom;
    let mut av_joy = JoyPortsState::cold();
    av_joy.attach_expansion(NesExpansionDevice::Vaus, 0, av);
    av_joy.set_pad(1, JoyButton::A as u8 | JoyButton::Start as u8);
    av_joy.set_vaus(1, 0xc0, true);
    av_joy.write_4016(1);
    av_joy.commit_out_on_put(av);
    av_joy.write_4016(0);
    av_joy.commit_out_on_put(av);

    // Multiple reads of $4016 see fire on D1 without shifting Vaus serial position on $4017 D1.
    for _ in 0..4 {
        assert_eq!(av_joy.read_port(0, av, 0x40) & 0x02, 0x02);
    }
    assert_eq!(av_joy.vaus[1].shifts_done, 0);

    let mut pos_bits = 0u8;
    let mut pad2_bits = 0u8;
    for i in 0..8usize {
        let b = av_joy.read_port(1, av, 0x40);
        pad2_bits |= (b & 0x01) << i;
        pos_bits = (pos_bits << 1) | ((b >> 1) & 1);
    }
    assert_eq!(pad2_bits, JoyButton::A as u8 | JoyButton::Start as u8);
    assert_eq!(pos_bits, !0xc0u8);
}

#[test]
fn power_pad_and_family_trainer_end_to_end_tables_and_out_hold() {
    // Power Pad Side B on NES J2: OUT0 high holds pair 1 (D3=pos2, D4=pos4).
    let nes = NesConsoleProfile::Nes001;
    let mut joy = JoyPortsState::cold();
    joy.attach_port(1, NesPortDevice::PowerPadSideB, 0, nes);
    joy.set_power_pad(1, (1 << 1) | (1 << 3) | (1 << 11)); // positions 2, 4, 12
    joy.write_4016(1);
    joy.commit_out_on_put(nes);
    // Repeated reads while OUT0 high stay at pair 1 (both D3 and D4 == 1) and do not advance.
    assert_eq!(joy.read_port(1, nes, 0x40) & 0x18, 0x18);
    assert_eq!(joy.read_port(1, nes, 0x40) & 0x18, 0x18);
    assert_eq!(joy.power_pads[1].shifts_done, 0);

    joy.write_4016(0);
    joy.commit_out_on_put(nes);
    let mut d3 = [0u8; 9];
    let mut d4 = [0u8; 9];
    for i in 0..9usize {
        let b = joy.read_port(1, nes, 0x40);
        d3[i] = (b >> 3) & 1;
        d4[i] = (b >> 4) & 1;
    }
    // Pos 2 -> D3 read 1 (idx 0); Pos 4 -> D4 read 1 (idx 0); Pos 12 -> D4 read 3 (idx 2).
    assert_eq!(d3, [1, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(d4, [1, 0, 1, 0, 1, 1, 1, 1, 1]);

    // Family Trainer Side A on Famicom DA-15: immediate parallel columns, $1E when idle.
    let fc = NesConsoleProfile::FamicomRf;
    let mut fc_joy = JoyPortsState::cold();
    fc_joy.attach_expansion(NesExpansionDevice::FamilyTrainerSideA, 0, fc);
    // Press position 4 (top row, col 3 -> Side A D4) and position 9 (bottom row, col 0 -> Side A D1).
    fc_joy.set_family_trainer((1 << 3) | (1 << 8));
    // No row selected (OUT = 0b111) -> $1E.
    fc_joy.write_4016(0x07);
    fc_joy.commit_out_on_put(fc);
    assert_eq!(fc_joy.read_port(1, fc, 0x40) & 0x1e, 0x1e);
    // Top row selected (OUT2 = 0 -> 0b011): pos 4 pulls D4 (0x10) low -> $0E.
    fc_joy.write_4016(0x03);
    fc_joy.commit_out_on_put(fc);
    assert_eq!(fc_joy.read_port(1, fc, 0x40) & 0x1e, 0x0e);
    // Repeated read does not shift.
    assert_eq!(fc_joy.read_port(1, fc, 0x40) & 0x1e, 0x0e);
    // Top + bottom rows selected (OUT2=0, OUT0=0 -> 0b010): D4 & D1 low -> $0C.
    fc_joy.write_4016(0x02);
    fc_joy.commit_out_on_put(fc);
    assert_eq!(fc_joy.read_port(1, fc, 0x40) & 0x1e, 0x0c);
}

#[test]
fn rf_famicom_microphone_cadence_direct_level_pad2_mask_and_non_rf_refusal() {
    let rom = make_rom(IDLE_CODE);
    let mut rf =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::FamicomRf), &rom, INSTANCE)
            .unwrap();
    let cut0 = run_to_frame_cut(&mut rf);

    // Push-to-talk held: pulses high on frame_ordinal % 3 == 0, low on 1 and 2.
    rf.nes_push_event(cut0, NesHostEvent::Microphone(true))
        .unwrap();
    for _ in 0..6 {
        let _ = run_to_frame_cut(&mut rf);
        let frame = rf.machine().ppu.state.frame_count;
        let expected_d2 = if frame % 3 == 0 { 0x04 } else { 0x00 };
        assert_eq!(
            rf.peek_cpu(0x4016) & 0x04,
            expected_d2,
            "RF PTT frame={frame}"
        );
    }

    // Direct recorded threshold level stays high on every frame regardless of frame % 3.
    let cut_dir = rf.cut();
    rf.nes_push_event(cut_dir, NesHostEvent::MicrophoneLevel(true))
        .unwrap();
    for _ in 0..4 {
        let _ = run_to_frame_cut(&mut rf);
        assert_eq!(rf.nes_mic_mode(), MicInputMode::DirectHigh);
        assert_eq!(rf.peek_cpu(0x4016) & 0x04, 0x04);
    }

    // RF Famicom pad 2 omits Select (0x04) and Start (0x08).
    let mut rf_joy = JoyPortsState::cold();
    rf_joy.set_pad(1, 0xff);
    rf_joy.write_4016(1);
    rf_joy.commit_out_on_put(NesConsoleProfile::FamicomRf);
    rf_joy.write_4016(0);
    rf_joy.commit_out_on_put(NesConsoleProfile::FamicomRf);
    let mut pad2 = 0u8;
    for i in 0..8usize {
        pad2 |= (rf_joy.read_port(1, NesConsoleProfile::FamicomRf, 0x40) & 1) << i;
    }
    assert_eq!(pad2, !(JoyButton::Select as u8 | JoyButton::Start as u8));

    // Stock non-RF profiles refuse microphone events.
    for profile in [
        NesConsoleProfile::Nes001,
        NesConsoleProfile::Nes101,
        NesConsoleProfile::AvFamicom,
        NesConsoleProfile::PalNes,
        NesConsoleProfile::Dendy,
    ] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::new(profile), &rom, INSTANCE).unwrap();
        let cut = sys.cut();
        assert_eq!(
            sys.nes_push_event(cut, NesHostEvent::Microphone(true)),
            Err(NesHostEventError::Unsupported)
        );
        assert_eq!(
            sys.nes_push_event(cut, NesHostEvent::MicrophoneLevel(true)),
            Err(NesHostEventError::Unsupported)
        );
    }
}

#[test]
fn snes_mouse_jack_d0_and_da15_d1_sensitivity_tables_and_saturation() {
    // 1. NES jack J1 D0.
    let nes = NesConsoleProfile::Nes001;
    let mut joy = JoyPortsState::cold();
    joy.attach_port(0, NesPortDevice::SnesMouse, 0, nes);
    // Raise OUT0 high and clock twice to select sensitivity 2 (line stays 0).
    joy.write_4016(1);
    joy.commit_out_on_put(nes);
    assert_eq!(joy.read_port(0, nes, 0x40) & 1, 0);
    assert_eq!(joy.read_port(0, nes, 0x40) & 1, 0);
    assert_eq!(joy.mice[0].sensitivity, 2);

    // Accumulate dx=+6 (sens 2 -> 24), dy=-7 (sens 2 -> 28, up=1), left button (bit 0).
    joy.set_mouse(0, 6, -7, 0x01);
    joy.write_4016(0);
    joy.commit_out_on_put(nes);
    let mut word = 0u32;
    for _ in 0..32 {
        word = (word << 1) | u32::from(joy.read_port(0, nes, 0x40) & 1);
    }
    assert_eq!(word.to_be_bytes(), [0x00, 0b0110_0001, 0x9c, 24]);
    assert_eq!(joy.read_port(0, nes, 0x40) & 1, 1);

    // 2. Famicom DA-15 D1 on /OE2 (`SnesMousePort2`) coexisting with console pad 2 D0.
    let fc = NesConsoleProfile::FamicomRf;
    let mut fc_joy = JoyPortsState::cold();
    fc_joy.attach_expansion(NesExpansionDevice::SnesMousePort2, 0, fc);
    fc_joy.set_pad(1, JoyButton::A as u8);
    fc_joy.set_mouse(2, 127, 127, 0x02);
    fc_joy.set_mouse(2, 50, 50, 0x02); // saturates at 127 in sensitivity 0
    fc_joy.write_4016(1);
    fc_joy.commit_out_on_put(fc);
    fc_joy.write_4016(0);
    fc_joy.commit_out_on_put(fc);
    let mut fc_word = 0u32;
    for i in 0..32usize {
        let b = fc_joy.read_port(1, fc, 0x40);
        if i == 0 {
            assert_eq!(b & 0x01, 1, "console pad 2 D0 stays readable");
        }
        fc_word = (fc_word << 1) | u32::from((b >> 1) & 1);
    }
    assert_eq!(fc_word.to_be_bytes(), [0x00, 0b1000_0001, 127, 127]);
}

#[test]
fn connector_matrix_and_family_basic_da15_exclusion_enforced() {
    let rom = make_rom(IDLE_CODE);

    // FamicomRf refuses all non-StandardPad port devices on J1/J2.
    let mut rf =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::FamicomRf), &rom, INSTANCE)
            .unwrap();
    let rf_cut = rf.cut();
    for dev in [
        NesPortDevice::Unplugged,
        NesPortDevice::Zapper,
        NesPortDevice::FourScore,
        NesPortDevice::Vaus,
        NesPortDevice::PowerPadSideB,
        NesPortDevice::PowerPadSideA,
        NesPortDevice::SnesMouse,
    ] {
        assert_eq!(
            rf.nes_push_event(
                rf_cut,
                NesHostEvent::AttachPort {
                    port: 0,
                    device: dev
                }
            ),
            Err(NesHostEventError::Unsupported)
        );
    }

    // AvFamicom allows FourScore and SnesMouse on J1/J2, refuses Zapper/Vaus/PowerPad on J1/J2.
    let mut av =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::AvFamicom), &rom, INSTANCE)
            .unwrap();
    let av_cut = av.cut();
    for refused in [
        NesPortDevice::Zapper,
        NesPortDevice::Vaus,
        NesPortDevice::PowerPadSideB,
        NesPortDevice::PowerPadSideA,
    ] {
        assert_eq!(
            av.nes_push_event(
                av_cut,
                NesHostEvent::AttachPort {
                    port: 1,
                    device: refused
                }
            ),
            Err(NesHostEventError::Unsupported)
        );
    }
    av.nes_push_event(
        av_cut,
        NesHostEvent::AttachPort {
            port: 1,
            device: NesPortDevice::SnesMouse,
        },
    )
    .unwrap();

    // Nes001 refuses all non-Unplugged DA-15 expansion devices.
    let mut nes = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let nes_cut = nes.cut();
    for exp in [
        NesExpansionDevice::Zapper,
        NesExpansionDevice::Hori4Players,
        NesExpansionDevice::Vaus,
        NesExpansionDevice::FamilyTrainerSideB,
        NesExpansionDevice::FamilyTrainerSideA,
        NesExpansionDevice::SnesMousePort1,
        NesExpansionDevice::SnesMousePort2,
    ] {
        assert_eq!(
            nes.nes_push_event(nes_cut, NesHostEvent::AttachExpansion(exp)),
            Err(NesHostEventError::Unsupported)
        );
    }

    // Family BASIC keyboard reserves DA-15 on FamicomRf and refuses all DA-15 peripherals.
    let mut fb_cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    fb_cfg.family_basic = true;
    let mut fb = System::<Nes>::nes_power_on(fb_cfg, &rom, INSTANCE).unwrap();
    let fb_cut = fb.cut();
    for exp in [
        NesExpansionDevice::Zapper,
        NesExpansionDevice::Hori4Players,
        NesExpansionDevice::Vaus,
        NesExpansionDevice::FamilyTrainerSideB,
        NesExpansionDevice::FamilyTrainerSideA,
        NesExpansionDevice::SnesMousePort1,
        NesExpansionDevice::SnesMousePort2,
    ] {
        assert_eq!(
            fb.nes_push_event(fb_cut, NesHostEvent::AttachExpansion(exp)),
            Err(NesHostEventError::Unsupported)
        );
    }
}

#[test]
fn hot_plug_while_oe_low_preserves_sampled_byte_for_four_score_and_expansion() {
    // 1. Atomic Four Score hot-plug while /OE1 is low preserves old StandardPad byte on J1
    //    and skips any spurious Four Score shift on release.
    let nes = NesConsoleProfile::Nes001;
    let mut joy = JoyPortsState::cold();
    let mut dma = DmaArbiter::cold();
    joy.set_pad(0, JoyButton::A as u8);
    joy.write_4016(1);
    joy.commit_out_on_put(nes);
    joy.write_4016(0);
    joy.commit_out_on_put(nes);
    assert_eq!(sample_joy_port_no_shift(&mut joy, 0, nes, 0x40), 0x41);
    dma.finish_cycle_oe(&mut joy, nes, 0x01);

    joy.attach_port_at(
        0,
        NesPortDevice::FourScore,
        dma.state.oe_active,
        nes,
        500,
        0,
    );
    assert_eq!(joy.oe_hold_mask, 0x01);
    assert_eq!(sample_joy_port_no_shift(&mut joy, 0, nes, 0x40), 0x41);
    // Release /OE1 -> hold clears without advancing Four Score pos[0].
    dma.finish_cycle_oe(&mut joy, nes, 0x00);
    assert_eq!(joy.oe_hold_mask, 0x00);
    assert_eq!(joy.four_score.pos, [0, 0]);
    assert_eq!(joy.four_score.turbo_origin, 500);

    // 2. Famicom DA-15 Family Trainer -> Hori hot-plug while /OE2 low preserves $1E byte.
    let av = NesConsoleProfile::AvFamicom;
    let mut av_joy = JoyPortsState::cold();
    let mut av_dma = DmaArbiter::cold();
    av_joy.attach_expansion(NesExpansionDevice::FamilyTrainerSideB, 0, av);
    av_joy.write_4016(0x07);
    av_joy.commit_out_on_put(av);
    assert_eq!(sample_joy_port_no_shift(&mut av_joy, 1, av, 0x40), 0x5e);
    av_dma.finish_cycle_oe(&mut av_joy, av, 0x02);

    av_joy.attach_expansion(NesExpansionDevice::Hori4Players, av_dma.state.oe_active, av);
    assert_eq!(av_joy.oe_hold_mask, 0x02);
    assert_eq!(sample_joy_port_no_shift(&mut av_joy, 1, av, 0x40), 0x5e);
    av_dma.finish_cycle_oe(&mut av_joy, av, 0x00);
    assert_eq!(av_joy.oe_hold_mask, 0x00);
    assert_eq!(av_joy.hori.pos, [0, 0]);
}

#[test]
fn dpcm_dma_oe_interaction_shifts_serial_and_mouse_sensitivity_but_not_parallel_sensors() {
    // 1. Power Pad on Nes001: colliding DMC DMA splits /OE2 into two pulses, advancing BOTH lanes.
    let pp_code: &[u8] = &[
        0xa9, 0x01, // LDA #$01
        0x8d, 0x16, 0x40, // STA $4016
        0xa9, 0x00, // LDA #$00
        0x8d, 0x16, 0x40, // STA $4016
        0xad, 0x17, 0x40, // LDA $4017 (DMA collides here)
        0x85, 0x00, // STA $00
        0xad, 0x17, 0x40, // LDA $4017 (second read)
        0x85, 0x01, // STA $01
        0x4c, 0x13, 0xc0, // JMP $C013
    ];
    let pp_rom = make_rom(pp_code);
    let mut base = System::<Nes>::nes_power_on(NesConfig::ntsc(), &pp_rom, INSTANCE).unwrap();
    let mut with_dmc = System::<Nes>::nes_power_on(NesConfig::ntsc(), &pp_rom, INSTANCE).unwrap();
    for sys in [&mut base, &mut with_dmc] {
        tamper(sys, |m| {
            m.joy.attach_port(
                1,
                NesPortDevice::PowerPadSideB,
                0,
                NesConsoleProfile::Nes001,
            );
        });
        tamper(sys, |m| {
            m.joy
                .set_power_pad(1, (1 << 1) | (1 << 0) | (1 << 3) | (1 << 2));
        });
    }
    // Schedule a DMC reload to hit right on the first LDA $4017 read (m2_cycle 22).
    with_dmc.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(22, 0xc000),
    ]));
    run_to(&mut base, Time::nes(24 * 60));
    run_to(&mut with_dmc, Time::nes(24 * 60));
    assert_eq!(base.machine().joy.power_pads[1].shifts_done, 2);
    assert_eq!(with_dmc.machine().joy.power_pads[1].shifts_done, 3);

    // 2. SNES Mouse with OUT0 high: colliding DMC DMA extra /OE1 advances sensitivity an extra step.
    let mouse_code: &[u8] = &[
        0xa9, 0x01, // LDA #$01
        0x8d, 0x16, 0x40, // STA $4016 (OUT0 stays high)
        0xad, 0x16, 0x40, // LDA $4016 (m2_cycle 16: 1 clock normally, 2 with colliding DMA)
        0x85, 0x00, // STA $00
        0x4c, 0x0a, 0xc0, // JMP $C00A
    ];
    let mouse_rom = make_rom(mouse_code);
    let mut m_base = System::<Nes>::nes_power_on(NesConfig::ntsc(), &mouse_rom, INSTANCE).unwrap();
    let mut m_dmc = System::<Nes>::nes_power_on(NesConfig::ntsc(), &mouse_rom, INSTANCE).unwrap();
    for sys in [&mut m_base, &mut m_dmc] {
        tamper(sys, |m| {
            m.joy
                .attach_port(0, NesPortDevice::SnesMouse, 0, NesConsoleProfile::Nes001);
        });
    }
    m_dmc.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(16, 0xc000),
    ]));
    run_to(&mut m_base, Time::nes(24 * 40));
    run_to(&mut m_dmc, Time::nes(24 * 40));
    assert_eq!(m_base.machine().joy.mice[0].sensitivity, 1);
    assert_eq!(m_dmc.machine().joy.mice[0].sensitivity, 2);

    // 3. Family Trainer parallel columns have no read-triggered shift even under repeated DMA reads.
    let ft_code: &[u8] = &[
        0xa9, 0x03, // LDA #$03 (OUT2=0 selects top row)
        0x8d, 0x16, 0x40, // STA $4016
        0xad, 0x17, 0x40, // LDA $4017 (m2_cycle 16)
        0x85, 0x00, // STA $00
        0xad, 0x17, 0x40, // LDA $4017
        0x85, 0x01, // STA $01
        0x4c, 0x0f, 0xc0, // JMP $C00F
    ];
    let ft_rom = make_rom(ft_code);
    let mut ft = System::<Nes>::nes_power_on(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &ft_rom,
        INSTANCE,
    )
    .unwrap();
    tamper(&mut ft, |m| {
        m.joy.attach_expansion(
            NesExpansionDevice::FamilyTrainerSideB,
            0,
            NesConsoleProfile::FamicomRf,
        );
    });
    tamper(&mut ft, |m| m.joy.set_family_trainer(1 << 0)); // pos 1 -> D4 low -> $0E
    ft.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(16, 0xc000),
    ]));
    run_to(&mut ft, Time::nes(24 * 50));
    assert_eq!(ft.peek_cpu(0x0000) & 0x1e, 0x0e);
    assert_eq!(ft.peek_cpu(0x0001) & 0x1e, 0x0e);
}

#[test]
fn nes_peripherals_file_and_positional_savestate_round_trip() {
    let rom = make_rom(IDLE_CODE);
    let mut sys =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::AvFamicom), &rom, INSTANCE)
            .unwrap();
    let cut = run_to_frame_cut(&mut sys);
    sys.nes_push_event(
        cut,
        NesHostEvent::AttachPort {
            port: 0,
            device: NesPortDevice::FourScore,
        },
    )
    .unwrap();
    sys.nes_push_event(cut, NesHostEvent::AttachExpansion(NesExpansionDevice::Vaus))
        .unwrap();
    sys.nes_push_event(
        cut,
        NesHostEvent::Vaus {
            port: 1,
            position: 0x90,
            fire: true,
        },
    )
    .unwrap();
    let _ = run_to_frame_cut(&mut sys);

    // Portable File round-trip.
    let file_bytes = save_file(&sys);
    let mut from_file =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::AvFamicom), &rom, INSTANCE)
            .unwrap();
    let mut tools = from_file.nes_file_tools().unwrap();
    from_file.nes_load_file(&file_bytes, &mut tools).unwrap();
    assert_eq!(from_file.nes_port_device(0), NesPortDevice::FourScore);
    assert_eq!(from_file.nes_port_device(1), NesPortDevice::FourScore);
    assert_eq!(from_file.nes_expansion_device(), NesExpansionDevice::Vaus);
    assert_eq!(from_file.nes_vaus_state(1), sys.nes_vaus_state(1));
    assert_eq!(from_file.nes_four_score_state(), sys.nes_four_score_state());

    // Positional round-trip.
    let mut scratch = sys.state_scratch();
    let mut pos_bytes = vec![0u8; sys.nes_positional_len()];
    sys.nes_encode(&mut pos_bytes, &mut scratch).unwrap();
    let mut from_pos =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::AvFamicom), &rom, INSTANCE)
            .unwrap();
    from_pos.nes_decode(&pos_bytes, &mut scratch).unwrap();
    assert_eq!(from_pos.nes_vaus_state(1), sys.nes_vaus_state(1));
    assert_eq!(from_pos.nes_four_score_state(), sys.nes_four_score_state());

    // Core1Snapshot (CORE1_VERSION = 6) round-trip.
    let snap_bytes = sys.nes_capture_core1_snapshot().unwrap().encode();
    let decoded_snap = Core1Snapshot::decode(&snap_bytes).unwrap();
    let mut from_core1 =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::AvFamicom), &rom, INSTANCE)
            .unwrap();
    from_core1
        .nes_restore_core1_snapshot(&decoded_snap)
        .unwrap();
    assert_eq!(from_core1.nes_vaus_state(1), sys.nes_vaus_state(1));
    assert_eq!(
        from_core1.nes_four_score_state(),
        sys.nes_four_score_state()
    );

    // Validate rejects inconsistent Four Score half-attachment.
    let mut bad = sys.machine().joy;
    bad.port_devices = [NesPortDevice::FourScore, NesPortDevice::StandardPad];
    assert!(bad.validate(NesConsoleProfile::AvFamicom).is_err());
    // Validate rejects non-cold Four Score state when detached.
    let mut bad2 = JoyPortsState::cold();
    bad2.four_score = FourScoreState::cold_at(100);
    assert!(bad2.validate(NesConsoleProfile::Nes001).is_err());
}
