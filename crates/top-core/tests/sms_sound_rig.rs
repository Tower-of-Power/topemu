// SPDX-License-Identifier: MPL-2.0
//! Compare the standalone PCM stream with the rig replaying Z80 I/O effects.
use std::num::NonZeroU64;

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, RunOutcome, System,
    TableKind, Time,
    av::{AudioSink, PcmBatch},
    sms::{Sms, SmsBoard, SmsExt},
};
use top_sound_rig::{
    EventLog, TimedWrite,
    sms::{Board, SmsRig, SmsWrite},
};

#[derive(Default)]
struct Trace(Vec<TimedWrite<SmsWrite>>);

impl Rewind for Trace {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::Cycle {
            seq,
            kind: CycleKind::IoWrite,
            addr,
            data,
            effect,
            ..
        } = *event
        {
            let value = data.to_le_bytes()[0];
            let write = match addr.to_le_bytes()[0] {
                0x7e | 0x7f => SmsWrite::PsgWrite { value },
                6 => SmsWrite::GgStereo { value },
                0xf0 => SmsWrite::Ym2413Address { reg: value },
                0xf1 => SmsWrite::Ym2413Data { value },
                0xf2 => SmsWrite::FmControl { value },
                _ => return,
            };
            self.0.push(TimedWrite {
                tick: effect,
                seq: u64::from(seq),
                write,
            });
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[derive(Default)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn out(program: &mut Vec<u8>, port: u8, value: u8) {
    program.extend([0x3e, value, 0xd3, port]); // LD A,n; OUT (n),A
}

fn fm(program: &mut Vec<u8>, reg: u8, value: u8) {
    out(program, 0xf0, reg);
    out(program, 0xf1, value);
    program.extend([0; 24]); // respect the 84-clock YM2413 data wait
}

#[test]
fn sms_family_strobes_and_pcm() {
    for (core, board) in [
        (SmsBoard::Sms2ExportNtsc, Board::SmsNtsc),
        (SmsBoard::Sms2ExportPal, Board::SmsPal),
        (SmsBoard::GameGear3155378Ntsc, Board::GameGear),
        (SmsBoard::Sg1000Ntsc, Board::Sg1000),
        (SmsBoard::Sc3000Ntsc, Board::Sg1000),
        (SmsBoard::Sc3000Pal, Board::Sc3000Pal),
        (SmsBoard::SmsJapanNtsc, Board::SmsFm),
    ] {
        let mut program = Vec::new();
        for value in [0x9f, 0xbf, 0xdf, 0xff, 0x84, 0x07, 0x92, 0xe4, 0xf5] {
            out(&mut program, 0x7f, value);
        }
        for value in [0xa7, 0x06, 0xb5] {
            out(&mut program, 0x7e, value);
        }
        if board == Board::GameGear {
            out(&mut program, 6, 0x18);
        }
        if board.has_fm() {
            out(&mut program, 0xf2, 1);
            fm(&mut program, 0x30, 0x10);
            fm(&mut program, 0x10, 0xaf);
            fm(&mut program, 0x20, 0x17);
            program.extend([0; 8_000]);
            out(&mut program, 0xf2, 2);
            program.extend([0; 1_000]);
            out(&mut program, 0xf2, 3);
            for (reg, value) in [
                (0x16, 0x20),
                (0x17, 0x50),
                (0x18, 0xc0),
                (0x26, 5),
                (0x27, 5),
                (0x28, 1),
                (0x0e, 0x3f),
            ] {
                fm(&mut program, reg, value);
            }
        }
        program.push(0x76); // HALT

        let mut sms =
            System::<Sms>::sms_direct_boot(core, program.into(), NonZeroU64::MIN).unwrap();
        let mut observer = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut pcm = Pcm::default();
        let mut slot = sms.slot();
        assert_eq!(core.ticks_per_second(), board.ticks_per_second());
        let end = board.ticks_per_second() / 30;
        let cuts = [1, 333, 30_000, 1_550_000, end];
        for tick in cuts {
            let cut = Time::md(tick);
            assert_eq!(
                sms.run_with_audio(&mut observer, cut, &mut slot, &mut pcm),
                RunOutcome::Reached(cut)
            );
        }
        assert!(pcm.0.iter().any(|&(_, frame)| frame != [0; 2]), "{board:?}");
        if board == Board::GameGear {
            assert!(pcm.0.iter().any(|&(_, [left, right])| left != right));
        }
        if board.has_fm() {
            let trace = &observer.obs.0;
            let control = |value| {
                trace
                    .iter()
                    .find(|e| e.write == SmsWrite::FmControl { value })
                    .unwrap()
                    .tick
            };
            let sample_tick = |index| top_audio::grid_tick(index, board.ticks_per_second());
            assert!(pcm.0.iter().any(|&(i, frame)| {
                (control(1) + 10_000..control(2)).contains(&sample_tick(i)) && frame != [0; 2]
            }));
            assert!(
                pcm.0
                    .iter()
                    .filter(|&&(i, _)| (control(2) + 10_000..control(3)).contains(&sample_tick(i)))
                    .all(|&(_, frame)| frame == [0; 2])
            );
            assert!(
                trace
                    .iter()
                    .any(|e| e.write == SmsWrite::Ym2413Address { reg: 0x0e })
            );
        }
        let log = EventLog::new(observer.obs.0).unwrap();
        let mut actual = Vec::new();
        let mut rig = SmsRig::with_reset_origin(&log, board, sms.sms_field_origin());
        for tick in cuts {
            rig.render_until(tick, |index, frame| actual.push((index, frame)));
        }
        assert_eq!(actual, pcm.0, "{board:?}");
    }
}
