//! Horizontal and vertical counters, externally forced sync, and line latches.

use super::{BXR, BYR, Beam, CR, DCR, HDR, HSR, MWR, Pixel, RCR, RasterTick, VCR, VDW, VPR, Vdc};
use crate::state::wire_fields;

pub(super) const NEVER: u64 = u64::MAX;

/// The first of `times` at or after `now`, or `NEVER`. An earlier time wraps
/// past the distance to `NEVER`.
pub(super) fn first_from<const N: usize>(now: u64, times: [u64; N]) -> u64 {
    now + times
        .into_iter()
        .fold(NEVER - now, |first, at| first.min(at.wrapping_sub(now)))
}

const HSW: u8 = 0;
const HDS: u8 = 1;
const HDW: u8 = 2;
const HDE: u8 = 3;
const VSW: u8 = 0;
const VDS: u8 = 1;
const VDISPLAY: u8 = 2;
const VDE: u8 = 3;

#[expect(
    clippy::struct_excessive_bools,
    reason = "Raster timing and event latches overlap independently"
)]
pub(super) struct Raster {
    synced: bool,
    now: u64,
    pub(super) divider: u8,
    h: u16,
    line: u16,
    h_phase: u8,
    h_origin: u64,
    dma_origin: u64,
    h_edge: u64,
    hsr: u16,
    hdr: u16,
    v_phase: u8,
    v_remaining: u16,
    vpr: u16,
    vdw: u16,
    vcr: u8,
    pub(super) mwr: u8,
    relative: u16,
    picture: bool,
    x: u16,
    pub(super) burst: bool,
    pub(super) layers: u8,
    pub(super) dma_window: bool,
    had_vblank: bool,
    vblank: bool,
    compare_pending: bool,
    advance_vertical: bool,
    byr_reload: bool,
    pub(super) bx: u16,
    pub(super) by: u16,
    last_byr: u64,
    last_bxr: u64,
    byr_at: u64,
    bxr_at: u64,
    irq_at: u64,
    render_at: u64,
    render_end: u64,
    rcr_at: u64,
}

wire_fields!(Raster {
    synced: bool,
    now: u64,
    divider: u8,
    h: u16,
    line: u16,
    h_phase: u8,
    h_origin: u64,
    dma_origin: u64,
    h_edge: u64,
    hsr: u16,
    hdr: u16,
    v_phase: u8,
    v_remaining: u16,
    vpr: u16,
    vdw: u16,
    vcr: u8,
    mwr: u8,
    relative: u16,
    picture: bool,
    x: u16,
    burst: bool,
    layers: u8,
    dma_window: bool,
    had_vblank: bool,
    vblank: bool,
    compare_pending: bool,
    advance_vertical: bool,
    byr_reload: bool,
    bx: u16,
    by: u16,
    last_byr: u64,
    last_bxr: u64,
    byr_at: u64,
    bxr_at: u64,
    irq_at: u64,
    render_at: u64,
    render_end: u64,
    rcr_at: u64,
});

impl Default for Raster {
    fn default() -> Self {
        Self {
            synced: false,
            now: 0,
            divider: 4,
            h: 0,
            line: 0,
            h_phase: HSW,
            h_origin: 0,
            dma_origin: 0,
            h_edge: NEVER,
            hsr: 0,
            hdr: 0x1f,
            v_phase: VSW,
            v_remaining: 0,
            vpr: 0,
            vdw: 239,
            vcr: 0,
            mwr: 0,
            relative: 0,
            picture: false,
            x: 0,
            burst: false,
            layers: 0,
            dma_window: false,
            had_vblank: false,
            vblank: false,
            compare_pending: false,
            advance_vertical: false,
            byr_reload: false,
            bx: 0,
            by: 0,
            last_byr: NEVER,
            last_bxr: NEVER,
            byr_at: NEVER,
            bxr_at: NEVER,
            irq_at: NEVER,
            render_at: NEVER,
            render_end: NEVER,
            rcr_at: NEVER,
        }
    }
}

impl Raster {
    pub(super) fn valid(&self) -> bool {
        let pending = [
            self.h_edge,
            self.byr_at,
            self.bxr_at,
            self.irq_at,
            self.render_at,
            self.rcr_at,
        ];
        let latches = [self.last_byr, self.last_bxr];
        (2..=4).contains(&self.divider)
            && self.h_phase <= HDE
            && self.v_phase <= VDE
            && self.hsr & !0x7f1f == 0
            && self.hdr & !0x7f7f == 0
            && self.vpr & !0xff1f == 0
            && self.vdw <= 511
            && self.x <= 1024
            && self.layers & !0xc0 == 0
            && self.bx <= 1023
            && self.by <= 511
            && u64::from(self.h) <= self.now
            && self.now < NEVER - u64::from(u16::MAX)
            && self.h_origin <= self.now
            && self.dma_origin <= self.now
            && pending
                .into_iter()
                .all(|t| t == NEVER || (t > self.now && u16::try_from(t - self.now).is_ok()))
            && latches.into_iter().all(|t| t == NEVER || t <= self.now)
            && (self.render_at == NEVER || self.render_at < self.render_end)
            && (self.rcr_at == NEVER || self.compare_pending)
    }

    pub(super) const fn now(&self) -> u64 {
        self.now
    }

    /// First raster edge that can raise an interrupt or schedule one.
    pub(super) fn irq_quiet_until(&self) -> Option<u64> {
        self.synced
            .then(|| self.h_edge.min(self.irq_at).min(self.rcr_at))
    }

    /// First scheduled raster edge at or after `now`.
    pub(super) fn next_event_from(&self, now: u64) -> u64 {
        first_from(
            now,
            [
                self.h_edge,
                self.byr_at,
                self.bxr_at,
                self.irq_at,
                self.render_at,
                self.rcr_at,
            ],
        )
    }

    pub(super) const fn synced(&self) -> bool {
        self.synced
    }

    /// Earliest pending raster event, `NEVER` if none.
    pub(super) fn next_event(&self) -> u64 {
        self.h_edge
            .min(self.byr_at)
            .min(self.bxr_at)
            .min(self.irq_at)
            .min(self.render_at)
            .min(self.rcr_at)
    }

    /// Earliest event that can raise an interrupt or schedule one that does.
    pub(super) fn next_interrupt(&self) -> u64 {
        self.h_edge.min(self.irq_at).min(self.rcr_at)
    }

    pub(super) const fn picture_started(&self) -> bool {
        self.h_phase == HDW && self.picture
    }

    pub(super) fn follow_to(&mut self, first: RasterTick, offset: u16) {
        self.now = first.master + u64::from(offset);
        self.h = first.h + offset;
        self.line = first.line;
        self.divider = first.divider;
    }

    pub(super) fn follow(&mut self, edges: u16, divider: u8) {
        self.now += u64::from(edges);
        self.h += edges;
        self.divider = divider;
    }

    pub(super) const fn relative(&self) -> u16 {
        self.relative
    }

    pub(super) const fn vdisplay(&self) -> bool {
        self.v_phase == VDISPLAY
    }

    pub(super) fn beam(&self) -> Beam {
        Beam {
            master: self.synced.then_some(self.now),
            h: self.h,
            line: self.line,
            picture_x: (self.h_phase == HDW && self.picture).then_some(self.x.saturating_sub(1)),
            relative_line: self.relative,
            vertical_display: self.vdisplay(),
        }
    }

    pub(super) fn dma_hsw_blocked(&self, now: u64, divider: u8) -> bool {
        self.h_phase == HSW && now - self.dma_origin <= 8 * u64::from(divider)
    }

    const fn hds_dots(&self) -> u16 {
        8 * ((self.hsr >> 8) + 1)
    }

    const fn hdw_dots(&self) -> u16 {
        8 * ((self.hdr & 0x7f) + 1)
    }

    fn hsw_slot_blocked(&self) -> bool {
        self.h_phase == HSW && self.now - self.h_origin < 8 * u64::from(self.divider)
    }
}

impl Vdc {
    /// Clock the chip through one externally supplied master edge, returning
    /// the video-bus sample if a dot starts. Bus completions happen before
    /// raster events. CPU effects follow this call, per ADR-0033.
    pub fn clock(&mut self, tick: RasterTick) -> Option<Pixel> {
        self.clock_bus(tick, false)
    }

    /// Clock the chip and record transfers. Populated writes are always
    /// available in `bus_transfers`. Enable reads for bus tracing.
    pub fn clock_bus(&mut self, tick: RasterTick, observe_reads: bool) -> Option<Pixel> {
        self.transfer_count = 0;
        self.observe_reads = observe_reads;
        let synced = self.s.raster.synced;
        self.clock_memory(tick, 3);
        self.update_position(tick);
        if tick.h == 0 || !synced {
            self.line_start(tick, None);
        } else {
            self.clock_raster(tick);
        }
        tick.dot.then(|| self.dot())
    }

    /// Clock a PC-FX VDC. The board applies external sync after both dots.
    pub fn clock_pcfx(&mut self, tick: RasterTick, sync_edge: bool) -> Option<Pixel> {
        self.transfer_count = 0;
        self.observe_reads = false;
        self.clock_memory(tick, tick.divider);
        if !self.s.raster.synced {
            self.pcfx_vsync();
        }
        self.update_position(tick);
        self.s.raster.synced = true;
        if !sync_edge {
            self.clock_raster(tick);
        }
        tick.dot.then(|| self.dot())
    }

    /// Assert the encoder's HSYNC. HDS starts eight dots after the pulse
    /// ends, which puts the display of `HSR = 0202` on KING dot 0 at 5 MHz.
    /// The deadline is exact even when it is off the VDC dot grid.
    pub fn pcfx_hsync(&mut self, tick: RasterTick, clocks: u16) {
        // A full-width display ends on this clock. Finish it first, or the
        // pulse would count as cutting it short and delay the sprite fetch.
        if self.s.raster.h_edge == tick.master {
            self.horizontal_edge(tick);
        }
        self.line_start(tick, Some(clocks + 8 * u16::from(tick.divider)));
    }

    /// Release the encoder's HSYNC after the edge's dot.
    pub fn pcfx_hsync_end(&mut self, tick: RasterTick) {
        self.clock_raster(tick);
    }

    /// Assert the encoder's VSYNC at its raster wrap.
    pub fn pcfx_vsync(&mut self) {
        self.s.raster.had_vblank = false;
        self.s.raster.layers = self.s.regs[CR].to_le_bytes()[0] & 0xc0;
        self.s.raster.burst = self.s.raster.layers == 0;
        self.enter_vsw();
    }

    fn clock_memory(&mut self, tick: RasterTick, clocks: u8) {
        if self.s.raster.synced {
            let dma_owns = self.s.transfer.dma();
            let cpu_due = tick.service && self.s.transfer.busy();
            let cpu_slot = cpu_due && self.s.transfer.cpu_delay() <= 1 && self.cpu_slot(dma_owns);
            self.finish_render_work(tick);
            if tick.service && dma_owns {
                self.service_dma(tick, clocks);
            }
            if cpu_due {
                self.service_cpu(cpu_slot);
            }
        }
    }

    pub(super) fn update_position(&mut self, tick: RasterTick) {
        self.s.raster.now = tick.master;
        self.s.raster.divider = tick.divider;
        self.s.raster.h = tick.h;
        self.s.raster.line = tick.line;
    }

    fn clock_raster(&mut self, tick: RasterTick) {
        if self.s.raster.h_edge == tick.master {
            self.horizontal_edge(tick);
        }
        self.raster_events(tick);
    }

    fn cpu_slot(&self, dma_owns: bool) -> bool {
        let r = &self.s.raster;
        if self.s.render.bg.live() {
            return self.s.render.bg.cpu_slot(r.mwr);
        }
        if r.hsw_slot_blocked() {
            return false;
        }
        if r.vdisplay()
            && !r.burst
            && r.layers & 0x40 != 0
            && self.s.render.sprite_slot_reserved(r.now)
        {
            return false;
        }
        !dma_owns && (r.h / u16::from(r.divider)) & 1 == 0
    }

    fn line_start(&mut self, tick: RasterTick, sync_clocks: Option<u16>) {
        if self.s.raster.synced {
            if self.s.raster.compare_pending {
                self.advance_raster_counter();
            } else if self.s.raster.advance_vertical {
                self.advance_vertical();
            }
            if self.s.raster.h_phase == HDW && self.s.render.next_cells.len != 0 {
                self.s.render.start_sprite_fetch(
                    tick.master + 36 * u64::from(tick.divider),
                    tick.divider,
                    self.s.raster.mwr,
                );
            }
        }
        let r = &mut self.s.raster;
        r.synced = true;
        r.advance_vertical = false;
        r.last_byr = NEVER;
        r.last_bxr = NEVER;
        r.rcr_at = NEVER;
        if tick.frame_start {
            r.had_vblank = false;
            r.layers = self.s.regs[CR].to_le_bytes()[0] & 0xc0;
            r.burst = r.layers == 0;
        }
        self.s.render.end_line();
        let dots = if tick.sync_dots == 0 {
            8 * ((r.hsr & 31) + 1)
        } else {
            u16::from(tick.sync_dots)
        };
        let clocks = sync_clocks.unwrap_or(dots * u16::from(tick.divider));
        self.start_hsw(tick, u64::from(clocks), true);
        self.raster_events(tick);
        if tick.vertical_sync {
            self.enter_vsw();
        }
        if tick.fallback_vblank && !self.s.raster.had_vblank {
            self.queue_vblank();
        }
    }

    fn start_hsw(&mut self, tick: RasterTick, clocks: u64, external: bool) {
        let r = &mut self.s.raster;
        let now = tick.master;
        let d = u64::from(tick.divider);
        if !external || r.h_phase != HSW || r.h_edge == NEVER {
            r.dma_origin = now;
        }
        r.h_phase = HSW;
        r.h_origin = now;
        r.h_edge = now + clocks;
        r.hsr = self.s.regs[HSR];
        r.hdr = self.s.regs[HDR];
        r.byr_at = NEVER;
        r.bxr_at = NEVER;
        r.irq_at = NEVER;
        r.render_at = NEVER;
        let display = r.h_edge + u64::from(r.hds_dots()) * d;
        let line_end = now + u64::from(tick.line_clocks - tick.h);
        if display.saturating_sub(24 * d) >= line_end {
            return;
        }
        if r.vdisplay() {
            r.byr_at = display.saturating_sub(34 * d).max(now);
            r.bxr_at = display.saturating_sub(32 * d).max(now);
        }
        let irq_lead = if r.vdisplay() { 26 } else { 25 };
        r.irq_at = display.saturating_sub(irq_lead * d).max(now);
        r.render_at = display.saturating_sub(16 * d).max(now);
        r.render_end = display + u64::from(r.hdw_dots()) * d;
    }

    fn horizontal_edge(&mut self, tick: RasterTick) {
        let r = &mut self.s.raster;
        let now = tick.master;
        let d = u64::from(tick.divider);
        match r.h_phase {
            HSW => {
                r.h_phase = HDS;
                r.h_edge = now + u64::from(r.hds_dots()) * d;
            }
            HDS => {
                r.h_phase = HDW;
                let width = r.hdw_dots();
                r.h_edge = now + u64::from(width) * d;
                r.picture = r.vdisplay() && !r.burst;
                r.x = 0;
                r.compare_pending = true;
                r.advance_vertical = true;
                if width >= 16 {
                    r.rcr_at = r.h_edge - 14 * d - 1;
                }
            }
            HDW => {
                r.h_phase = HDE;
                r.h_edge = now + 8 * u64::from((r.hdr >> 8) + 1) * d;
                if !self.s.render.bg.live() {
                    self.s.render.start_sprite_fetch(now, tick.divider, r.mwr);
                }
            }
            _ => self.start_hsw(tick, 8 * u64::from((self.s.raster.hsr & 31) + 1) * d, false),
        }
    }

    fn raster_events(&mut self, tick: RasterTick) {
        let now = tick.master;
        if self.s.raster.byr_at == now {
            self.s.raster.byr_at = NEVER;
            self.s.raster.last_byr = now;
            self.s.raster.advance_vertical = true;
            self.apply_y();
            self.apply_layers();
        }
        if self.s.raster.bxr_at == now {
            self.s.raster.bxr_at = NEVER;
            self.s.raster.last_bxr = now;
            self.s.raster.bx = self.s.regs[BXR];
        }
        if self.s.raster.irq_at == now {
            self.s.raster.irq_at = NEVER;
            self.deliver_hds();
        }
        if self.s.raster.render_at == now {
            self.s.raster.render_at = NEVER;
            self.start_render_work(tick, self.s.raster.render_end, self.s.raster.relative);
        }
        if self.s.raster.rcr_at == now {
            self.s.raster.rcr_at = NEVER;
            self.advance_raster_counter();
        }
    }

    fn apply_layers(&mut self) {
        if !self.s.raster.burst {
            self.s.raster.layers = self.s.regs[CR].to_le_bytes()[0] & 0xc0;
        }
    }

    fn apply_y(&mut self) {
        let r = &mut self.s.raster;
        if r.relative == 0 {
            r.by = self.s.regs[BYR];
        } else {
            if r.byr_reload {
                r.by = self.s.regs[BYR];
                r.byr_reload = false;
            }
            r.by = (r.by + 1) & 511;
        }
    }

    pub(super) fn scroll_write(&mut self, index: usize) {
        let r = &mut self.s.raster;
        let now = u64::from(r.h);
        let line_start = r.now - now;
        let d = u64::from(r.divider);
        if index == BYR {
            r.byr_reload = true;
        }
        let latch = if index == BXR { r.last_bxr } else { r.last_byr };
        if latch == NEVER {
            return;
        }
        let latch = latch - line_start;
        let base = latch / d * d;
        if base < now && now < base + d.div_ceil(2) {
            match index {
                BYR => self.apply_y(),
                BXR => r.bx = self.s.regs[BXR],
                _ => self.apply_layers(),
            }
        }
    }

    fn enter_vsw(&mut self) {
        let r = &mut self.s.raster;
        r.v_phase = VSW;
        r.vpr = self.s.regs[VPR];
        r.vdw = self.s.regs[VDW];
        r.vcr = self.s.regs[VCR].to_le_bytes()[0];
        r.mwr = self.s.regs[MWR].to_le_bytes()[0];
        r.v_remaining = (r.vpr & 31) + 1;
    }

    fn advance_vertical(&mut self) {
        let r = &mut self.s.raster;
        r.advance_vertical = false;
        r.v_remaining = r.v_remaining.wrapping_sub(1);
        if r.v_remaining != 0 {
            return;
        }
        match r.v_phase {
            VSW => {
                r.v_phase = VDS;
                r.v_remaining = (r.vpr >> 8) + 2;
            }
            VDS => {
                r.v_phase = VDISPLAY;
                r.v_remaining = r.vdw + 1;
                r.relative = 0;
                r.dma_window = false;
            }
            VDISPLAY => {
                r.v_phase = VDE;
                r.v_remaining = u16::from(r.vcr);
                self.queue_vblank();
            }
            _ => self.enter_vsw(),
        }
    }

    fn advance_raster_counter(&mut self) {
        self.s.raster.compare_pending = false;
        self.s.raster.relative = self.s.raster.relative.wrapping_add(1);
        self.advance_vertical();
        let operand = self.s.regs[RCR].checked_sub(0x40);
        self.raise(
            2,
            self.s.regs[CR] & 4 != 0 && operand == Some(self.s.raster.relative),
        );
    }

    fn queue_vblank(&mut self) {
        self.s.raster.had_vblank = true;
        self.s.raster.vblank = true;
    }

    fn deliver_hds(&mut self) {
        if self.s.render.take_overflow() {
            self.raise(1, self.s.regs[CR] & 2 != 0);
        }
        if self.s.raster.vblank {
            self.s.raster.vblank = false;
            self.s.raster.dma_window = true;
            self.raise(5, self.s.regs[CR] & 8 != 0);
            if self.s.transfer.sat_armed || self.s.regs[DCR] & 16 != 0 {
                self.s.transfer.sat_armed = false;
                self.s.transfer.sat_running = true;
                self.s.transfer.sat_offset = 0;
                self.s.transfer.sat_credit = 0;
            }
        }
    }

    pub(super) fn dot(&mut self) -> Pixel {
        let r = &mut self.s.raster;
        if !r.picture_started() {
            return Pixel::BORDER;
        }
        let x = r.x;
        r.x = (x + 1).min(1024);
        self.mix_dot(x)
    }
}

#[cfg(test)]
mod tests {
    use super::{NEVER, first_from};

    #[test]
    fn first_from_skips_earlier_times() {
        assert_eq!(first_from(5, [4, 9, 7, 0]), 7);
        assert_eq!(first_from(5, [5, NEVER]), 5);
        assert_eq!(first_from(5, [4, NEVER, 0]), NEVER);
        assert_eq!(first_from(0, [NEVER, 0]), 0);
    }
}
