// SPDX-License-Identifier: MPL-2.0
//! Adapt accepted GBA observations and frozen chip state to debugger panels.

use alloc::{collections::VecDeque, vec::Vec};

use top_core::gba::{
    GbaCut, GbaDebugExt, GbaEvent, GbaWriter, Sound,
    debug::PeripheralEdge,
    sound::{MonitorPwm, SoundMonitor},
};
use top_host_api::{
    GbaAudioView, GbaDmaView, GbaEventsView, GbaGraphicsImage, GbaGraphicsRequest, GbaGraphicsView,
    GbaIoPanel, GbaPrefetchView, GbaRasterEvent, GbaRasterEventKind as Kind, GbaRasterField,
    GbaTimerView,
};

use super::{GbaSession, ProbeEvent};

const FIELD_LIMIT: usize = 3;
const EVENT_LIMIT: usize = 16_384;
const AUDIO_LIMIT: usize = 4096;

#[derive(Default)]
pub(super) struct RasterCapture {
    pub(super) enabled: bool,
    epoch: u64,
    fields: VecDeque<GbaRasterField>,
}

impl RasterCapture {
    pub(super) fn clear(&mut self) {
        self.fields.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(super) fn view(&self) -> GbaEventsView {
        GbaEventsView {
            epoch: self.epoch,
            fields: self.fields.iter().cloned().collect(),
        }
    }

    pub(super) fn observe(&mut self, number: u64, line: u8, cycle: u16, events: &[GbaEvent]) {
        if self
            .fields
            .back()
            .is_none_or(|field| field.number != number)
        {
            if self.fields.len() == FIELD_LIMIT {
                self.fields.pop_front();
            }
            self.fields.push_back(GbaRasterField {
                number,
                events: Vec::new(),
                dropped: 0,
            });
        }
        let Some(field) = self.fields.back_mut() else {
            return;
        };
        for &event in events {
            let at = event.at().into();
            let kinds = classify(event);
            for kind in kinds.into_iter().flatten() {
                if field.events.len() < EVENT_LIMIT {
                    field.events.push(GbaRasterEvent {
                        at,
                        line,
                        cycle,
                        kind,
                    });
                } else {
                    field.dropped += 1;
                }
            }
        }
    }
}

fn classify(event: GbaEvent) -> [Option<Kind>; 3] {
    let kind = match event {
        GbaEvent::Arm {
            committed: true,
            event:
                ProbeEvent::After {
                    addr,
                    pc,
                    data,
                    kind,
                    ..
                },
            ..
        } if kind.is_write() && (0x0400_0000..0x0400_0400).contains(&addr) => Kind::IoWrite {
            pc,
            address: addr,
            value: data,
        },
        GbaEvent::Beat(beat) => {
            let GbaWriter::Dma(channel) = beat.writer else {
                return [None; 3];
            };
            let write = beat.kind.is_write();
            let fifo = match (beat.address, write) {
                (0x0400_00a0, true) => Some(0),
                (0x0400_00a4, true) => Some(1),
                _ => None,
            };
            return [
                Some(Kind::Dma {
                    channel,
                    address: beat.address,
                    value: beat.data,
                    write,
                }),
                fifo.map(|fifo| Kind::FifoRefill {
                    fifo,
                    channel,
                    value: beat.data,
                }),
                None,
            ];
        }
        GbaEvent::IrqRequest { bits, .. } => Kind::Irq(bits),
        GbaEvent::Peripheral {
            kind: PeripheralEdge::HBlank,
            ..
        } => Kind::HBlank,
        GbaEvent::Peripheral {
            kind:
                PeripheralEdge::Timer {
                    channel,
                    fifo_requests,
                },
            ..
        } => {
            return [
                Some(Kind::Timer(channel)),
                (fifo_requests & 1 != 0).then_some(Kind::FifoRequest(0)),
                (fifo_requests & 2 != 0).then_some(Kind::FifoRequest(1)),
            ];
        }
        _ => return [None; 3],
    };
    [Some(kind), None, None]
}

#[derive(Default)]
pub(in crate::gba) struct AudioMonitor {
    pub(super) muted: u8,
    pub(super) solo: u8,
    mixer: Option<SoundMonitor>,
    cut: Option<GbaCut>,
    samples: VecDeque<top_core::gba::PcmSample>,
}

impl AudioMonitor {
    fn mask(&self) -> u8 {
        if self.solo == 0 {
            0x3f & !self.muted
        } else {
            self.solo
        }
    }

    pub(in crate::gba) fn active(&self) -> bool {
        self.mask() != 0x3f
    }

    pub(super) fn clear(&mut self) {
        self.mixer = None;
        self.cut = None;
        self.samples.clear();
    }

    pub(super) fn configure(&mut self, muted: u8, solo: u8) {
        let was_active = self.active();
        self.muted = muted & 0x3f;
        self.solo = solo & 0x3f;
        if was_active != self.active() {
            self.clear();
        }
    }

    pub(super) fn initialize(&mut self, sound: &Sound, cut: GbaCut) {
        if self.active() && self.cut != Some(cut) {
            self.samples.clear();
            self.mixer = Some(SoundMonitor::new(sound));
            self.cut = Some(cut);
        }
    }

    pub(super) fn retain(&mut self, cut: GbaCut) {
        if self.active() {
            self.cut = Some(cut);
        }
    }

    pub(super) fn advance(&mut self, at: GbaCut, sound: &Sound, pwm: Option<MonitorPwm>) {
        let mask = self.mask();
        if let Some(sample) = self
            .mixer
            .as_mut()
            .and_then(|mixer| mixer.advance(at, sound, pwm, mask))
        {
            if self.samples.len() == AUDIO_LIMIT {
                self.samples.pop_front();
            }
            self.samples.push_back(sample);
        }
    }

    pub(in crate::gba) fn overlay(&mut self, first: u64, pcm: &mut [[i16; 2]]) {
        let end = first.saturating_add(pcm.len() as u64);
        while self
            .samples
            .front()
            .is_some_and(|sample| sample.index < end)
        {
            if let Some(sample) = self.samples.pop_front()
                && let Some(offset) = sample
                    .index
                    .checked_sub(first)
                    .and_then(|offset| usize::try_from(offset).ok())
                && let Some(frame) = pcm.get_mut(offset)
            {
                *frame = sample.frame;
            }
        }
    }
}

fn image(
    width: u16,
    height: u16,
    mut pixel: impl FnMut(u16, u16) -> Option<u16>,
) -> GbaGraphicsImage {
    let mut colors = Vec::with_capacity(usize::from(width) * usize::from(height));
    for y in 0..height {
        colors.extend((0..width).map(|x| pixel(x, y)));
    }
    GbaGraphicsImage {
        width,
        height,
        colors,
    }
}

impl GbaSession {
    pub(super) fn graphics_panel(&self, request: GbaGraphicsRequest) -> GbaGraphicsView {
        let ppu = self.system.gba_ppu();
        let mut sprite = None;
        let mut object_cost = None;
        let image = match request {
            GbaGraphicsRequest::Tiles {
                block,
                depth8,
                obj,
                bank,
            } => {
                let bytes = if depth8 { 64 } else { 32 };
                let base = u32::from(block) * 0x4000 + if obj { 0x10000 } else { 0 };
                let valid =
                    block < 4 && (!obj || (ppu.object_tile_base()..0x18000).contains(&base));
                let palette = if depth8 { 0 } else { (bank & 15) * 16 };
                valid.then(|| {
                    image(128, if depth8 { 128 } else { 256 }, |x, y| {
                        let tile = u32::from(y / 8 * 16 + x / 8);
                        let index = ppu.tile_texel(
                            base + tile * bytes,
                            depth8,
                            x.to_le_bytes()[0] & 7,
                            y.to_le_bytes()[0] & 7,
                        )?;
                        Some(ppu.palette_color(obj, palette | index))
                    })
                })
            }
            GbaGraphicsRequest::Map(bg) => ppu.map_shape(bg).map(|(width, height, _)| {
                image(width * 8, height * 8, |x, y| ppu.map_color(bg, x, y))
            }),
            GbaGraphicsRequest::Bitmap(page) => ppu
                .bitmap_shape(page)
                .map(|(width, height)| image(width, height, |x, y| ppu.bitmap_color(page, x, y))),
            GbaGraphicsRequest::Sprite { index, line } => {
                object_cost = Some(ppu.object_line_cost(line.min(159)));
                ppu.sprite(index).map(|entry| {
                    sprite = Some(([entry.attr0, entry.attr1, entry.attr2], entry.matrix));
                    let (width, height) = entry.texture_size();
                    image(width.into(), height.into(), |x, y| {
                        ppu.sprite_color(entry, x.to_le_bytes()[0], y.to_le_bytes()[0])
                    })
                })
            }
            GbaGraphicsRequest::Palettes => Some(image(16, 32, |x, y| {
                Some(ppu.palette_color(y >= 16, ((y & 15) * 16 + x).to_le_bytes()[0]))
            })),
            GbaGraphicsRequest::Windows => Some(image(240, 160, |x, y| {
                let group = ppu.preview_window(x.to_le_bytes()[0], y.to_le_bytes()[0]);
                Some([0x6a60, 0x7d90, 0x2549, 0x2b3f, 0x4210][usize::from(group)])
            })),
            GbaGraphicsRequest::Layers(mask) => Some(GbaGraphicsImage {
                width: 240,
                height: 1,
                colors: ppu.preview_line(mask).into(),
            }),
        };
        GbaGraphicsView {
            registers: *ppu.display_registers(),
            raster: ppu.raster(),
            image,
            sprite,
            object_cost,
            obj_tile_base: ppu.object_tile_base(),
        }
    }

    pub(super) fn io_panel(&self) -> GbaIoPanel {
        use top_core::gba::{GbaDebugView, GbaRegion, Size};
        let engines = self.system.gba_engines();
        let GbaDebugView::Io(io) = self.debug_view(GbaRegion::Io) else {
            unreachable!()
        };
        let read = |offset| {
            let [lo, hi, ..] = io.read(offset, Size::Word).to_le_bytes();
            u16::from_le_bytes([lo, hi])
        };
        GbaIoPanel {
            ppu: *self.system.gba_ppu().display_registers(),
            line: self.system.gba_ppu().raster().0,
            keys: [read(0x130) & 0x03ff, read(0x132) & 0xc3ff],
            sio: [read(0x128), read(0x134)],
            sound: [
                read(0x80) & 0xff77,
                read(0x82) & 0x770f,
                read(0x84) & 0x008f,
                read(0x88) & 0xc3fe,
            ],
            ie: read(0x200),
            flags: read(0x202),
            ime: read(0x208),
            waitcnt: engines.waitcnt,
            prefetch: GbaPrefetchView {
                head: engines.prefetch_head,
                fill: engines.prefetch_fill,
                count: engines.prefetch_count,
                width: engines.prefetch_width,
                remaining: engines.prefetch_remaining,
                force_nonsequential: engines.prefetch_force_n,
            },
            dma: engines.dma.map(|ch| GbaDmaView {
                source: ch.source,
                destination: ch.destination,
                count: ch.count,
                control: ch.control,
                current_source: ch.current_source,
                current_destination: ch.current_destination,
                remaining: ch.remaining,
                ready: ch.ready,
                runnable: ch.runnable,
            }),
            dma_owner: engines.dma_owner,
            timers: engines
                .timers
                .map(|(counter, reload, control)| GbaTimerView {
                    counter,
                    reload,
                    control,
                }),
        }
    }

    pub(super) fn audio_panel(&self) -> GbaAudioView {
        let sound = self.system.gba_sound();
        let psg = sound.psg();
        let snapshot = psg.inspect();
        let stems = sound.stems();
        let [pulse1, pulse2, wave, noise] = stems.psg;
        let [fifo_a, fifo_b] = stems.direct.map(i16::from);
        let mix = self.debugger.as_ref().map(|mux| &mux.monitor);
        GbaAudioView {
            powered: snapshot.powered,
            next_step: snapshot.next_step,
            voices: crate::debug::gb_apu::voices(snapshot),
            wave: *psg.wave_banks(),
            wave_bank: (psg.peek_reg(0x70) >> 6) & 1,
            wave_position: snapshot.wave_position,
            wave_level: snapshot.wave_level,
            levels: [pulse1, pulse2, wave, noise, fifo_a, fifo_b],
            fifo: core::array::from_fn(|index| {
                let fifo = sound.fifo(index);
                (fifo.queued_words(), fifo.pipe_bytes())
            }),
            muted: mix.map_or(0, |mix| mix.muted),
            solo: mix.map_or(0, |mix| mix.solo),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_and_both_fifo_requests_share_their_exact_raster_cycle() {
        let mut capture = RasterCapture::default();
        let at = GbaCut::new(987_375);
        capture.observe(
            18,
            19,
            1007,
            &[GbaEvent::Peripheral {
                at,
                kind: PeripheralEdge::Timer {
                    channel: 1,
                    fifo_requests: 3,
                },
            }],
        );
        let view = capture.view();
        assert_eq!(view.fields[0].number, 18);
        let events = &view.fields[0].events;
        assert_eq!(
            events.iter().map(|event| event.kind).collect::<Vec<_>>(),
            [Kind::Timer(1), Kind::FifoRequest(0), Kind::FifoRequest(1)]
        );
        assert!(
            events
                .iter()
                .all(|event| event.line == 19 && event.cycle == 1007 && event.at == at.into())
        );
        capture.clear();
        assert_ne!(capture.view().epoch, view.epoch);
        assert!(capture.view().fields.is_empty());
    }
}
