// SPDX-License-Identifier: MPL-2.0
//! Native `TopSound` Atari Lynx cartridge timing and bit-identical 48 kHz PCM
//! parity on the standalone `System<Lynx>` core.
//!
//! The clean-room 65SC02 synthetic boot ROM loads the exported `.lnx` stream
//! through `74HC164`/`74HC4040`/`RCART0` into DRAM and drives Mikey's four
//! LFSR audio channels (plus Lynx II stereo attenuation) on Timer 0 + Timer 2's
//! 60 Hz (`267,120`-tick) cadence. The test checks:
//!
//! 1. Every field marker lands on the exact 60 Hz cadence without drift.
//! 2. Every committed Mikey audio write matches the compiled schedule across
//!    intro + loop repeat (and stop mute on one-shot).
//! 3. `System<Lynx>` and `top_sound_rig::lynx::LynxRig` produce bit-identical
//!    48 kHz stereo PCM on both `LynxModel::LynxII` (stereo) and
//!    `LynxModel::LynxI` (mono).

use std::{collections::BTreeMap, num::NonZeroU64};

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, RunOutcome,
    System, TableKind, Time,
    av::{AudioSink, PcmBatch},
    lynx::{Lynx, LynxBoot, LynxConfig, LynxExt, LynxModel, LynxRunExt},
};
use top_music::{
    ENGINE, Effect, Expansion, Id, Instrument, LynxInstrument, Note, RenderProfile, Row, SCHEMA,
    Song, Subsong, System as Target, compiler, rom,
};
use top_sound_rig::{
    EventLog, TimedWrite,
    lynx::{Board, FIELD_TICKS, LynxRig, LynxWrite},
};

#[derive(Default)]
struct Trace {
    markers: Vec<u64>,
    writes: Vec<(u64, LynxWrite)>,
}

impl Rewind for Trace {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.markers.len(), self.writes.len())
    }

    fn rewind(&mut self, &(markers, writes): &Self::Mark) {
        self.markers.truncate(markers);
        self.writes.truncate(writes);
    }
}

impl Observer for Trace {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::Cycle {
            target,
            kind: CycleKind::Write,
            addr,
            data,
            effect,
            ..
        } = *event
        {
            let value = data.to_le_bytes()[0];
            if target == 0 && addr == u32::from(rom::lynx::FIELD_MARKER_ADDR) {
                self.markers.push(effect);
            } else if target == 3 && (0xfd20..=0xfd50).contains(&addr) {
                let reg = addr.to_le_bytes()[0];
                if LynxWrite::is_audio_reg(reg) {
                    self.writes.push((effect, LynxWrite { reg, value }));
                }
            }
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

#[derive(Default)]
struct Pcm {
    next: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.next, "PCM frames are contiguous");
        self.next += batch.frames.len() as u64;
        self.frames.extend_from_slice(batch.frames);
    }
}

fn note(pitch: u8, instrument: u8, effect: Option<Effect>) -> Row {
    Row {
        note: Note::Pitch(pitch),
        instrument: Some(Id(instrument)),
        volume: None,
        effects: vec![effect],
    }
}

fn off(effect: Option<Effect>) -> Row {
    Row {
        note: Note::Off,
        effects: vec![effect],
        ..Row::default()
    }
}

fn fixture(profile: RenderProfile, looping: bool) -> Song {
    let inst = |feedback, shift_init, integrate, volume, pan| {
        Instrument::Lynx(LynxInstrument {
            feedback,
            shift_init,
            integrate,
            volume,
            pan,
            macros: BTreeMap::new(),
        })
    };
    let jump = looping.then_some(Effect {
        command: 0xb,
        value: 0,
    });
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: profile,
        target: Target::Lynx,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([
            (Id(0), inst(0x001, 0x000, false, 96, 0xf4)),
            (Id(1), inst(0x003, 0x000, false, 80, 0x4f)),
            (Id(2), inst(0x008, 0x000, true, 30, 0xff)),
            (Id(3), inst(0x181, 0x001, false, 64, 0x88)),
        ]),
        samples: BTreeMap::new(),
        ext: BTreeMap::new().into_iter().collect(),
        subsongs: vec![Subsong {
            speed: 2,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 4]],
            patterns: vec![
                BTreeMap::from([(
                    Id(0),
                    vec![
                        note(57, 0, None),
                        Row::default(),
                        note(
                            64,
                            0,
                            Some(Effect {
                                command: 8,
                                value: 0xc2,
                            }),
                        ),
                        off(jump),
                    ],
                )]),
                BTreeMap::from([(
                    Id(0),
                    vec![
                        Row::default(),
                        note(
                            48,
                            1,
                            Some(Effect {
                                command: 0x21,
                                value: 1,
                            }),
                        ),
                        Row::default(),
                        off(None),
                    ],
                )]),
                BTreeMap::from([(
                    Id(0),
                    vec![
                        note(36, 2, None),
                        Row::default(),
                        note(43, 2, None),
                        off(None),
                    ],
                )]),
                BTreeMap::from([(
                    Id(0),
                    vec![Row::default(), Row::default(), note(60, 3, None), off(None)],
                )]),
            ],
        }],
    }
}

fn compare(profile: RenderProfile, model: LynxModel, board: Board, looping: bool) {
    let song = fixture(profile, looping);
    let compiled = compiler::lynx::compile(&song, 0, compiler::Options::default()).unwrap();
    let cartridge = rom::export(&song, 0, None).unwrap();
    let boot = rom::lynx::boot_rom();
    let config = LynxConfig {
        model,
        seed: 0x455,
        ..LynxConfig::default()
    };

    let mut machine = System::<Lynx>::lynx_power_on(
        config,
        LynxBoot::synthetic(boot),
        &cartridge,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut recovery = machine.slot();
    let mut endpoint = machine.slot();
    let mut obs = Inspect::trace(Trace::default(), TableKind::Exact);
    obs.stopping = true;
    let mut pcm = Pcm::default();

    // Boot copies the cartridge pages into DRAM and fires the first Timer 2 IRQ
    // within the first field.
    let probe = Time::lynx(FIELD_TICKS);
    assert_eq!(
        machine.run_lynx_stoppable_with_audio(
            &mut obs,
            probe,
            &mut recovery,
            &mut endpoint,
            &mut pcm
        ),
        RunOutcome::Reached(probe)
    );
    assert_eq!(obs.obs.markers.len(), 1, "first field marker in field 0");
    let epoch = obs.obs.markers[0];

    let fields = compiled.fields.len();
    let played = if looping {
        let loop_field = compiled.loop_field.expect("looping fixture loops");
        fields + (fields - loop_field)
    } else {
        assert!(compiled.loop_field.is_none());
        fields + 1
    };
    let end = if looping {
        epoch + played as u64 * FIELD_TICKS - 1_000
    } else {
        epoch + (played - 1) as u64 * FIELD_TICKS + FIELD_TICKS / 2
    };
    let cut = Time::lynx(end);
    assert_eq!(
        machine.run_lynx_stoppable_with_audio(
            &mut obs,
            cut,
            &mut recovery,
            &mut endpoint,
            &mut pcm
        ),
        RunOutcome::Reached(cut)
    );

    // Every field marker lands on the 60 Hz cadence without cumulative drift.
    assert_eq!(obs.obs.markers.len(), played, "field marker count");
    for (index, &at) in obs.obs.markers.iter().enumerate() {
        let expected_at = epoch + index as u64 * FIELD_TICKS;
        assert!(
            at.abs_diff(expected_at) <= 32,
            "marker {index} drifted by {} ticks",
            at.abs_diff(expected_at)
        );
    }

    // Boot writes silence all Mikey audio registers before the first field;
    // every write from `epoch` onward must match the compiled schedule.
    let song_writes: Vec<LynxWrite> = obs
        .obs
        .writes
        .iter()
        .filter(|&&(tick, _)| tick >= epoch)
        .map(|&(_, write)| write)
        .collect();
    let mut expected_writes: Vec<LynxWrite> = compiled
        .fields
        .iter()
        .flat_map(|field| field.iter().copied())
        .collect();
    if looping {
        let loop_field = compiled.loop_field.expect("looping fixture loops");
        expected_writes.extend(
            compiled.fields[loop_field..]
                .iter()
                .flat_map(|field| field.iter().copied()),
        );
    } else {
        expected_writes.extend(rom::lynx::mute_sequence());
    }
    assert_eq!(song_writes, expected_writes, "committed Mikey audio writes");

    verify_pcm_parity(
        profile,
        config,
        board,
        &boot,
        &cartridge,
        end,
        &obs.obs.writes,
        &pcm.frames,
    );
}

#[allow(clippy::too_many_arguments)]
fn verify_pcm_parity(
    profile: RenderProfile,
    config: LynxConfig,
    board: Board,
    boot: &[u8; 512],
    cartridge: &[u8],
    end: u64,
    writes: &[(u64, LynxWrite)],
    observed: &[[i16; 2]],
) {
    let cut = Time::lynx(end);
    // Independent Play run confirms identical PCM without observer overhead.
    let mut play_machine = System::<Lynx>::lynx_power_on(
        config,
        LynxBoot::synthetic(*boot),
        cartridge,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut play_slot = play_machine.slot();
    let mut play_pcm = Pcm::default();
    assert_eq!(
        play_machine.run_lynx_with_audio(cut, &mut play_slot, &mut play_pcm),
        RunOutcome::Reached(cut)
    );
    assert_eq!(play_pcm.frames, observed, "Play vs Inspect PCM parity");

    // Replay the captured Mikey writes through LynxRig at the exact same
    // Mikey prescaler phase seed and assert bit-identical 48 kHz stereo PCM.
    let log = EventLog::new(
        writes
            .iter()
            .enumerate()
            .map(|(seq, &(tick, write))| TimedWrite {
                tick,
                seq: seq as u64,
                write,
            })
            .collect(),
    )
    .unwrap();
    let phase_seed = board.mikey_phase_seed(config.seed);
    let mut rig_pcm = Vec::with_capacity(observed.len());
    LynxRig::with_phase_seed(&log, board, phase_seed)
        .render_until(end, |_, frame| rig_pcm.push(frame));

    assert_eq!(rig_pcm.len(), observed.len(), "48 kHz PCM frame count");
    assert_eq!(
        rig_pcm
            .iter()
            .zip(observed)
            .position(|(expected, actual)| expected != actual),
        None,
        "first mismatching 48 kHz PCM frame ({profile:?})"
    );
    assert!(
        rig_pcm.iter().any(|&[l, r]| l != 0 || r != 0),
        "audible PCM"
    );
    if board.is_lynx_ii() {
        assert!(
            rig_pcm.iter().any(|&[l, r]| l != r),
            "Lynx II stereo separation"
        );
    } else {
        assert!(rig_pcm.iter().all(|&[l, r]| l == r), "Lynx I mono parity");
        assert_eq!(rig_pcm.last(), Some(&[0, 0]), "one-shot tail is silent");
    }
}

#[test]
fn lynx_ii_stereo_loop_matches_rig_bit_for_bit() {
    compare(
        RenderProfile::Lynx2V1,
        LynxModel::LynxII,
        Board::LynxII,
        true,
    );
}

#[test]
fn lynx_i_mono_one_shot_matches_rig_bit_for_bit() {
    compare(
        RenderProfile::Lynx1V1,
        LynxModel::LynxI,
        Board::LynxI,
        false,
    );
}
