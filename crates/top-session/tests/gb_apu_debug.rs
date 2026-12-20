// SPDX-License-Identifier: MPL-2.0

use core::num::NonZeroU64;

use top_core::gb::GbConfig;
use top_host_api::{
    AudioSink, CoreSession, DebugError, Effect, EffectSink, ExecutionPhase, FrameOutputs,
    GbApuChannel, GbApuMix, PcmBatch, Probe, RunControl, RunOutcome, StateContext, Time, VideoOut,
    WorkspaceCommand,
};
use top_session::{GbSession, gb::GbBankedRule};

const PROGRAM_START: u16 = 0x0150;
// Each pair is written by LD A,d8; LDH (a8),A in the synthetic program.
const WRITES: &[(u8, u8)] = &[
    (0x26, 0x00), // Power cycle the APU.
    (0x26, 0x80),
    (0x24, 0x77), // Route both pulse channels at maximum stereo volume.
    (0x25, 0x33),
    (0x10, 0x79), // CH1 sweep pace 7, subtract, shift 1.
    (0x11, 0x80),
    (0x12, 0xf2),
    (0x13, 0xd6), // CH1 period register 1750, approximately A4.
    (0x14, 0xc6),
    (0x16, 0x80),
    (0x17, 0xa2),
    (0x18, 0x21),
    (0x19, 0xc7),
    (0x30, 0xea), // A distinct wave byte, written while CH3 is idle.
    (0x3f, 0x25),
    (0x1a, 0x80),
    (0x1c, 0x20),
    (0x1e, 0x80),
    (0x22, 0xe0), // CH4's selected clock bit never transitions.
];

fn boot() -> (GbSession, u16) {
    let mut cart = vec![0; 0x8000];
    cart[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    cart[0x014d] = cart[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &value| sum.wrapping_sub(value).wrapping_sub(1));
    let mut pc = PROGRAM_START;
    for &(address, value) in WRITES {
        let start = usize::from(pc);
        cart[start..start + 4].copy_from_slice(&[0x3e, value, 0xe0, address]);
        pc += 4;
    }
    cart[usize::from(pc)..usize::from(pc) + 2].copy_from_slice(&[0x18, 0xfe]); // JR $-2
    let session = GbSession::boot(GbConfig::dmg_handover(), cart.into(), NonZeroU64::MIN).unwrap();
    (session, pc)
}

#[derive(Default)]
struct Audio {
    first: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.first.get_or_insert(batch.first);
        self.frames.extend_from_slice(batch.frames);
    }
}

struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {}
}

fn render(session: &mut GbSession, debug: bool) -> (RunOutcome, Audio) {
    let mut audio = Audio::default();
    let mut outputs = FrameOutputs {
        audio: &mut audio,
        video: VideoOut::None,
        effects: &mut Effects,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let outcome = if debug {
        session.run_frame_debug(control, &mut outputs)
    } else {
        session.run_frame(control, &mut outputs)
    };
    (outcome, audio)
}

#[test]
fn view_reports_live_channel_state_without_touching_the_machine() {
    let (mut session, stop_pc) = boot();
    session.attach_debugger().unwrap();
    session
        .set_banked_rule(GbBankedRule::exec_at(stop_pc))
        .unwrap();
    let stop = session.debug_run_until(Time::gb(20_000)).unwrap().unwrap();
    let hash = session.state_hash().unwrap();
    let probe = session.probe().unwrap();
    assert!(probe.gb_apu_supported());
    let view = probe.gb_apu_view().unwrap();
    assert!(view.powered);
    assert!(view.next_step < 8);
    let [pulse, second, wave, noise] = view.voices;
    assert!(pulse.active && pulse.dac_enabled && pulse.length_enabled);
    assert!((63..=64).contains(&pulse.length));
    assert_eq!(pulse.frequency_register, 1750);
    assert_eq!(pulse.frequency_millihz, 131_072_000 / 298);
    assert_eq!(pulse.note, Some(69));
    assert_eq!(pulse.envelope.unwrap().volume, 15);
    assert_eq!(second.envelope.unwrap().volume, 10);
    assert!(view.sweep.enabled && view.sweep.decreasing);
    assert_eq!(
        (view.sweep.pace, view.sweep.shift, view.sweep.shadow),
        (7, 1, 1750)
    );
    assert_eq!(wave.frequency_millihz, 32_000);
    assert!(wave.envelope.is_none());
    assert_eq!(view.wave_ram[0], 0xea);
    assert_eq!(view.wave_ram[15], 0x25);
    assert_eq!(noise.frequency_millihz, 0);
    assert!(noise.note.is_none());
    assert_eq!(session.cut(), stop.cut);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn mute_and_solo_change_playback_while_digests_and_scope_remain_canonical() {
    let (mut baseline, _) = boot();
    let (mut monitored, _) = boot();
    let ch1 = GbApuChannel::Pulse1;
    let ch2 = GbApuChannel::Pulse2;
    let all_muted = GbApuChannel::ALL
        .into_iter()
        .fold(GbApuMix::default(), |mix, channel| {
            mix.with_mute(channel, true)
        });
    let solo = all_muted.with_solo(ch1, true);
    assert_eq!(solo.audible_mask(), 0x01);
    assert_eq!(solo.with_solo(ch2, true).audible_mask(), 0x03);
    assert_eq!(solo.with_solo(ch1, false), all_muted);

    for session in [&mut baseline, &mut monitored] {
        WorkspaceCommand::GbApuScope(true)
            .apply(session.probe().unwrap())
            .unwrap();
    }
    let initial = monitored.save_bytes(StateContext::SameBinary).unwrap();
    WorkspaceCommand::GbApuMix(all_muted)
        .apply(monitored.probe().unwrap())
        .unwrap();
    assert_eq!(
        monitored.save_bytes(StateContext::SameBinary).unwrap(),
        initial
    );
    let (baseline_outcome, canonical) = render(&mut baseline, false);
    let (monitor_outcome, muted) = render(&mut monitored, false);
    assert_eq!(baseline_outcome, RunOutcome::FrameDone);
    assert_eq!(monitor_outcome, baseline_outcome);
    assert!(canonical.frames.iter().any(|frame| *frame != [0; 2]));
    assert_eq!(muted.first, canonical.first);
    assert_eq!(muted.frames.len(), canonical.frames.len());
    assert!(muted.frames.iter().all(|frame| *frame == [0; 2]));
    assert_eq!(monitored.digests(), baseline.digests());
    assert_eq!(
        monitored.state_hash().unwrap(),
        baseline.state_hash().unwrap()
    );
    let scope = monitored.gb_apu_view().unwrap().scope.unwrap();
    assert!(scope.samples.iter().any(|frame| frame[0] != 0));
    assert_eq!(Some(scope), baseline.gb_apu_view().unwrap().scope);

    monitored.set_gb_apu_mix(solo).unwrap();
    let (_, canonical) = render(&mut baseline, false);
    let (_, solo_audio) = render(&mut monitored, false);
    assert_ne!(solo_audio.frames, canonical.frames);
    assert!(solo_audio.frames.iter().any(|frame| *frame != [0; 2]));
    assert_eq!(monitored.digests(), baseline.digests());
}

#[test]
fn scope_is_contiguous_across_debug_stop_and_clears_on_restore_and_integrity() {
    let (mut whole, _) = boot();
    let (mut split, stop_pc) = boot();
    whole.set_gb_apu_scope(true).unwrap();
    split.set_gb_apu_scope(true).unwrap();
    split.attach_debugger().unwrap();
    let rule = split
        .set_banked_rule(GbBankedRule::exec_at(stop_pc))
        .unwrap();
    let (stop, audio) = render(&mut split, true);
    assert!(matches!(stop, RunOutcome::Stopped(_)));
    assert!(audio.frames.is_empty());
    assert!(
        !split
            .gb_apu_view()
            .unwrap()
            .scope
            .unwrap()
            .samples
            .is_empty()
    );
    split.clear_rule(rule).unwrap();
    let (completed, resumed) = render(&mut split, true);
    let (_, straight) = render(&mut whole, false);
    assert_eq!(completed, RunOutcome::FrameDone);
    assert_eq!(resumed.frames, straight.frames);
    assert_eq!(
        split.gb_apu_view().unwrap().scope,
        whole.gb_apu_view().unwrap().scope
    );

    let state = split.save_bytes(StateContext::SameBinary).unwrap();
    split.load_bytes(StateContext::SameBinary, &state).unwrap();
    assert!(
        split
            .gb_apu_view()
            .unwrap()
            .scope
            .unwrap()
            .samples
            .is_empty()
    );
    split.set_integrity_mode(true);
    assert!(split.probe().is_none());
    assert_eq!(split.gb_apu_view(), Err(DebugError::Refused));
    assert_eq!(split.set_gb_apu_scope(true), Err(DebugError::Refused));
    assert_eq!(
        split.set_gb_apu_mix(GbApuMix::default()),
        Err(DebugError::Refused)
    );
}
