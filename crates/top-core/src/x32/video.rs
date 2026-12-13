// SPDX-License-Identifier: MPL-2.0
//! MARS VDP. See system.md, "VDP, framebuffers and composition".
mod scanout;
pub(crate) use scanout::Capture;
use top_bus::{AdapterObservation, CycleReq, Size};
use top_state::{MemBlock, MemClass, MemId, pod_struct};

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent register bits and external timing lock.
pub(super) struct Registers {
    mode: u8,
    line_mode: u8,
    line_shift: bool,
    shift: bool,
    length: u8,
    start: u16,
    data: u16,
    display: bool,
    requested: bool,
    fill: Option<Fill>,
    queue: [Option<Buffered>; 4],
    origin: u64,
    synced: bool,
    pub half: Option<Half>,
}
pod_struct!(Registers {
    1 => mode: u8, 2 => shift: bool, 3 => length: u8, 4 => start: u16,
    5 => data: u16, 6 => display: bool, 7 => requested: bool, 8 => fill: Option<Fill>, 9 => queue: [Option<Buffered>; 4], 10 => origin: u64, 11 => synced: bool, 12 => half: Option<Half>, 13 => line_mode: u8, 14 => line_shift: bool,
});

#[derive(Clone, Copy, Default)]
pub(super) struct Half {
    pub at: u64,
    pub data: u16,
}
pod_struct!(Half { 1 => at: u64, 2 => data: u16 });

#[derive(Clone, Copy, Default)]
struct Fill {
    end: u64,
    start: u16,
    data: u16,
    length: u8,
    page: bool,
    start_written: bool,
}
pod_struct!(Fill { 1 => end: u64, 2 => start: u16, 3 => data: u16, 4 => length: u8, 5 => page: bool, 6 => start_written: bool });

#[derive(Clone, Copy, Default)]
struct Buffered {
    at: u64,
    page: bool,
    offset: u32,
    data: u16,
    byte: bool,
}
pod_struct!(Buffered { 1 => at: u64, 2 => page: bool, 3 => offset: u32, 4 => data: u16, 5 => byte: bool });

impl Registers {
    pub(super) fn raster_phase(&self) -> RasterPhase {
        RasterPhase {
            origin: self.origin,
            synced: self.synced,
        }
    }

    const POWER: Self = Self {
        mode: 0,
        line_mode: 0,
        line_shift: false,
        shift: false,
        length: 0,
        start: 0,
        data: 0,
        display: false,
        requested: false,
        fill: None,
        queue: [None; 4],
        origin: 0,
        synced: false,
        half: None,
    };

    pub fn valid(self, cut: u64) -> bool {
        let count = self.queue.iter().take_while(|w| w.is_some()).count();
        let mut previous = None;
        self.queue[count..].iter().all(Option::is_none)
            && self.queue.iter().flatten().all(|w| {
                let valid = w.at >= cut
                    && previous.is_none_or(|t| t < w.at)
                    && w.offset < 0x4_0000
                    && (w.byte || w.offset & 1 == 0);
                previous = Some(w.at);
                valid
            })
            && self.origin < 313 * Video::LINE
            && (self.mode | self.line_mode) & !0xc3 == 0
            && self.fill.is_none_or(|f| f.end >= cut)
            && self.half.is_none_or(|h| h.at < cut)
    }
}

pub(super) struct Video {
    pub(super) diagnostics: crate::diagnostics::Ring,
    pub regs: Registers,
    pub pages: [MemBlock; 2],
    pub cram: MemBlock,
    pal: bool,
    pub capture: Option<alloc::boxed::Box<Capture>>,
    raster_calendar: core::cell::Cell<Option<(u64, u64, u64, u64)>>,
    latch_calendar: core::cell::Cell<Option<(u64, u64, u64)>>,
    switch_calendar: core::cell::Cell<Option<(u64, u64, u64, u64)>>,
}

#[derive(Clone, Copy)]
enum Port {
    Page(u32),
    Palette(u32),
    Register(u32),
}

impl Port {
    fn decode(addr: u32, sh: bool) -> Option<Self> {
        let addr = if sh { addr & !0x2000_0000 } else { addr };
        match (sh, addr) {
            (false, 0x84_0000..=0x87_ffff) | (true, 0x0400_0000..=0x0403_ffff) => {
                Some(Self::Page(addr & 0x3_ffff))
            }
            (false, 0xa1_5200..=0xa1_53ff) | (true, 0x4200..=0x43ff) => {
                Some(Self::Palette(addr & 511))
            }
            (false, 0xa1_5180..=0xa1_518b) | (true, 0x4100..=0x410b) => {
                Some(Self::Register(addr & 15))
            }
            _ => None,
        }
    }
}

pub(crate) fn selects(addr: u32, sh: bool) -> bool {
    Port::decode(addr, sh).is_some()
}

pub(crate) fn storage(addr: u32, sh: bool) -> Option<crate::Storage> {
    Some(match Port::decode(addr, sh)? {
        Port::Page(_) => crate::Storage::X32DrawPage,
        Port::Palette(_) => crate::Storage::X32Cram,
        Port::Register(_) => crate::Storage::X32VdpRegisters,
    })
}

pub(crate) fn md_clocks(req: &CycleReq) -> u32 {
    let extra = match Port::decode(req.addr, false) {
        Some(Port::Palette(_)) if req.kind.is_write() => 3,
        Some(_) if !req.kind.is_write() => 2,
        _ => 0,
    };
    4 + u32::from(req.extra_clocks) + extra
}

pub(super) fn long_vdp(req: &CycleReq) -> bool {
    req.size == Size::Long && selects(req.addr, true)
}

pub(super) fn sh_clocks(req: &CycleReq) -> u64 {
    match Port::decode(req.addr, true) {
        Some(Port::Page(_)) if req.kind.is_write() => 3,
        Some(_) => 7,
        None if super::map::system_long(req) => 6,
        None => 3,
    }
}

/// SH-facing raster programming, independent of immediate scanout writes.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct IrqRaster {
    origin: u64,
    mode: u8,
    pal: bool,
}
pod_struct!(IrqRaster {1 => origin: u64, 2 => mode: u8, 3 => pal: bool});

/// Device phase adopted from the MD raster, independent of exact VDP data.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct RasterPhase {
    origin: u64,
    synced: bool,
}
pod_struct!(RasterPhase {1 => origin: u64, 2 => synced: bool});
impl RasterPhase {
    pub fn valid(self) -> bool {
        self.origin < 313 * Video::LINE
    }
    #[cfg(feature = "x32-bench")]
    pub fn origin_changed(self, other: Self) -> bool {
        self.origin != other.origin
    }
    pub fn rephase(self, at: u64, phase: Option<(u64, u64, bool)>, lines: u64) -> Self {
        Self {
            origin: phase.map_or(self.origin, |(phase, period, _)| {
                (at % period + period - phase) % period
            }),
            synced: phase.is_some_and(|(_, period, h40)| h40 && period == lines * Video::LINE),
        }
    }
}
impl IrqRaster {
    pub fn valid(self) -> bool {
        self.origin < 313 * Video::LINE && self.mode & !0xc3 == 0
    }
    pub fn adopt_mode(&mut self, other: Self) {
        self.mode = other.mode;
    }
    pub fn adopt_phase(&mut self, phase: RasterPhase) {
        self.origin = phase.origin;
    }
    fn phase(self, at: u64) -> u64 {
        let period = if self.pal { 313 } else { 262 } * Video::LINE;
        (at % period + period - self.origin % period) % period
    }
    fn active(self) -> u64 {
        if self.pal && self.mode & 64 != 0 {
            240
        } else {
            224
        }
    }
    pub fn edge(self, at: u64) -> u64 {
        let field = self.phase(at);
        let phase = field % Video::LINE;
        let mut next = match phase {
            0 => 0,
            p if p <= Video::HBLANK => Video::HBLANK,
            _ => Video::LINE,
        };
        if field / Video::LINE == self.active() - 1 && phase <= Video::BLANK_TRANSITION {
            next = next.min(Video::BLANK_TRANSITION);
        }
        at.saturating_add(next - phase)
    }
    pub fn irq(self, at: u64, encoder: &mut super::map::Encoder) -> Option<u8> {
        let field = self.phase(at);
        let phase = field % Video::LINE;
        if phase == Video::BLANK_TRANSITION {
            return Some(8);
        }
        let v = (self.active() - 1) * Video::LINE + Video::BLANK_TRANSITION;
        let end = (if self.pal { 313 } else { 262 } - 1) * Video::LINE + Video::BLANK_TRANSITION;
        if encoder.hen || !(v..end).contains(&field) {
            if phase == Video::HBLANK && encoder.hblank_start() {
                return Some(4);
            }
            if phase == 0 {
                encoder.hblank_end();
            }
        }
        None
    }
}

impl Video {
    pub(super) fn raster_phase(&self) -> RasterPhase {
        RasterPhase {
            origin: self.regs.origin,
            synced: self.regs.synced,
        }
    }
    pub(super) fn adopt_phase(&mut self, phase: RasterPhase) {
        self.regs.origin = phase.origin;
        self.regs.synced = phase.synced;
    }
    pub(super) fn irq_raster(&self) -> IrqRaster {
        IrqRaster {
            origin: self.regs.origin,
            mode: self.regs.mode,
            pal: self.pal,
        }
    }

    pub fn new(pal: bool) -> Self {
        let memory = |key, len| {
            MemBlock::new(
                MemId {
                    path: *b"XVDP",
                    key,
                },
                MemClass::Volatile,
                len,
            )
        };
        Self {
            diagnostics: crate::diagnostics::Ring::default(),
            regs: Registers::POWER,
            pages: [memory(2, 0x2_0000), memory(3, 0x2_0000)],
            cram: memory(4, 512),
            pal,
            capture: None,
            raster_calendar: core::cell::Cell::new(None),
            latch_calendar: core::cell::Cell::new(None),
            switch_calendar: core::cell::Cell::new(None),
        }
    }

    pub fn fill_pending(&self) -> bool {
        self.regs.fill.is_some()
    }

    pub fn strict_access(&self, req: &CycleReq, fm: bool) -> bool {
        let sh = usize::from(req.master) >= super::M_MASTERS;
        if fm != sh {
            return false;
        }
        if req.kind.is_write() {
            return sh && (self.fill_pending() || self.regs.display != self.regs.requested);
        }
        matches!(Port::decode(req.addr, sh), Some(Port::Register(10)))
            && self.regs.line_mode & 1 == 0
    }

    pub fn buffered(&self) -> bool {
        self.regs.queue[0].is_some()
    }

    pub fn drain_edge(&self) -> u64 {
        self.regs.queue[0].map_or(u64::MAX, |w| w.at)
    }

    pub fn drain(&mut self) {
        let w = self.regs.queue[0].expect("buffer deadline");
        if w.page == self.regs.display {
            self.capture_until(w.at);
        }
        self.regs.queue.rotate_left(1);
        self.regs.queue[3] = None;
        Self::write_page(
            &mut self.pages[usize::from(w.page)],
            w.offset,
            w.data,
            w.byte,
        );
    }

    fn write_page(page: &mut MemBlock, offset: u32, data: u16, byte: bool) {
        let addr = (offset & 0x1_ffff) as usize;
        let bytes = data.to_be_bytes();
        for (i, &b) in bytes[usize::from(byte)..].iter().enumerate() {
            if b != 0 || (!byte && offset < 0x2_0000) {
                assert!(page.write(addr + i, &[b]));
            }
        }
    }

    fn page_write(&mut self, sh: bool, at: u64, offset: u32, data: u16, byte: bool) {
        let page = !self.regs.display;
        if sh {
            let last = self.regs.queue.iter().flatten().last().map_or(at, |w| w.at);
            let slot = self
                .regs
                .queue
                .iter_mut()
                .find(|w| w.is_none())
                .expect("write buffer admission");
            *slot = Some(Buffered {
                at: last
                    .max(at)
                    .saturating_add(5 * u64::from(top_time::SH2_TICKS)),
                page,
                offset,
                data,
                byte,
            });
        } else {
            Self::write_page(&mut self.pages[usize::from(page)], offset, data, byte);
        }
    }

    /// The bus consults the current owner before any availability condition.
    pub fn earliest(&self, req: &CycleReq, sh: bool, fm: bool, at: u64) -> u64 {
        if sh != fm {
            return at;
        }
        let port = Port::decode(req.addr, sh);
        let mut ready = at;
        if sh {
            let waits_for = if matches!(port, Some(Port::Page(_))) && req.kind.is_write() {
                debug_assert_ne!(req.size, Size::Long);
                self.regs.queue[3].and(self.regs.queue[0])
            } else {
                self.regs.queue.iter().flatten().last().copied()
            };
            if let Some(w) = waits_for {
                ready = ready.max(w.at);
            }
            if matches!(port, Some(Port::Page(_)))
                && let Some(fill) = self.regs.fill
            {
                ready = ready.max(fill.end);
            }
        }
        if matches!(port, Some(Port::Palette(_)))
            && self.regs.line_mode & 1 != 0
            && !self.blank(ready).1
        {
            let phase = self.phase(ready) % Self::LINE;
            let pen = Self::HBLANK + 24 * u64::from(top_time::MCLK_TICKS);
            if phase < pen {
                ready = ready.saturating_add(pen - phase);
            }
        }
        ready
    }

    fn fill(&mut self, data: u16, at: u64) {
        if let Some(previous) = self.regs.fill.take() {
            let count = u64::from(previous.length) + 1;
            let remaining = previous.end.saturating_sub(at);
            let unfinished = remaining.div_ceil(3 * u64::from(top_time::SH2_TICKS));
            self.commit_fill(previous, count.saturating_sub(unfinished));
        }
        let regs = &mut self.regs;
        regs.data = data;
        let cycles = 7 + 3 * (u64::from(regs.length) + 1);
        regs.fill = Some(Fill {
            end: at.saturating_add(cycles * u64::from(top_time::SH2_TICKS)),
            page: !regs.display,
            start: regs.start,
            data,
            length: regs.length,
            start_written: false,
        });
    }

    pub fn fill_edge(&self) -> u64 {
        self.regs.fill.map_or(u64::MAX, |f| f.end)
    }

    pub fn finish_fill(&mut self) {
        let fill = self.regs.fill.take().expect("fill deadline");
        if fill.page == self.regs.display {
            self.capture_until(fill.end);
        }
        self.commit_fill(fill, u64::from(fill.length) + 1);
    }

    fn commit_fill(&mut self, fill: Fill, words: u64) {
        let page = &mut self.pages[usize::from(fill.page)];
        let mut addr = fill.start;
        for _ in 0..words {
            assert!(page.write(usize::from(addr) * 2, &fill.data.to_be_bytes()));
            addr = (addr & 0xff00) | (addr.wrapping_add(1) & 255);
        }
        if !fill.start_written {
            self.regs.start = addr;
        }
    }

    // R4 Figs. 3.15–17: supported progressive 320-dot timing.
    const LINE: u64 = 3420 * top_time::MCLK_TICKS as u64;
    const HBLANK: u64 = 2560 * top_time::MCLK_TICKS as u64;
    const BLANK_TRANSITION: u64 = Self::HBLANK + 224 * top_time::MCLK_TICKS as u64;

    pub(super) fn lines(&self) -> u64 {
        if self.pal { 313 } else { 262 }
    }
    fn active(&self) -> u64 {
        if self.pal && self.regs.mode & 64 != 0 {
            240
        } else {
            224
        }
    }

    pub fn sync(&mut self, at: u64, phase: Option<(u64, u64, bool)>) {
        let next = self.raster_phase().rephase(at, phase, self.lines());
        self.adopt_phase(next);
    }

    fn phase(&self, at: u64) -> u64 {
        let period = self.lines() * Self::LINE;
        (at % period + period - self.regs.origin % period) % period
    }

    pub fn blank(&self, at: u64) -> (bool, bool) {
        let field = self.phase(at);
        let phase = field % Self::LINE;
        let v = (self.active() - 1) * Self::LINE + Self::BLANK_TRANSITION;
        let end = (self.lines() - 1) * Self::LINE + Self::BLANK_TRANSITION;
        (phase >= Self::HBLANK, (v..end).contains(&field))
    }

    /// The next horizontal blanking edge or vertical blanking assertion (inclusive).
    /// Both H edges use the line clock even when the bitmap is blank.
    pub fn raster_edge(&self, at: u64) -> u64 {
        let field = self.phase(at);
        let phase = field % Self::LINE;
        let mut next = match phase {
            0 => 0,
            p if p <= Self::HBLANK => Self::HBLANK,
            _ => Self::LINE,
        };
        if field / Self::LINE == self.active() - 1 && phase <= Self::BLANK_TRANSITION {
            next = next.min(Self::BLANK_TRANSITION);
        }
        at.saturating_add(next - phase)
    }

    /// Reuse an inclusive raster edge only inside its original interval and
    /// with the same origin/mode. Fill and drain are already absolute leaves
    /// maintained directly by their producers and need no recomputation cache.
    pub fn calendar_raster_edge(&self, at: u64) -> u64 {
        if cfg!(feature = "calendar-reference") {
            return self.raster_edge(at);
        }
        let key = self.active(); // PAL is immutable for this Video instance.
        let value = match self.raster_calendar.get() {
            Some((origin, mode, start, edge))
                if origin == self.regs.origin && mode == key && (start..=edge).contains(&at) =>
            {
                edge
            }
            _ => {
                let edge = self.raster_edge(at);
                self.raster_calendar
                    .set(Some((self.regs.origin, key, at, edge)));
                edge
            }
        };
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.raster_edge(at), "raster calendar");
        value
    }

    /// The counter clocks before same-edge SH register effects (U-0202).
    pub fn raster_irq(&self, at: u64, encoder: &mut super::map::Encoder) -> Option<u8> {
        let phase = self.phase(at) % Self::LINE;
        if phase == Self::BLANK_TRANSITION {
            return Some(8);
        }
        if encoder.hen || !self.blank(at).1 {
            if phase == Self::HBLANK && encoder.hblank_start() {
                return Some(4);
            }
            if phase == 0 {
                encoder.hblank_end();
            }
        }
        None
    }

    pub fn latch_edge(&self, at: u64) -> u64 {
        if self.regs.line_mode == self.regs.mode && self.regs.line_shift == self.regs.shift {
            return u64::MAX;
        }
        let latch = Self::HBLANK + 668 * u64::from(top_time::MCLK_TICKS);
        at.saturating_add((latch + Self::LINE - self.phase(at) % Self::LINE) % Self::LINE)
    }

    pub fn calendar_latch_edge(&self, at: u64) -> u64 {
        if cfg!(feature = "calendar-reference") {
            return self.latch_edge(at);
        }
        // Equality of the actual and requested mode/shift is the only mode
        // dependency: when unequal, every rewrite still latches on this grid.
        let value =
            if self.regs.line_mode == self.regs.mode && self.regs.line_shift == self.regs.shift {
                u64::MAX
            } else {
                match self.latch_calendar.get() {
                    Some((origin, start, edge))
                        if origin == self.regs.origin && (start..=edge).contains(&at) =>
                    {
                        edge
                    }
                    _ => {
                        let edge = self.latch_edge(at);
                        self.latch_calendar.set(Some((self.regs.origin, at, edge)));
                        edge
                    }
                }
            };
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.latch_edge(at), "latch calendar");
        value
    }

    pub fn calendar_switch_edge(&self, at: u64) -> u64 {
        if cfg!(feature = "calendar-reference") {
            return self.switch_edge(at);
        }
        let key = self.active();
        let value = if self.regs.requested == self.regs.display {
            u64::MAX
        } else {
            match self.switch_calendar.get() {
                Some((origin, mode, start, edge))
                    if origin == self.regs.origin
                        && mode == key
                        && (start..=edge).contains(&at) =>
                {
                    edge
                }
                _ => {
                    let edge = self.switch_edge(at);
                    self.switch_calendar
                        .set(Some((self.regs.origin, key, at, edge)));
                    edge
                }
            }
        };
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(value, self.switch_edge(at), "switch calendar");
        value
    }

    pub fn invalidate_calendar(&self) {
        self.raster_calendar.set(None);
        self.latch_calendar.set(None);
        self.switch_calendar.set(None);
    }

    pub fn latch(&mut self) -> bool {
        self.regs.line_mode = self.regs.mode;
        self.regs.line_shift = self.regs.shift;
        let exchange =
            matches!(self.regs.line_mode & 3, 0) && self.regs.display != self.regs.requested;
        if exchange {
            self.vblank();
        }
        exchange
    }

    pub fn switch_edge(&self, at: u64) -> u64 {
        if self.regs.requested == self.regs.display {
            return u64::MAX;
        }
        let period = self.lines() * Self::LINE;
        let v = (self.active() - 1) * Self::LINE + Self::BLANK_TRANSITION;
        at.saturating_add((v + period - self.phase(at)) % period)
    }

    pub fn vblank(&mut self) {
        if self.regs.display != self.regs.requested {
            self.diagnostics.framebuffer_swap();
        }
        self.regs.display = self.regs.requested;
    }

    fn register(
        &mut self,
        req: &CycleReq,
        offset: u32,
        at: u64,
    ) -> (u32, Option<AdapterObservation>) {
        use AdapterObservation::{VdpAccess, VdpTiming};
        let write = req.kind.is_write();
        let size = req.size as usize;
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let data = u16::from_be_bytes([hi, lo]);
        let (hblank, vblank) = self.blank(at);
        let phase = self.phase(at) % Self::LINE;
        let busy = self.regs.fill.is_some();
        let regs = &mut self.regs;
        let port = offset & !1;
        if size == 1 && matches!(port, 6 | 8) {
            return (0, Some(AdapterObservation::VdpWidth));
        }
        let late = (Self::HBLANK + 608 * u64::from(top_time::MCLK_TICKS)
            ..=Self::HBLANK + 668 * u64::from(top_time::MCLK_TICKS))
            .contains(&phase);
        let mut observation = if write && (port == 0 || port == 2) && late {
            Some(AdapterObservation::VdpLatch)
        } else {
            (!regs.synced && !matches!((regs.mode | lo) & 3, 0))
                .then_some(AdapterObservation::VdpPhase)
        };
        if write && (size == 2 || offset & 1 != 0) {
            match port {
                0 => {
                    if (regs.mode ^ lo) & 64 != 0 && (!vblank || !self.pal) {
                        observation = Some(AdapterObservation::VdpPhase);
                    }
                    regs.mode = lo & 0xc3;
                }
                2 => regs.shift = data & 1 != 0,
                4 => regs.length = lo,
                6 => {
                    regs.start = data;
                    if let Some(fill) = &mut regs.fill {
                        fill.start_written = true;
                    }
                }
                8 => {
                    self.fill(data, at);
                    return (req.data, Some(VdpTiming));
                }
                10 => {
                    regs.requested = data & 1 != 0;
                    if regs.display != regs.requested && (matches!(regs.line_mode & 3, 0) || vblank)
                    {
                        self.diagnostics.framebuffer_swap();
                        regs.display = regs.requested;
                        observation = Some(VdpTiming);
                    }
                }
                _ => unreachable!(),
            }
        }
        let word = match port {
            0 => u16::from(!self.pal) << 15 | u16::from(regs.mode),
            2 => u16::from(regs.shift),
            4 => u16::from(regs.length),
            6 => regs.start,
            8 => regs.data,
            10 => {
                let pen = regs.line_mode & 1 == 0
                    || vblank
                    || (hblank && phase >= Self::HBLANK + 24 * u64::from(top_time::MCLK_TICKS));
                if !write {
                    observation = Some(VdpAccess);
                }
                u16::from(vblank) << 15
                    | u16::from(hblank) << 14
                    | u16::from(pen) << 13
                    | u16::from(busy) << 1
                    | u16::from(regs.display)
            }
            _ => unreachable!(),
        };
        let value = if write {
            req.data
        } else if size == 2 {
            u32::from(word)
        } else {
            u32::from(word.to_be_bytes()[(offset & 1) as usize])
        };
        (value, observation)
    }

    pub(super) fn page_engaged(&self) -> bool {
        self.regs.fill.is_some()
            || self.regs.line_mode & 3 != 0 && self.regs.requested != self.regs.display
    }
    pub(super) fn cooperative_finish_fill(&mut self) {
        self.regs.fill = None;
    }
    pub(super) fn cooperative_access(&mut self, req: &CycleReq, fm: bool, at: u64) -> u32 {
        let sh = req.master >= 3;
        let port = Port::decode(req.addr, sh);
        // The access sweep reads the selected page while MD owns draw RAM.
        // An SH palette beat has already passed the ownership check before
        // entering the active-display wait. Never revoke a paid access.
        if sh && !req.kind.is_write() && matches!(port, Some(Port::Register(10 | 11))) {
            return self.register(req, req.addr & 15, at).0;
        }
        let fm = fm || sh && matches!(port, Some(Port::Palette(_)));
        if sh != fm {
            return if req.kind.is_write() { req.data } else { 0 };
        }
        if let Some(Port::Page(offset)) = port {
            if self.regs.fill.is_some()
                || self.regs.line_mode & 3 != 0 && self.regs.requested != self.regs.display
            {
                return 0;
            }
            if req.kind.is_write() {
                Self::write_page(
                    &mut self.pages[usize::from(!self.regs.display)],
                    offset,
                    u16::try_from(req.data & 0xffff).unwrap(),
                    req.size == Size::Byte,
                );
                return req.data;
            }
        }
        let fill = matches!(port, Some(Port::Register(8))) && req.kind.is_write();
        if fill && self.regs.fill.is_some() {
            return req.data;
        }
        let result = self.access(req, fm, at).0;
        if fill && let Some(f) = self.regs.fill {
            self.commit_fill(f, u64::from(f.length) + 1);
        }
        result
    }
    pub fn access(
        &mut self,
        req: &CycleReq,
        fm: bool,
        at: u64,
    ) -> (u32, Option<AdapterObservation>) {
        use AdapterObservation::{VdpAccess, VdpTiming};
        let sh = usize::from(req.master) >= super::M_MASTERS;
        let write = req.kind.is_write();
        let size = req.size as usize;
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let data = u16::from_be_bytes([hi, lo]);
        if fm != sh {
            return (
                if write { req.data } else { 0 },
                (!write).then_some(VdpAccess),
            );
        }
        let (_, vblank) = self.blank(at);
        let busy = self.regs.fill.is_some();
        let phase = self.phase(at) % Self::LINE;
        let port = Port::decode(req.addr, sh).expect("VDP select");
        if write && !matches!(port, Port::Page(_)) {
            self.capture_until(at);
        }
        match port {
            Port::Page(offset) => {
                let addr = (offset & 0x1_ffff) as usize;
                if write {
                    debug_assert_ne!(req.size, Size::Long);
                    self.page_write(sh, at, offset, data, size == 1);
                    (req.data, (sh || busy).then_some(VdpTiming))
                } else {
                    let page = &self.pages[usize::from(!self.regs.display)];
                    let value = page.bytes()[addr..addr + size]
                        .iter()
                        .fold(0, |v, &b| (v << 8) | u32::from(b));
                    (value, busy.then_some(VdpTiming))
                }
            }
            Port::Palette(offset) if req.size == Size::Word => {
                let addr = offset as usize;
                if write {
                    assert!(self.cram.write(addr, &req.data.to_be_bytes()[2..]));
                }
                (
                    u32::from(u16::from_be_bytes(
                        self.cram.bytes()[addr..addr + 2].try_into().unwrap(),
                    )),
                    (self.regs.line_mode & 1 != 0
                        && !vblank
                        && Self::LINE - phase <= 54 * u64::from(top_time::MCLK_TICKS))
                    .then_some(VdpAccess),
                )
            }
            Port::Register(offset) if size <= 2 => self.register(req, offset, at),
            _ => (0, Some(AdapterObservation::VdpWidth)),
        }
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent board latches, copied without side effects.
pub struct VdpView {
    pub fill: Option<FillView>,
    pub queue: [Option<BufferedView>; 4],
    pub half: Option<(u64, u16)>,
    pub mode: u8,
    pub line_mode: u8,
    pub line_shift: bool,
    pub shift: bool,
    pub length: u8,
    pub start: u16,
    pub data: u16,
    pub display: bool,
    pub requested: bool,
    pub origin: u64,
    pub synced: bool,
}
impl Registers {
    pub(super) fn inspect(&self) -> VdpView {
        VdpView {
            fill: self.fill.map(Fill::inspect),
            queue: self.queue.map(|w| w.map(Buffered::inspect)),
            half: self.half.map(|h| (h.at, h.data)),
            mode: self.mode,
            line_mode: self.line_mode,
            line_shift: self.line_shift,
            shift: self.shift,
            length: self.length,
            start: self.start,
            data: self.data,
            display: self.display,
            requested: self.requested,
            origin: self.origin,
            synced: self.synced,
        }
    }
}

#[derive(Clone, Copy)]
pub struct FillView {
    pub end: u64,
    pub start: u16,
    pub data: u16,
    pub length: u8,
    pub page: bool,
    pub start_written: bool,
}
impl Fill {
    fn inspect(self) -> FillView {
        FillView {
            end: self.end,
            start: self.start,
            data: self.data,
            length: self.length,
            page: self.page,
            start_written: self.start_written,
        }
    }
}

#[derive(Clone, Copy)]
pub struct BufferedView {
    pub at: u64,
    pub page: bool,
    pub offset: u32,
    pub data: u16,
    pub byte: bool,
}
impl Buffered {
    fn inspect(self) -> BufferedView {
        BufferedView {
            at: self.at,
            page: self.page,
            offset: self.offset,
            data: self.data,
            byte: self.byte,
        }
    }
}

#[cfg(test)]
mod calendar_tests {
    use super::*;

    #[test]
    fn inclusive_video_calendar_matches_each_tick_and_rewrites() {
        for pal in [false, true] {
            let mut video = Video::new(pal);
            for mode in [0, 1, 64] {
                for origin in [0, 1, Video::LINE - 1, Video::LINE + 13] {
                    video.regs.origin = origin;
                    video.regs.mode = mode;
                    video.regs.line_mode = mode ^ 1;
                    video.regs.display = false;
                    video.regs.requested = true;
                    // Include both 224- and 240-line vertical edges on PAL,
                    // plus each horizontal edge and the origin/field wrap.
                    let begin = (video.active() - 1) * Video::LINE;
                    for at in (begin..begin + 2 * Video::LINE).chain((0..2 * Video::LINE).rev()) {
                        assert_eq!(video.calendar_raster_edge(at), video.raster_edge(at));
                        assert_eq!(video.calendar_latch_edge(at), video.latch_edge(at));
                        assert_eq!(video.calendar_switch_edge(at), video.switch_edge(at));
                    }
                    video.latch(); // removes current minimum
                    video.vblank();
                    assert_eq!(video.calendar_latch_edge(begin), u64::MAX);
                    assert_eq!(video.calendar_switch_edge(begin), u64::MAX);
                    video.regs.origin = begin; // insert earlier same-edge event
                    assert_eq!(video.calendar_raster_edge(begin), begin);
                }
            }
        }
    }

    #[cfg(all(
        not(feature = "calendar-reference"),
        any(debug_assertions, feature = "calendar-verify")
    ))]
    #[test]
    #[should_panic(expected = "raster calendar")]
    fn raster_mutant_omits_origin_dependency() {
        let mut video = Video::new(false);
        let old = video.calendar_raster_edge(3);
        video.regs.origin = 3;
        // Pretend the old interval was valid after the origin rewrite.
        video.raster_calendar.set(Some((3, video.active(), 3, old)));
        video.calendar_raster_edge(3);
    }

    #[cfg(all(
        not(feature = "calendar-reference"),
        any(debug_assertions, feature = "calendar-verify")
    ))]
    #[test]
    #[should_panic(expected = "latch calendar")]
    fn latch_mutant_omits_origin_dependency() {
        let mut video = Video::new(false);
        video.regs.mode = 1;
        let old = video.calendar_latch_edge(3);
        video.regs.origin = 3;
        video.latch_calendar.set(Some((3, 3, old)));
        video.calendar_latch_edge(3);
    }

    #[cfg(all(
        not(feature = "calendar-reference"),
        any(debug_assertions, feature = "calendar-verify")
    ))]
    #[test]
    #[should_panic(expected = "switch calendar")]
    fn switch_mutant_omits_mode_dependency() {
        let mut video = Video::new(true);
        video.regs.requested = true;
        let old = video.calendar_switch_edge(3);
        video.regs.mode = 64;
        video.switch_calendar.set(Some((0, video.active(), 3, old)));
        video.calendar_switch_edge(3);
    }
}
