// SPDX-License-Identifier: MPL-2.0
//! Native `TopSound` cartridge timing and PCM on the standalone SMS-family core.

use std::{collections::BTreeMap, num::NonZeroU64};

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, RunOutcome, System,
    TableKind, Time,
    av::{AudioSink, PcmBatch},
    sms::{Sms, SmsBoard, SmsExt},
};
use top_music::{
    ENGINE, Effect, Id, Instrument, Note, PsgInstrument, RenderProfile, RhythmInstrument, Row,
    SCHEMA, Song, Subsong, System as Target, Ym2413Instrument, compiler, rom,
};
use top_sound_rig::{
    EventLog, TimedWrite,
    sms::{SmsRig, SmsWrite},
};

#[derive(Default)]
struct Trace {
    markers: Vec<u64>,
    writes: Vec<(u64, SmsWrite)>,
    pages: Vec<(u64, u8)>,
}

impl Rewind for Trace {
    type Mark = (usize, usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.markers.len(), self.writes.len(), self.pages.len())
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.markers.truncate(mark.0);
        self.writes.truncate(mark.1);
        self.pages.truncate(mark.2);
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::Cycle {
            kind,
            addr,
            data,
            effect,
            ..
        } = *event
        {
            let value = data.to_le_bytes()[0];
            let write = match kind {
                CycleKind::Write => {
                    match addr {
                        0xc3e0 => self.markers.push(effect),
                        0xffff => self.pages.push((effect, value)),
                        _ => (),
                    }
                    return;
                }
                CycleKind::IoWrite => match addr.to_le_bytes()[0] {
                    0x7f => SmsWrite::PsgWrite { value },
                    6 => SmsWrite::GgStereo { value },
                    0xf0 => SmsWrite::Ym2413Address { reg: value },
                    0xf1 => SmsWrite::Ym2413Data { value },
                    0xf2 => SmsWrite::FmControl { value },
                    _ => return,
                },
                _ => return,
            };
            self.writes.push((effect, write));
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.0.len() as u64);
        self.0.extend_from_slice(batch.frames);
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

fn fixture(target: Target, profile: RenderProfile, banked: bool) -> Song {
    let count = target.channel_names().len();
    let mut instruments = BTreeMap::from([(
        Id(0),
        Instrument::Psg(PsgInstrument {
            volume: 12,
            macros: BTreeMap::new(),
        }),
    )]);
    if target.has_opll() {
        instruments.insert(
            Id(1),
            Instrument::Ym2413(Ym2413Instrument {
                preset: 3,
                volume: 14,
                custom: None,
            }),
        );
    }
    let mut patterns = vec![BTreeMap::from([(Id(0), vec![Row::default()])]); count];
    let mut orders = vec![vec![Id(0); count]];
    if banked {
        for channel in &mut patterns[4..] {
            channel.insert(
                Id(0),
                (0..197).map(|row| note(48 + row % 24, 1, None)).collect(),
            );
        }
        let mut tail = vec![Row::default(); 197];
        tail[196].effects = vec![
            Some(Effect {
                command: 0xb,
                value: 0,
            }),
            Some(Effect {
                command: 0xd,
                value: 5,
            }),
        ];
        patterns[0].insert(Id(1), tail);
        let mut order = orders[0].clone();
        order[0] = Id(1);
        orders.push(order);
    } else {
        let pan = (target == Target::Gg).then_some(Effect {
            command: 0x21,
            value: 2,
        });
        patterns[0].insert(
            Id(0),
            vec![
                note(48, 0, pan),
                Row::default(),
                note(52, 0, None),
                Row {
                    note: Note::Off,
                    ..Row::default()
                },
            ],
        );
        if target == Target::SmsFmRhythm {
            instruments.insert(Id(2), Instrument::Rhythm(RhythmInstrument { volume: 15 }));
            patterns[4].insert(Id(0), vec![note(60, 1, None)]);
            patterns[10].insert(Id(0), vec![note(48, 2, None)]);
        }
    }

    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: profile,
        target,
        expansion: top_music::Expansion::None,
        pwm_rate: None,
        instruments,
        samples: BTreeMap::new(),
        ext: std::iter::empty().collect(),
        subsongs: vec![Subsong {
            speed: if banked { 1 } else { 2 },
            grooves: BTreeMap::new(),
            orders,
            patterns,
        }],
    }
}

fn check_header(bytes: &[u8], target: Target, banked: bool) {
    if target == Target::Sg1000 {
        for header in [0x7ff0, 0x3ff0, 0x1ff0] {
            if let Some(signature) = bytes.get(header..header + 8) {
                assert_ne!(signature, b"TMR SEGA");
            }
        }
    } else {
        assert_eq!(&bytes[0x7ff0..0x7ff8], b"TMR SEGA");
        let region = match target {
            Target::Gg => 6,
            Target::SmsFm | Target::SmsFmRhythm => 3,
            _ => 4,
        };
        assert_eq!(bytes[0x7fff] >> 4, region);
        let (size, end) = match bytes.len() {
            0x8000 | 0x10_0000 => (0xc, 0x8000),
            0x10000 => (0xe, bytes.len()),
            0x20000 => (0xf, bytes.len()),
            0x40000 => (0, bytes.len()),
            0x80000 => (1, bytes.len()),
            len => panic!("unexpected cartridge length {len:#x}"),
        };
        assert_eq!(bytes[0x7fff] & 15, size);
        let expected = bytes[..0x7ff0]
            .iter()
            .chain(&bytes[0x8000..end])
            .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
        assert_eq!(bytes[0x7ffa..0x7ffc], expected.to_le_bytes());
        assert_eq!(bytes.len() > 0xc000, banked);
    }
}

fn check_setup(trace: &mut Trace, epoch: u64, target: Target) {
    let setup: Vec<_> = trace
        .writes
        .drain(..trace.writes.partition_point(|&(tick, _)| tick < epoch))
        .collect();
    if target == Target::Gg {
        assert!(matches!(
            setup.as_slice(),
            [(_, SmsWrite::GgStereo { value: 0xff })]
        ));
    } else {
        assert!(setup.is_empty());
    }
}

fn compare(target: Target, profile: RenderProfile, core: SmsBoard, banked: bool) {
    let song = fixture(target, profile, banked);
    let compiled = compiler::sms::compile(&song, 0, compiler::Options::default()).unwrap();
    let bytes = rom::export(&song, 0, None).unwrap();
    check_header(&bytes, target, banked);
    let mut sms =
        System::<Sms>::sms_direct_boot(core, bytes.into_boxed_slice(), NonZeroU64::MIN).unwrap();
    let mut slot = sms.slot();
    let mut obs = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut pcm = Pcm::default();
    let field = core.field_ticks();
    assert_eq!(field, profile.field_ticks());
    let board = profile.sms_board().unwrap();
    let first = Time::md(field);
    assert_eq!(
        sms.run_with_audio(&mut obs, first, &mut slot, &mut pcm),
        RunOutcome::Reached(first)
    );
    let epoch = obs.obs.markers[0];

    check_setup(&mut obs.obs, epoch, target);
    let repeat = compiled
        .loop_field
        .filter(|_| banked)
        .map_or(0, |loop_field| compiled.fields.len() - loop_field);
    let passes = compiled.fields.len() + repeat;
    let end = epoch + passes as u64 * field;
    let cut = Time::md(end);
    assert_eq!(
        sms.run_with_audio(&mut obs, cut, &mut slot, &mut pcm),
        RunOutcome::Reached(cut)
    );
    assert_eq!(obs.obs.markers.len(), passes);
    for (index, &at) in obs.obs.markers.iter().enumerate() {
        assert_eq!(at, epoch + index as u64 * field, "{core:?} marker {index}");
    }

    let mut scheduled = compiled.events.as_slice().to_vec();
    if banked {
        let loop_start = compiled.loop_time().unwrap();
        let pages = &obs.obs.pages;
        let at = epoch + compiled.end_time() - field;
        let current = pages.iter().rev().find(|&&(tick, _)| tick < at).unwrap().1;
        let destination = pages.iter().find(|&&(tick, _)| tick >= at).unwrap().1;
        assert!(
            current > destination,
            "{current} must jump back to {destination}"
        );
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
    }
    assert_eq!(
        obs.obs.writes.len(),
        scheduled.len(),
        "{core:?} write count"
    );
    let mut max_jitter = 0;
    for ((tick, write), event) in obs.obs.writes.iter().zip(&mut scheduled) {
        assert_eq!(*write, event.write);
        event.tick += epoch;
        max_jitter = max_jitter.max(tick.abs_diff(event.tick));
    }
    assert_eq!(
        max_jitter, 0,
        "{core:?} maximum strobe jitter in reference ticks"
    );
    let expected = EventLog::new(scheduled).unwrap();
    let mut actual = Vec::new();
    SmsRig::new(&expected, board).render_until(end, |_, frame| actual.push(frame));
    assert_eq!(actual.len(), pcm.0.len(), "{core:?} frame count");
    assert_eq!(
        actual
            .iter()
            .zip(&pcm.0)
            .position(|(expected, observed)| expected != observed),
        None,
        "{core:?} first mismatching PCM frame",
    );
    assert!(actual.iter().any(|frame| *frame != [0; 2]));
    if !banked {
        let cut = Time::md(end + field);
        assert_eq!(
            sms.run_with_audio(&mut obs, cut, &mut slot, &mut pcm),
            RunOutcome::Reached(cut)
        );
        assert_eq!(obs.obs.markers.len(), passes + 1);
        assert_eq!(pcm.0.last(), Some(&[0; 2]));
    }
    println!("{core:?} fields={passes} jitter={max_jitter} ticks PCM equal");
}

#[test]
fn sms_ntsc_and_pal() {
    compare(
        Target::Sms,
        RenderProfile::SmsNtsc,
        SmsBoard::Sms2ExportNtsc,
        false,
    );
    compare(
        Target::Sms,
        RenderProfile::SmsPal,
        SmsBoard::Sms2ExportPal,
        false,
    );
}

#[test]
fn gg_and_sg() {
    compare(
        Target::Gg,
        RenderProfile::GgNtsc,
        SmsBoard::GameGear3155378Ntsc,
        false,
    );
    compare(
        Target::Sg1000,
        RenderProfile::SgNtsc,
        SmsBoard::Sg1000Ntsc,
        false,
    );
}

#[test]
fn banked_fm_loop() {
    compare(
        Target::SmsFm,
        RenderProfile::SmsFmNtsc,
        SmsBoard::SmsJapanNtsc,
        true,
    );
}

#[test]
fn sms_rhythm_one_shot() {
    compare(
        Target::SmsFmRhythm,
        RenderProfile::SmsFmNtsc,
        SmsBoard::SmsJapanNtsc,
        false,
    );
}
