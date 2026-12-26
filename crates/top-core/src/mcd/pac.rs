// SPDX-License-Identifier: MPL-2.0
//! Mega CD hooks for the Sega PAC clock and CDC delivery. Both runners use
//! this loop. No host video or audio consumer participates in it.

use super::{CdPlayView, SubPeripherals, cdc, cdd};
use crate::RunFault;
use crate::mcd::{Frame, FrameSource, MediaFault, SectorKind, Stream, Unknown};
use crate::mld::{Access, Bridge, VideoInput};
use alloc::{boxed::Box, vec::Vec};
use core::cmp::Ordering;
use top_bus::CycleReq;
use top_time::{DomainTimebase, DriveClock, Time, Timebase};

type CachedFrame = ((u32, u32), Frame);
const BYTE_EDGES: u64 = DriveClock::SAMPLE_EDGES / 4;

#[derive(Default)]
pub(in crate::mcd) struct PacCache {
    digital: Option<CachedFrame>,
    analog: Option<CachedFrame>,
    pub(super) audio: Vec<(Time, crate::mld::Levels)>,
    video: Vec<(Time, VideoInput, VideoInput)>,
}

impl PacCache {
    pub(in crate::mcd) fn record_audio(
        &mut self,
        at: Time,
        before: crate::mld::Levels,
        after: crate::mld::Levels,
    ) {
        if before != after {
            self.audio.push((at, after));
        }
    }

    pub(in crate::mcd) fn record_video(&mut self, at: Time, before: VideoInput, after: VideoInput) {
        if before != after {
            self.video.push((at, before, after));
        }
    }
}

pub(in crate::mcd) fn join_pac_raster(
    pac: &mut Bridge,
    cache: &mut Option<Box<PacCache>>,
    sides: &[crate::LdSide],
    md: &mut crate::MdMachine,
    t: &DomainTimebase,
    cut: Time,
) {
    let Some(cache) = cache.as_mut() else { return };
    let mut latch = md
        .ld_line_zero()
        .map(Time::md)
        .filter(|at| t.cmp(*at, cut).is_lt());
    if latch.is_some() {
        *md.ld_line_zero() = None;
    }
    if latch.is_none() && cache.video.is_empty() {
        return;
    }
    debug_assert!(
        cache
            .video
            .windows(2)
            .all(|pair| !t.cmp(pair[0].0, pair[1].0).is_gt())
    );
    let mut tracks = md.ld_tracks();
    // Sub and drive changes tied with line zero precede the raster start.
    for (at, before, after) in cache.video.drain(..) {
        if let Some(zero) = latch
            && t.cmp(zero, at).is_lt()
        {
            pac.latch_raster(zero.edge, before);
            if let Some(out) = &mut tracks {
                out.record(zero.edge, pac.mix(before, sides));
            }
            latch = None;
        }
        if let Some(out) = &mut tracks {
            out.record(t.align_up(&crate::mcd::MD, at), pac.mix(after, sides));
        }
    }
    if let Some(at) = latch {
        pac.latch_raster(at.edge, pac.video());
        if let Some(out) = tracks {
            out.record(at.edge, pac.mix(pac.video(), sides));
        }
    }
}

fn read_frame<'a>(
    cache: &'a mut Option<CachedFrame>,
    key: (u32, u32),
    source: &dyn FrameSource,
) -> Result<&'a Frame, MediaFault> {
    if cache.as_ref().is_none_or(|(cached, _)| *cached != key) {
        let mut frame = Frame::default();
        source.read(key.1, &mut frame)?;
        *cache = Some((key, frame));
    }
    Ok(&cache.as_ref().unwrap().1)
}

pub(in crate::mcd) fn pac_access(
    pac: &mut Bridge,
    cache: &mut Option<Box<PacCache>>,
    stream: &mut Stream,
    req: &CycleReq,
    incoming: u16,
    at: Access<'_>,
) -> u16 {
    let before = pac.video();
    let levels = pac.levels();
    let value = pac.access_at(req, incoming, at);
    if levels != pac.levels() {
        cache
            .get_or_insert_with(Box::default)
            .record_audio(at.when, levels, pac.levels());
    }
    let after = pac.video();
    if before != after {
        cache
            .get_or_insert_with(Box::default)
            .record_video(at.when, before, after);
    }
    if pac.transport.delivery_side.is_none() {
        stream.next = None;
    }
    value
}

/// Wake Sub on either drive schedule, including decoder IRQ while Sub sleeps.
pub(super) fn pac_irq_deadline(
    pac: &Bridge,
    cdd: &cdd::Cdd,
    cdc: &cdc::Cdc,
    stream: &Stream,
) -> Option<u64> {
    let p = &pac.transport;
    let sector = p.next_pair.and_then(|edge| {
        let pairs = if p.period_start {
            0
        } else {
            587 - u64::from(p.pair)
        };
        edge.checked_add(pairs * DriveClock::SAMPLE_EDGES)
    });
    let decoder = stream.next.and_then(|edge| {
        let i = usize::from(stream.index);
        let target = if cdc.writing() {
            2351
        } else {
            cdc::MONITOR_REPORT_BYTE
        };
        cdc.decoding().then_some(())?;
        let delta = u64::try_from(target.checked_sub(i)?).unwrap();
        edge.checked_add(delta * BYTE_EDGES)
    });
    // Seek completion can schedule a sector even if there is no reply pending.
    let service = (p.seek_left != 0 || cdd.pac_reply_pending())
        .then_some(p.service)
        .flatten();
    service.into_iter().chain(sector).chain(decoder).min()
}

impl CdPlayView<'_> {
    pub(in crate::mcd) fn drive_pac_before(
        &mut self,
        md: &mut crate::MdMachine,
        t: &DomainTimebase,
        cut: Time,
    ) -> Result<(), (Time, RunFault)> {
        self.split_sub::<true, crate::Silent>(md, None)
            .1
            .drive_pac(t, cut)
    }
}

impl<const PAC: bool, O: top_bus::Observer> SubPeripherals<'_, PAC, O> {
    pub(super) fn access_pac(&mut self, req: &CycleReq, edge: u64, when: Time) -> u16 {
        pac_access(
            self.pac.as_mut().unwrap(),
            self.pac_cache,
            self.stream,
            req,
            0,
            Access {
                side: self.config.side(self.inserted),
                edge,
                when,
            },
        )
    }

    pub(super) fn reset_pac_drive(&mut self, edge: u64) {
        *self.cdd = cdd::Cdd::power_pac(edge);
        self.pac.as_mut().unwrap().transport.delivery_side = None;
    }

    pub(super) fn drive_pac(
        &mut self,
        t: &DomainTimebase,
        cut: Time,
    ) -> Result<(), (Time, RunFault)> {
        while let Some(edge) = self
            .pac
            .as_ref()
            .unwrap()
            .deadline()
            .into_iter()
            .chain(self.stream.next)
            .chain(self.cdc.valid_until)
            .chain(self.stream.fade)
            .min()
        {
            if self.config.drive.compare(edge, *t, cut) != Ordering::Less {
                break;
            }
            self.pac_edge(edge)
                .map_err(|why| (Time::drive(edge), why))?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // Preview frame reads, then commit the tied events together.
    fn pac_edge(&mut self, edge: u64) -> Result<(), RunFault> {
        let mut next = *self.pac.as_ref().unwrap();
        let side = self.config.side(self.inserted);
        let service = next.transport.service == Some(edge);
        // Service sees the preceding transport position on a tie.
        let mut reply = *self.cdd;
        let irq4 = if service {
            let state = if next.tray_open() {
                5
            } else if side.is_none() {
                11
            } else if next.transport.seek_left != 0 {
                2
            } else if next.transport.next_pair.is_some() {
                1
            } else if next.loaded() {
                4
            } else {
                9
            };
            let toc = if next.tray_open() {
                &self.config.toc
            } else {
                self.config.media(self.inserted)
            };
            let irq = reply.pac_reply(toc, state, next.transport.aba)?;
            next.service(reply.pac_clock(), edge);
            irq
        } else {
            false
        };

        // Preview the landing and acquire all required data before committing
        // changes to the head, subcode port, CDC or IRQ requests.
        let pair = next.transport.next_pair == Some(edge);
        let cache = self.pac_cache.get_or_insert_with(Box::default);
        let mut delivery = *self.stream;
        let mut subcode = None;
        if pair {
            let side = side.expect("playing side");
            let index = self.inserted.unwrap();
            // The digital DAC sees the previous address. Sample it before
            // replacing the frame cache on a sector boundary or a jump.
            let old = &next.transport;
            next.transport.digital_pair = if next.track(side).is_some_and(|track| !track.data) {
                let key = (index, u32::try_from(old.aba).unwrap());
                let frame =
                    read_frame(&mut cache.digital, key, &*side.digital).map_err(RunFault::Media)?;
                if frame.kind == SectorKind::Audio {
                    stereo_pair(frame, old.pair)
                } else {
                    [0; 2]
                }
            } else {
                [0; 2]
            };
            let start = next.pair(edge, index, side);
            let p = &mut next.transport;
            if start {
                let aba = u32::try_from(p.aba).unwrap();
                let frame = read_frame(&mut cache.digital, (index, aba), &*side.digital)
                    .map_err(RunFault::Media)?;
                subcode = Some(frame.subcode);
                if frame.kind != SectorKind::Audio {
                    delivery.pos = aba;
                    delivery.index = 0;
                    delivery.next = Some(edge);
                    p.delivery_side = Some(index);
                }
            }
        }
        let p = &mut next.transport;
        if pair || p.stationary == Some(edge) {
            let side = side.expect("loaded side");
            p.stationary = None;
            p.analog_pair = if let Ok(aba) = u32::try_from(p.aba)
                && aba < side.digital.lead_out()
            {
                let key = (self.inserted.unwrap(), aba);
                let frame =
                    read_frame(&mut cache.analog, key, &*side.analog).map_err(RunFault::Media)?;
                stereo_pair(frame, p.pair)
            } else {
                [0; 2]
            };
        }
        if next.transport.delivery_side.is_none() {
            delivery.next = None;
        }
        let data = if delivery.next == Some(edge) {
            let side_index = next.transport.delivery_side.unwrap();
            let side = self
                .config
                .side(Some(side_index))
                .expect("latched delivery side");
            let frame = read_frame(
                &mut cache.digital,
                (side_index, delivery.pos),
                &*side.digital,
            )
            .map_err(RunFault::Media)?;
            self.cdc
                .check_mode(usize::from(delivery.index), frame.raw[15])?;
            Some(&frame.raw)
        } else {
            None
        };

        if self.config.strict && subcode.is_some() {
            return Err(Unknown::Subcode.into());
        }
        *self.cdd = reply;
        self.gate.drive_irq |= u8::from(irq4) << 4;
        if let Some(subcode) = subcode {
            self.gate.publish_subcode(&subcode);
        }
        if self.cdc.valid_until == Some(edge) {
            self.cdc.expire();
        }
        if let Some(raw) = data {
            let i = usize::from(delivery.index);
            let was = self.cdc.irq();
            self.cdc.incoming(i, raw, self.buffer, edge);
            if matches!(i, 0 | 2351) && self.diagnostics.enabled() {
                self.cdc
                    .diagnostic_sector(self.diagnostics, i, delivery.pos, raw);
            }
            if !was && self.cdc.irq() {
                self.gate.drive_irq |= 32;
            }
            delivery.index += 1;
            delivery.next = if delivery.index < 2352 {
                edge.checked_add(BYTE_EDGES)
            } else {
                None
            };
            if delivery.next.is_none() {
                next.transport.delivery_side = None;
            }
        }
        if delivery.fade == Some(edge) {
            let target = self.cdd.gain_target;
            delivery.gain = match delivery.gain.cmp(&target) {
                Ordering::Less => delivery.gain + 1,
                Ordering::Greater => delivery.gain - 1,
                Ordering::Equal => target,
            };
            delivery.fade = (delivery.gain != target)
                .then(|| edge.checked_add(DriveClock::SAMPLE_EDGES))
                .flatten();
        }
        *self.stream = delivery;
        cache.record_audio(
            Time::drive(edge),
            self.pac.as_ref().unwrap().levels(),
            next.levels(),
        );
        cache.record_video(
            Time::drive(edge),
            self.pac.as_ref().unwrap().video(),
            next.video(),
        );
        *self.pac = Some(next);
        Ok(())
    }
}

fn stereo_pair(frame: &Frame, pair: u16) -> [i16; 2] {
    let i = usize::from(pair) * 4;
    [
        i16::from_le_bytes([frame.raw[i], frame.raw[i + 1]]),
        i16::from_le_bytes([frame.raw[i + 2], frame.raw[i + 3]]),
    ]
}
