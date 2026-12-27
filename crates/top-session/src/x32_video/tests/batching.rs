// SPDX-License-Identifier: MPL-2.0
//! Hold the cooperative board fixed and switch only the final pixel mux.
use super::{adapter_firmware, black_through_cartridge, cd_system};
use crate::{NativeSession, PortChange, SessionSystem, state::Buffer};
use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;
use top_core::{Composition, Play, RunOutcome, S32xCdProfile, System, Time, av};
use top_host_api::{ControlError, CoreSession, StateContext, StateError, StateSource};

// Keep the raw calls, including span boundaries the field tap coalesces.
#[derive(Default, Eq, PartialEq)]
struct Raster {
    spans: Vec<(av::Span, usize)>,
    codes: Vec<av::PixelCode>,
}

impl av::FrameSink for Raster {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.spans.push((span, codes.len()));
        self.codes.extend_from_slice(codes);
    }
}

#[derive(Default, Eq, PartialEq)]
struct Pcm(Vec<(u64, u32, Vec<[i16; 2]>)>);

impl av::AudioSink for Pcm {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        self.0
            .push((batch.first, batch.rate, batch.frames.to_vec()));
    }
}

#[derive(Default)]
struct Output {
    md: Raster,
    mars: Raster,
    composite: Raster,
    audio: Pcm,
}

fn file(session: &mut impl CoreSession) -> Vec<u8> {
    let mut buffer = Buffer(Vec::new());
    session.save_state(StateContext::File, &mut buffer).unwrap();
    buffer.0
}

fn check_file(replay: &mut impl CoreSession, expected: &[u8]) {
    let actual = file(replay);
    assert_eq!(actual.len(), expected.len(), "File length");
    // Report the byte offset without dumping both machine snapshots.
    let mismatch = actual.iter().zip(expected).position(|(a, b)| a != b);
    assert_eq!(mismatch, None, "first differing File byte");
}

fn compare<C: Composition>(
    boot: impl Fn(bool) -> NativeSession<C>,
    run: impl Fn(&mut System<C>, Time, &mut Output),
) where
    System<C>: SessionSystem,
    NativeSession<C>: CoreSession,
{
    let advance = |session: &mut NativeSession<C>, cut| {
        let mut out = Output::default();
        run(&mut session.system, cut, &mut out);
        assert_eq!(session.cut(), cut);
        assert!(out.audio.0.iter().any(|(_, _, frames)| !frames.is_empty()));
        assert!(out.mars.spans.iter().any(|&(span, count)| {
            count == 320
                && out.md.spans.iter().any(|&(md, len)| {
                    md.period == span.period
                        && md.start <= span.start
                        && (span.start - md.start) % span.period == 0
                        && md.start + len as u64 * md.period >= span.start + 320 * span.period
                })
        }));
        assert!(out.composite.codes.iter().any(|c| c.source_tag() == 3));
        assert!(out.composite.codes.iter().any(|c| c.source_tag() == 0));
        out
    };
    for batch in [false, true] {
        let mut record = boot(batch);
        // Let the H40 write and first page swap settle. Take the File
        // checkpoint inside an active line with a queued port change.
        let start = Time::md(2_731_097);
        assert_eq!(
            record
                .system
                .run_until(&mut Play, start, &mut record.system.slot()),
            RunOutcome::Reached(start)
        );
        record.ports().set_device(1, crate::MD_SEGA_MOUSE).unwrap();
        // Fastest supports local File restores and live port changes only.
        assert_eq!(record.begin_port_movie(), Err(StateError::Refused));
        let checkpoint = file(&mut record);
        let change = PortChange {
            at: Time::md(2_785_103),
            port: 0,
            device: crate::MD_SEGA_MOUSE,
        };
        let first = advance(&mut record, change.at);
        let before_change = file(&mut record);
        record
            .ports()
            .set_device(change.port, change.device)
            .unwrap();
        assert!(record.finish_port_movie().is_none());

        let mut replay = boot(!batch);
        replay
            .load_state(StateContext::File, StateSource::Bytes(&checkpoint))
            .unwrap();
        assert_eq!(replay.cut(), start);
        check_file(&mut replay, &checkpoint);
        check(&first, &advance(&mut replay, change.at));
        check_file(&mut replay, &before_change);
        assert_eq!(
            replay.replay_port_change(change),
            Err(ControlError::Refused)
        );
        check_file(&mut replay, &before_change);
        replay
            .ports()
            .set_device(change.port, change.device)
            .unwrap();
        check_file(&mut replay, &file(&mut record));
        for cut in [2_833_727, 2_901_013].map(Time::md) {
            check(&advance(&mut record, cut), &advance(&mut replay, cut));
            check_file(&mut replay, &file(&mut record));
        }
    }
}

fn check(record: &Output, replay: &Output) {
    assert!(replay.md == record.md, "MD layer");
    assert!(replay.mars == record.mars, "MARS layer");
    assert!(replay.composite == record.composite, "composite");
    assert!(replay.audio == record.audio, "stereo PCM");
}

#[test]
fn cartridge_line_batching_preserves_local_port_changes_both_ways() {
    compare(
        |batch| {
            let mut session = crate::MdSettings::default()
                .load_s32x_profile::<false>(
                    &black_through_cartridge(),
                    crate::Format::Raw,
                    Box::default(),
                    adapter_firmware(),
                    NonZeroU64::MIN,
                    None,
                )
                .unwrap();
            session.system.set_32x_line_batching(batch);
            session
        },
        |system, cut, out| {
            assert_eq!(
                system.run_serial_video(
                    &mut Play,
                    cut,
                    &mut system.slot(),
                    &mut out.composite,
                    &mut out.audio,
                    Some((&mut out.md, &mut out.mars)),
                ),
                (RunOutcome::Reached(cut), None)
            );
        },
    );
}

#[test]
fn cd_line_batching_preserves_local_port_changes_both_ways() {
    compare(
        |batch| {
            let mut cd = cd_system(true, 0x1f, S32xCdProfile::Play);
            cd.set_32x_line_batching(batch);
            NativeSession::new_x32cd(cd)
        },
        |system, cut, out| {
            assert_eq!(
                system.run_32xcd_video(
                    &mut Play,
                    cut,
                    &mut system.slot(),
                    &mut out.composite,
                    &mut out.audio,
                    Some((&mut out.md, &mut out.mars)),
                ),
                (RunOutcome::Reached(cut), None)
            );
        },
    );
}
