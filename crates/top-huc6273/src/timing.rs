// SPDX-License-Identifier: MPL-2.0
//! Deterministic FIFO, macro, transform, pixel and sprite scheduling (G6).

use crate::{
    HuC6273, RetiredCommand,
    command::{Packet, Parser, Primitive},
    fifo::{CAPACITY, Fifo},
    geometry::{Polygon, clip_line, coincident_line, front_facing},
    pixel::{DisplayControl, ImageOp, SwapTrigger},
    regs::{CMDONE, CSE, FGST, GSTD, NTRM, PESYNC, RHIT, SPDONE, TESYNC},
    sprite::SpriteFlags,
    state::{FrontState, MacroDma},
};

const SWP: u16 = 1;
const PES: u16 = 1 << 7;

impl HuC6273 {
    /// Advance the chip by elapsed V810 machine cycles.
    /// Supply external sync and pixel events at their corresponding boundaries.
    pub fn advance(&mut self, cycles: u32) {
        self.advance_observed(cycles, |_| {});
    }

    /// Advance the chip and report the packets that retire during those cycles.
    pub fn advance_observed(&mut self, mut cycles: u32, mut retire: impl FnMut(RetiredCommand)) {
        while cycles != 0 {
            self.front.timing.irq_set = 0;
            self.front.timing.irq_override = false;
            if !self.has_clock_work() {
                break;
            }
            self.clock(&mut retire);
            cycles -= 1;
        }
    }

    fn has_clock_work(&self) -> bool {
        let t = &self.front.timing;
        t.recovery != 0
            || t.pixel_cycles != 0
            || t.clear_cycles != 0
            || t.clear_pending
            || t.sprite_cycles != 0
            || t.rhit_delay != 0
            || (!t.frame_stopped
                && ((self.front.macro_dma.active
                    && (self.front.macro_dma.words == 0 || self.front.fifo.free() != 0))
                    || (self.sprite.is_busy() && !self.memory_busy())
                    || (!t.hold_latched
                        && (t.te_cycles != 0
                            || self.front.fifo.free() != CAPACITY
                            || self
                                .front
                                .parser
                                .ready()
                                .is_some_and(|p| self.can_dispatch(p))))))
    }

    fn clock(&mut self, retire: &mut impl FnMut(RetiredCommand)) {
        self.tick_completion();
        if self.front.timing.recovery != 0 {
            self.front.timing.recovery -= 1;
            return;
        }
        if self.front.timing.frame_stopped {
            return;
        }
        self.tick_command(retire);
        self.tick_macro();
        self.tick_sprite();
    }

    fn tick_completion(&mut self) {
        let t = &mut self.front.timing;
        let mut causes = 0;
        if t.rhit_delay != 0 {
            t.rhit_delay -= 1;
            if t.rhit_delay == 0 {
                causes |= RHIT;
            }
        }
        t.clear_cycles = t.clear_cycles.saturating_sub(1);
        t.sprite_cycles = t.sprite_cycles.saturating_sub(1);
        if t.sprite_cycles == 0 && t.sprite_done {
            t.sprite_done = false;
            causes |= SPDONE;
        }
        t.pixel_cycles = t.pixel_cycles.saturating_sub(1);
        let readback = if t.pixel_cycles == 0 {
            t.rasterizer_busy = false;
            t.pending_readback.take()
        } else {
            None
        };
        if t.clear_pending && t.pixel_cycles == 0 && t.sprite_cycles == 0 {
            t.clear_pending = false;
            t.clear_cycles = self.pixel.clear_back(&mut self.texture).cycles;
        }
        self.raise(causes);
        if let Some(result) = readback {
            self.post_readback(result);
        }
    }

    fn tick_command(&mut self, retire: &mut impl FnMut(RetiredCommand)) {
        let t = &mut self.front.timing;
        if t.hold_latched {
            return;
        }
        t.te_cycles = t.te_cycles.saturating_sub(1);
        if t.te_cycles != 0 {
            return;
        }
        if self.front.parser.ready().is_none() {
            if let Some(word) = self.pop_fifo() {
                let ntrm = self.front.regs.mode & NTRM != 0;
                if self.front.parser.push(word, ntrm) {
                    self.raise(CSE);
                }
            }
        }
        let parser = self.front.parser;
        if let Some(packet) = parser.ready().filter(|&p| self.can_dispatch(p)) {
            if self.dispatch(packet) {
                retire(RetiredCommand {
                    opcode: packet.op,
                    option: packet.option,
                    words: packet.body.len().to_le_bytes()[0],
                    prefix: core::array::from_fn(|i| {
                        packet.body.get(i).copied().unwrap_or_default()
                    }),
                });
                self.front.parser.complete();
                self.front.timing.facets_issued = 0;
                self.front.timing.facet_ready = false;
            }
        }
    }

    fn can_dispatch(&self, packet: Packet<'_>) -> bool {
        let t = &self.front.timing;
        match (packet.op, packet.option) {
            (1..=4, _) if !t.facet_ready => true,
            (1..=4 | 6 | 7, _) | (10, 0) => {
                t.pixel_cycles == 0 && t.sprite_cycles == 0 && !self.memory_busy()
            }
            (9 | 13, 5) => t.pixel_cycles == 0 && !self.memory_busy(),
            (9 | 13..=15, _) => t.pixel_cycles == 0,
            _ => true,
        }
    }

    /// Returns true when the packet can retire.
    fn dispatch(&mut self, packet: Packet<'_>) -> bool {
        if !(packet.op == 10 && (3..=15).contains(&packet.option)) {
            self.front.te.end_sequence();
        }
        match (packet.op, packet.option) {
            (1..=4, _) => return self.primitive(packet),
            (8, option) => self.front.te.write(option, packet.body),
            (9, option) => {
                self.pixel.control_write(option, packet.body);
                if option == 3 && packet.body.first().is_some_and(|word| word & PES != 0) {
                    self.raise(PESYNC);
                }
            }
            (10, 2) => self.raise(TESYNC),
            (10, 1) if packet.body.is_empty() || packet.body.len() % 3 != 0 => self.raise(CSE),
            (10, 1 | 3..=15) => self.front.te.operation(packet.option, packet.body),
            (12, _) => {
                if let [address] = packet.body {
                    self.post_readback(self.front.te.read(*address));
                }
            }
            (13, option) => self.post_readback(self.pixel.control_read(option)),
            (14, entry) => {
                if let [color] = packet.body {
                    self.pixel.overlay_write(entry, *color & 0x0fff);
                }
            }
            (15, entry) => self.post_readback(self.pixel.overlay_read(entry)),
            (6 | 7, _) | (10, 0) => self.image(packet),
            _ => {}
        }
        true
    }

    fn primitive(&mut self, packet: Packet<'_>) -> bool {
        let Some(primitive) = Primitive::decode(packet) else {
            self.raise(CSE);
            return true;
        };
        let facet = usize::from(self.front.timing.facets_issued);
        if facet >= primitive.count {
            return true;
        }
        if !self.front.timing.facet_ready {
            self.front.timing.te_cycles =
                self.front
                    .te
                    .vertex_cost(primitive, facet, packet.shared_prefix);
            self.front.timing.facet_ready = true;
            return false;
        }
        let cycles = if primitive.triangles() {
            self.draw_triangle(primitive, packet, facet)
        } else {
            let vertices = self.front.te.project(primitive, packet.body, facet);
            self.draw_line(
                vertices.and_then(|v| clip_line(v, self.front.te.window())),
                primitive,
            )
        };
        self.front.timing.pixel_cycles = cycles;
        self.front.timing.rasterizer_busy = cycles != 0;
        self.front.timing.facets_issued += 1;
        self.front.timing.facet_ready = false;
        facet + 1 == primitive.count
    }

    fn draw_triangle(&mut self, primitive: Primitive, packet: Packet<'_>, facet: usize) -> u32 {
        let te = &self.front.te;
        let Some(vertices) = te.project(primitive, packet.body, facet) else {
            return 0;
        };
        if let Some(line) = coincident_line(vertices) {
            return if te.allow_coincident() {
                self.draw_line(clip_line(line, te.window()), primitive)
            } else {
                0
            };
        }
        if te.cull() && !front_facing(vertices, primitive.reverse_winding(facet, packet.strip_odd))
        {
            return 0;
        }
        let source = te.source(primitive);
        Polygon::from_triangle(vertices, te.window())
            .triangles()
            .fold(0_u32, |cycles, triangle| {
                cycles.saturating_add(
                    self.pixel
                        .triangle(&triangle, source, &mut self.texture)
                        .cycles,
                )
            })
    }

    fn draw_line(&mut self, line: Option<[crate::Vertex; 2]>, primitive: Primitive) -> u32 {
        line.map_or(0, |line| {
            self.pixel
                .line(&line, self.front.te.source(primitive), &mut self.texture)
                .cycles
        })
    }

    fn image(&mut self, packet: Packet<'_>) {
        let op = match (packet.op, packet.option) {
            (6, 0) => ImageOp::Put,
            (6, 1) => ImageOp::PutTexture,
            (6, 2) => ImageOp::PutWithDepth,
            (7, 0) => ImageOp::Read,
            (7, 1) => ImageOp::ReadTexture,
            _ => ImageOp::Fill,
        };
        if !image_length(op, packet.body) {
            self.raise(CSE);
            return;
        }
        let mut result = 0;
        let work = self
            .pixel
            .image(op, packet.body, &mut self.texture, &mut result);
        self.front.timing.pixel_cycles = work.cycles;
        if matches!(op, ImageOp::Read | ImageOp::ReadTexture) {
            if work.cycles == 0 {
                self.post_readback(result);
            } else {
                self.front.timing.pending_readback = Some(result);
            }
        }
    }

    pub(crate) fn start_sprites(&mut self) {
        if self.sprite.is_busy()
            || self.front.timing.sprite_cycles != 0
            || self.front.timing.frame_stopped
        {
            return;
        }
        let regs = &self.front.regs;
        let bank = u32::from((regs.sprite_hi >> 3) & 31);
        let index = u32::from(((regs.sprite_hi & 7) << 8) | (regs.sprite_lo >> 8));
        let count = (regs.sprite_hi & 0x0700) | (regs.sprite_lo & 0x00ff);
        self.sprite.start(bank * 65536 + index * 32, count);
        self.front.timing.sprite_cycles = 1;
    }

    fn tick_sprite(&mut self) {
        let t = &self.front.timing;
        if t.sprite_cycles != 0
            || t.pixel_cycles != 0
            || self.memory_busy()
            || !self.sprite.is_busy()
        {
            return;
        }
        let mode = self.front.regs.mode;
        let work = self.sprite.step(
            &mut self.pixel,
            &self.texture,
            SpriteFlags {
                force_visible: mode & GSTD != 0,
                force_ghost: mode & FGST != 0,
            },
        );
        self.front.timing.sprite_cycles = work.cycles.max(1);
        self.front.timing.sprite_done = !self.sprite.is_busy();
    }

    pub(crate) fn request_macro(&mut self) {
        if self.front.macro_dma.active {
            self.front.macro_dma.pending = true;
        } else {
            self.start_macro();
        }
    }

    fn start_macro(&mut self) {
        let regs = &self.front.regs;
        self.front.macro_dma = MacroDma {
            address: u32::from(regs.bank) * 65536 + u32::from(regs.macro_start & !1),
            words: regs.macro_count / 2,
            active: true,
            pending: false,
        };
    }

    fn tick_macro(&mut self) {
        let dma = self.front.macro_dma;
        if !dma.active {
            return;
        }
        if dma.words != 0 {
            let word = self.texture.read_packed(dma.address);
            if !self.push_fifo(word) {
                return;
            }
            self.front.macro_dma.address = (dma.address + 2) & self.straps.address_mask();
            self.front.macro_dma.words -= 1;
        }
        if self.front.macro_dma.words == 0 {
            self.front.macro_dma.active = false;
            self.raise(CMDONE);
            if dma.pending {
                self.start_macro();
            }
        }
    }

    pub(crate) fn hard_reset(&mut self) {
        self.front = FrontState::default();
        self.front.timing.recovery = 10;
        self.pixel.reset();
        self.sprite.reset();
    }

    pub(crate) fn restart(&mut self) {
        let conditions = self.fifo_conditions();
        self.front.fifo = Fifo::default();
        self.front.parser = Parser::default();
        self.front.te.end_sequence();
        self.front.macro_dma = MacroDma::default();
        let t = &mut self.front.timing;
        t.recovery = 6;
        t.hold_latched = self.front.regs.hold;
        t.frame_stopped = false;
        t.te_cycles = 0;
        t.pixel_cycles = 0;
        t.sprite_cycles = 0;
        t.facets_issued = 0;
        t.facet_ready = false;
        t.rasterizer_busy = false;
        t.pending_readback = None;
        t.sprite_done = false;
        self.sprite.restart();
        self.fifo_edges(conditions);
    }

    pub(crate) fn try_swap(&mut self, trigger: SwapTrigger) {
        let t = &mut self.front.timing;
        if t.clear_cycles != 0 || t.clear_pending {
            return;
        }
        if self
            .pixel
            .swap(DisplayControl(self.front.regs.display), trigger)
        {
            t.clear_pending = matches!((self.pixel.active_display().0 >> 9) & 3, 1 | 2);
            if trigger == SwapTrigger::FrameSync {
                t.frame_stopped = true;
                t.sprite_cycles = 0;
                t.sprite_done = false;
            }
        }
    }

    fn memory_busy(&self) -> bool {
        self.front.timing.clear_cycles != 0
            || self.front.timing.clear_pending
            || self.pixel.control_read(5) & SWP != 0
    }

    pub(crate) fn status(&self) -> u16 {
        let t = &self.front.timing;
        let dma = &self.front.macro_dma;
        let mut bits = self.front.regs.mode;
        for (set, bit) in [
            (dma.active, 12),
            (t.clear_cycles != 0 || t.clear_pending, 11),
            (t.vblank, 10),
            (t.vsync, 9),
            (dma.pending, 8),
            (t.rasterizer_busy && !t.frame_stopped, 7),
            (self.memory_busy(), 6),
            (self.sprite.is_busy() || t.sprite_cycles != 0, 5),
            (
                t.hold_latched || t.te_cycles != 0 || !self.front.parser.idle(),
                4,
            ),
            (t.pixel_cycles != 0, 3),
        ] {
            bits |= u16::from(set) << bit;
        }
        bits
    }

    pub(crate) fn diagnostics(&self) -> u16 {
        let t = &self.front.timing;
        let mut bits = u16::from(self.sprite.phase() & 7) << 8;
        for (set, bit) in [
            (self.sprite.active_drawing(), 11),
            (self.memory_busy(), 7),
            (self.memory_busy(), 6),
            (!t.facet_ready || t.te_cycles != 0, 5),
            (t.pixel_cycles == 0, 4),
            (t.te_cycles != 0, 3),
            (t.facet_ready && t.te_cycles == 0, 2),
            (t.facet_ready, 1),
            (
                self.front.parser.idle() && self.front.fifo.free() == CAPACITY,
                0,
            ),
        ] {
            bits |= u16::from(set) << bit;
        }
        bits
    }
}

fn image_length(op: ImageOp, data: &[u16]) -> bool {
    let (leading, stride) = match op {
        ImageOp::Put => (1, 1),
        ImageOp::PutTexture => (0, 1),
        ImageOp::PutWithDepth => (0, 2),
        _ => return true,
    };
    let Some([l, t, r, b, payload @ ..]) = data.get(leading..) else {
        return false;
    };
    let width = (r & 511).checked_sub(l & 511);
    let height = (b & 255).checked_sub(t & 255);
    width
        .zip(height)
        .is_some_and(|(w, h)| (usize::from(w) + 1) * (usize::from(h) + 1) * stride == payload.len())
}
