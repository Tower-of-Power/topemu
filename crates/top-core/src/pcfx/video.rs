// SPDX-License-Identifier: MPL-2.0
//! Encoder and VDC board clocks, and the per-dot input seam for a board part.

use top_bus::{
    av::{FrameSink, Parity, SourceId},
    pcfx_events::{PcfxBeam, PcfxEventKind},
};
use top_huc6270::RasterTick;
use top_huc6272::BgPixel;
use top_state::Pod;
use top_time::PcfxTimebase;

use super::{
    Q,
    bus::BoardBus,
    huc6261::{
        ACTIVE_CLOCKS, Huc6261, Huc6261State, KingBg, KingPixel, LINE_CLOCKS, LONG_FIELD_LINES,
        LineEvent, RASTER_STEP_CLOCK, RainbowPixel, SHORT_FIELD_LINES, VdcPixel, Yuv,
    },
};

pub(super) const CLOCK_PATH: [u8; 4] = *b"VID0";
pub(super) const CLOCK_CHUNK: [u8; 4] = *b"FXVC";
const LINE: u64 = PcfxTimebase::LINE;
/// Dots in the longest run between two line events, rounded up.
const SPAN_DOTS: usize = 352;

#[derive(Clone, Copy, Pod)]
pub(super) struct VideoClock {
    #[id(1)]
    pub reset: u64,
    #[id(2)]
    last_encoder: u64,
    #[id(3)]
    pub index: u64,
    #[id(4)]
    pub wrap: u64,
    #[id(5)]
    pub(super) opened: u64,
    #[id(6)]
    pub dot: [u64; 2],
}

impl VideoClock {
    pub fn new(at: u64, index: u64) -> Self {
        Self {
            reset: at,
            last_encoder: at,
            index,
            wrap: at + u64::from(LONG_FIELD_LINES - 1) * LINE + Q,
            opened: at,
            dot: [at + 4 * Q; 2],
        }
    }

    pub fn next_encoder(self, encoder: &Huc6261) -> u64 {
        self.last_encoder + Q * u64::from(encoder.clocks_to_next_edge())
    }

    pub fn position(self, at: u64) -> u16 {
        let clock = (at - self.reset) / Q;
        narrow((clock + u64::from(RASTER_STEP_CLOCK - 1)) % u64::from(LINE_CLOCKS))
    }

    pub fn valid(self, cut: u64, encoder: &Huc6261State) -> bool {
        if self.reset > self.last_encoder
            || self.reset > self.opened
            || self.opened > self.last_encoder
            || self.last_encoder > cut
            || (self.last_encoder == cut && self.reset != cut)
            || self.reset % Q != 0
            || self.last_encoder % Q != 0
            || self.opened % Q != 0
            || self.index > cut
        {
            return false;
        }
        let (position, raster, lines, next, dot) = encoder.board_phase();
        let elapsed = (self.last_encoder - self.reset) / Q;
        let raster_steps = if self.opened == self.reset {
            elapsed.div_ceil(u64::from(LINE_CLOCKS))
        } else {
            if (self.opened - self.reset) % LINE != Q {
                return false;
            }
            (self.last_encoder - self.opened) / LINE
        };
        let wrap = if self.opened == self.reset {
            self.reset + Q + u64::from(LONG_FIELD_LINES - 1) * LINE
        } else {
            self.opened + u64::from(lines) * LINE
        };
        position == self.position(self.last_encoder)
            && u64::from(raster) == raster_steps
            && self.wrap == wrap
            && self.wrap >= cut
            && self.last_encoder + u64::from(next) * Q >= cut
            && self.dot == [self.last_encoder + u64::from(dot) * Q; 2]
    }
}

fn narrow(value: u64) -> u16 {
    let [a, b, ..] = value.to_le_bytes();
    u16::from_le_bytes([a, b])
}

pub(super) fn next_field(encoder: &Huc6261) -> (u64, Parity) {
    let control = encoder.peek_register(0);
    let interlace = control & 2 != 0;
    let odd = if interlace {
        !(encoder.interlaced() && encoder.odd_field())
    } else {
        control & 1 != 0
    };
    let lines = if odd {
        SHORT_FIELD_LINES
    } else {
        LONG_FIELD_LINES
    };
    let parity = match (interlace, odd) {
        (false, _) => Parity::Progressive,
        (true, false) => Parity::Even,
        (true, true) => Parity::Odd,
    };
    (u64::from(lines) * LINE, parity)
}

impl BoardBus {
    // The VDC engines need whole-clock raster edges even between dots. A
    // service quantum is due independently for each port's attached chip.
    pub(super) fn video_edge(
        &mut self,
        at: u64,
        sink: &mut impl FrameSink,
        mut observe: Option<&mut impl FnMut(PcfxBeam, PcfxEventKind)>,
    ) -> Option<LineEvent> {
        let position = u64::from(self.video.position(at));
        let divider = self.encoder.dot_divider();
        let hsync_end = u64::from(self.encoder.hsync_end());
        let tick = self.raster_tick(at);
        let sync = position == u64::from(ACTIVE_CLOCKS) || position == hsync_end;
        let dots = core::array::from_fn::<_, 2, _>(|i| {
            let due = self.video.dot[i] == at;
            if due {
                self.video.dot[i] += u64::from(divider) * Q;
            }
            self.vdc[i]
                .clock_pcfx(
                    RasterTick {
                        service: due,
                        dot: due,
                        ..tick
                    },
                    sync,
                )
                .map_or(VdcPixel::TRANSPARENT, |pixel| {
                    VdcPixel::from_bits(pixel.index())
                })
        });
        // VDC memory work precedes the encoder step, including on the raster edge.
        if let Some(emit) = observe.as_mut() {
            let beam = self.event_beam_before_video(at);
            self.vdc_dma_events(|event| emit(beam, event));
        }
        if self.video.next_encoder(&self.encoder) != at {
            return None;
        }
        self.video.last_encoder = at;
        let edges = self.encoder.step();
        let aurora = self
            .fxga
            .as_mut()
            .and_then(|fxga| fxga.video_edge(&self.encoder, edges.dot));
        if edges.dot {
            let lower = aurora.unwrap_or(dots[0]);
            self.encoder.vdc_dot(lower, dots[1]);
        }
        match edges.line? {
            LineEvent::Start => self.latch_video(at, observe),
            LineEvent::HBlank => {
                self.encoder.emit_line(
                    SourceId::PcfxMixer.pixel_tag(),
                    at - u64::from(ACTIVE_CLOCKS) * Q,
                    Q,
                    sink,
                );
                let clocks = narrow(hsync_end - u64::from(ACTIVE_CLOCKS));
                for chip in &mut self.vdc {
                    chip.pcfx_hsync(tick, clocks);
                }
            }
            LineEvent::HsyncEnd => {
                for chip in &mut self.vdc {
                    chip.pcfx_hsync_end(tick);
                }
            }
            LineEvent::Raster(raster) => {
                self.king.board_raster(raster, !self.encoder.odd_field());
                if raster == 0 {
                    self.video.index += 1;
                    self.video.opened = at;
                    self.video.wrap = at + u64::from(self.encoder.field_lines()) * LINE;
                    for chip in &mut self.vdc {
                        chip.pcfx_vsync();
                    }
                }
            }
        }
        edges.line
    }

    /// The VDCs' view of clock `at`, with no dot or service due.
    fn raster_tick(&self, at: u64) -> RasterTick {
        let position = u64::from(self.video.position(at));
        let divider = self.encoder.dot_divider().to_le_bytes()[0];
        RasterTick {
            master: vdc_clock(at),
            h: narrow((position + u64::from(LINE_CLOCKS - ACTIVE_CLOCKS)) % u64::from(LINE_CLOCKS)),
            line: self.encoder.raster(),
            line_clocks: narrow(u64::from(LINE_CLOCKS)),
            frame_lines: narrow(u64::from(self.encoder.field_lines())),
            divider,
            sync_dots: 0,
            frame_start: false,
            // `pcfx_vsync` applies the asserting edge at the raster wrap. Holding the
            // level here would restart VSW on each line of the pulse.
            vertical_sync: false,
            fallback_vblank: false,
            service: false,
            dot: false,
        }
    }

    /// First edge of the video chips that the board has to visit: a line event
    /// or a clock that could raise a VDC interrupt.
    pub(super) fn video_quiet_until(&self) -> u64 {
        let line = self.video.last_encoder + Q * u64::from(self.encoder.clocks_to_line_event());
        self.vdc.iter().fold(line, |until, chip| {
            let clock = chip
                .irq_quiet_until()
                .saturating_sub(u64::from(LINE_CLOCKS));
            until.min(clock.saturating_mul(Q))
        })
    }

    /// Run the video chips through `clocks` edges from `at`, all before
    /// [`BoardBus::video_quiet_until`].
    pub(super) fn video_span(&mut self, at: u64, clocks: u16) {
        let tick = self.raster_tick(at);
        let mut dots = [[VdcPixel::TRANSPARENT; SPAN_DOTS]; 2];
        let mut count = 0;
        for ((chip, dot), out) in self.vdc.iter_mut().zip(&mut self.video.dot).zip(&mut dots) {
            let mut next = vdc_clock(*dot);
            let mut slots = out.iter_mut();
            chip.run_pcfx(tick, clocks, &mut next, |pixel| {
                if let Some(slot) = slots.next() {
                    *slot = VdcPixel::from_bits(pixel.index());
                }
            });
            count = SPAN_DOTS - slots.len();
            *dot = (next - u64::from(LINE_CLOCKS)) * Q;
        }
        let run = self.encoder.run_dots(&dots[0][..count], &dots[1][..count]);
        self.video.last_encoder += Q * u64::from(run);
    }

    fn latch_video(&mut self, at: u64, observe: Option<&mut impl FnMut(PcfxBeam, PcfxEventKind)>) {
        let raster = self.encoder.raster();
        self.king.board_rainbow(raster, &mut self.rainbow);
        if let Some(emit) = observe {
            let beam = self.event_beam(at);
            let decoder = self.rainbow.0.decoder_view();
            if raster != 262 && decoder.window_remaining == 16 {
                emit(
                    beam,
                    PcfxEventKind::RainbowBlock {
                        marker: decoder.block_type,
                        phase: decoder.phase as u8,
                    },
                );
            }
            self.king.board_latch_line_observed(Some(&mut |fetch| {
                emit(
                    beam,
                    PcfxEventKind::Microprogram {
                        fetch_dot: fetch.dot,
                        slot: fetch.slot,
                        instruction: fetch.instruction,
                        word: fetch.address.map(super::events::word_address),
                        bank_matches: fetch.bank_matches,
                    },
                );
            }));
        } else {
            self.king.board_latch_line();
        }
        let rainbow = if raster == 262 {
            [RainbowPixel::Transparent; 256]
        } else {
            self.rainbow.0.take_line().map(|pixel| match pixel {
                top_huc6271::Pixel::Transparent => RainbowPixel::Transparent,
                top_huc6271::Pixel::Palette(index) => RainbowPixel::Indexed(index),
                top_huc6271::Pixel::Yuv { y, u, v } => RainbowPixel::Direct(Yuv::new(y, u, v)),
            })
        };
        let mut king = [KingPixel::Transparent; 256];
        self.king.front_line(|x, layer, pixel| {
            let bg = [KingBg::Bg0, KingBg::Bg1, KingBg::Bg2, KingBg::Bg3][layer];
            king[x] = match pixel {
                BgPixel::Transparent => KingPixel::Transparent,
                BgPixel::Indexed(index) => KingPixel::Indexed { bg, index },
                BgPixel::Yuv { y, u, v } => KingPixel::Direct {
                    bg,
                    color: Yuv::new(y, u, v),
                },
            };
        });
        self.encoder.load_layers(&king, &rainbow);
    }
}

// The shared raster takes unsigned times and starts partway through a line.
pub(super) fn vdc_clock(at: u64) -> u64 {
    at / Q + u64::from(LINE_CLOCKS)
}

#[cfg(test)]
mod tests;
