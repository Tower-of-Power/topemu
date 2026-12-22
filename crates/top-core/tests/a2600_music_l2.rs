// SPDX-License-Identifier: MPL-2.0
//! Native `TopSound` Atari 2600 cartridge timing and PCM on the standalone core.
//!
//! The export driver is real 6502 code. It runs on the board, writes each TIA
//! audio register on a scheduled scanline, and the board's audio path renders
//! the result. The test holds all three to the compiler's schedule: every
//! strobe lands on the scheduled tick, and the board's PCM equals the sound
//! rig's PCM for the captured trace.

use std::{collections::BTreeMap, num::NonZeroU64};

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RunOutcome, System,
    TableKind, Time,
    a2600::{A2600, A2600Ext, Config, FrameWorkspace, VideoStandard},
    av::{AudioSink, PcmBatch},
};
use top_music::{
    ENGINE, Effect, Id, Instrument, Note, RenderProfile, Row, SCHEMA, Song, Subsong,
    System as Target, TiaInstrument, compiler, rom,
};
use top_sound_rig::{
    EventLog, TimedWrite,
    a2600::{BOOT_LINES, LINE_TICKS, TiaRegister, TiaRig, TiaWrite},
};

#[derive(Default)]
struct Trace {
    writes: Vec<(u64, TiaWrite)>,
}

impl Rewind for Trace {
    type Mark = usize;

    fn mark(&mut self) -> Self::Mark {
        self.writes.len()
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.writes.truncate(*mark);
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::Cycle {
            target: 0,
            kind: CycleKind::Write,
            addr,
            data,
            effect,
            ..
        } = *event
            && addr & 0x1080 == 0
            && (0x15..=0x1a).contains(&(addr & 0x3f))
            && let Some(register) =
                TiaRegister::from_index(u8::try_from((addr & 0x3f) - 0x15).unwrap())
        {
            // The first colour clock a write affects follows its strobe.
            self.writes.push((
                effect + 1,
                TiaWrite {
                    register,
                    value: u8::try_from(data).unwrap(),
                },
            ));
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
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
        assert_eq!(batch.first, self.next, "frames are contiguous");
        self.next += batch.frames.len() as u64;
        self.frames.extend_from_slice(batch.frames);
    }
}

fn note(pitch: u8, instrument: u8) -> Row {
    Row {
        note: Note::Pitch(pitch),
        instrument: Some(Id(instrument)),
        volume: None,
        effects: vec![None],
    }
}

fn off(effect: Option<Effect>) -> Row {
    Row {
        note: Note::Off,
        effects: vec![effect],
        ..Row::default()
    }
}

/// Two voices over four rows that jump back to the start: two waveforms on the
/// first channel, so the divider and the waveform both change, and noise on
/// the second.
fn fixture(profile: RenderProfile) -> Song {
    let instrument = |waveform, volume| {
        Instrument::Tia(TiaInstrument {
            waveform,
            volume,
            macros: BTreeMap::new(),
        })
    };
    let jump = Some(Effect {
        command: 0xb,
        value: 0,
    });
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: profile,
        target: Target::A2600,
        expansion: top_music::Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([
            (Id(0), instrument(12, 12)),
            (Id(1), instrument(4, 15)),
            (Id(2), instrument(8, 9)),
        ]),
        samples: BTreeMap::new(),
        ext: std::iter::empty().collect(),
        subsongs: vec![Subsong {
            speed: 2,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0), Id(0)]],
            patterns: vec![
                BTreeMap::from([(
                    Id(0),
                    vec![note(57, 0), Row::default(), note(76, 1), off(jump)],
                )]),
                BTreeMap::from([(
                    Id(0),
                    vec![Row::default(), note(59, 2), Row::default(), off(None)],
                )]),
            ],
        }],
    }
}

fn compare(profile: RenderProfile, standard: VideoStandard) {
    let song = fixture(profile);
    let compiled = compiler::tia::compile(&song, 0, compiler::Options::default()).unwrap();
    let region = Some(if profile.is_pal() {
        RenderProfile::Pal
    } else {
        RenderProfile::Ntsc
    });
    let cartridge = rom::export(&song, 0, region).unwrap();
    assert_eq!(cartridge.len(), 4096);
    let config = Config {
        standard,
        ..Config::default()
    };
    let field = profile.field_ticks();
    assert_eq!(profile.tick_hz(), config.ticks_per_second());
    let loop_field = compiled
        .loop_field
        .expect("the fixture jumps back to its start");
    let passes = compiled.fields.len() + compiled.fields.len() - loop_field;
    let epoch = BOOT_LINES * LINE_TICKS;
    let end = epoch + passes as u64 * field;
    let cut = Time::md(end);

    // The strobes the driver commits.
    let mut machine = System::<A2600>::a2600_power_on(
        config,
        cartridge.clone().into_boxed_slice(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut slot = machine.slot();
    let mut obs = Inspect::trace(Trace::default(), TableKind::Exact);
    assert_eq!(
        machine.run_until(&mut obs, cut, &mut slot),
        RunOutcome::Reached(cut)
    );
    // Boot silences the six audio registers before the first field.
    let strobes: Vec<_> = obs
        .obs
        .writes
        .iter()
        .filter(|&&(tick, _)| tick >= epoch)
        .copied()
        .collect();
    assert!(
        obs.obs.writes.len() - strobes.len() >= 6,
        "the boot code writes the six audio registers"
    );

    let mut scheduled = compiled.events.as_slice().to_vec();
    let loop_start = compiled.loop_time().unwrap();
    scheduled.extend(
        compiled
            .events
            .window(loop_start..compiled.end_time())
            .iter()
            .map(|event| TimedWrite {
                tick: compiled.end_time() + event.tick - loop_start,
                ..*event
            }),
    );
    assert_eq!(strobes.len(), scheduled.len(), "strobe count");
    let mut max_jitter = 0;
    for ((tick, write), event) in strobes.iter().zip(&mut scheduled) {
        assert_eq!(*write, event.write);
        event.tick += epoch;
        max_jitter = max_jitter.max(tick.abs_diff(event.tick));
    }
    assert_eq!(max_jitter, 0, "maximum strobe jitter in reference ticks");

    // The PCM the board produces for the same run.
    let mut machine =
        System::<A2600>::a2600_power_on(config, cartridge.into_boxed_slice(), NonZeroU64::MIN)
            .unwrap();
    let mut pcm = Pcm::default();
    loop {
        let run = machine.run_frame_av(
            &mut Play,
            cut,
            &mut FrameWorkspace {
                recovery: &mut machine.slot(),
                equality: &mut machine.slot(),
            },
            &mut (),
            &mut pcm,
        );
        match run.outcome {
            RunOutcome::Reached(at) if at == cut => break,
            RunOutcome::Reached(_) => (),
            other => panic!("unexpected outcome {other:?}"),
        }
    }
    let expected = EventLog::new(scheduled).unwrap();
    let mut actual = Vec::new();
    TiaRig::new(&expected, profile.is_pal()).render_until(end, |_, frame| actual.push(frame));
    assert_eq!(actual.len(), pcm.frames.len(), "frame count");
    assert_eq!(
        actual
            .iter()
            .zip(&pcm.frames)
            .position(|(expected, observed)| expected != observed),
        None,
        "first mismatching PCM frame"
    );
    assert!(actual.iter().any(|frame| *frame != [0; 2]));
    println!("{profile:?} fields={passes} jitter={max_jitter} ticks PCM equal");
}

#[test]
fn ntsc_driver_matches_the_schedule_and_the_rig() {
    compare(RenderProfile::A2600Ntsc, VideoStandard::Ntsc);
}

#[test]
fn pal_driver_matches_the_schedule_and_the_rig() {
    compare(RenderProfile::A2600Pal, VideoStandard::Pal);
}
