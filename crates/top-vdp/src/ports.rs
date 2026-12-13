// SPDX-License-Identifier: MPL-2.0
//! MD CPU word ports, FIFO and DMA slot service.
pub(crate) mod pbc;
mod render;
use crate::sms::render::MdMode4Picture;
use crate::{Access, Config, Control, Raster, Scalars};
use render::Pipeline;
pub use render::{DotSink, HackId, RenderError, VideoDot, VideoHacks};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};

/// Unresolved DMA operations stop advancing and remain observable to the caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum DmaPhase {
    Idle,
    Bus,
    AwaitFillWord,
    Fill,
    CopyRead,
    CopyWrite,
    Unsupported,
}
top_state::pod_enum!(DmaPhase: u8 {
    Idle = 0, Bus = 1, AwaitFillWord = 2, Fill = 3, CopyRead = 4, CopyWrite = 5, Unsupported = 6
});
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Dma {
    phase: DmaPhase,
    startup: u8,
    byte: u8,
    after_refresh: bool,
    source_high_written: bool,
}
pod_struct!(Dma {
    1 => phase: DmaPhase,
    2 => startup: u8 => 0..4,
    3 => byte: u8,
    4 => after_refresh: bool,
    5 => source_high_written: bool,
});
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Entry {
    address: u32,
    code: u8,
    data: u16,
    delay: u8,
    second_byte: bool,
}
pod_struct!(Entry {
    1 => address: u32 => 0..131_072,
    2 => code: u8 => 0..64,
    3 => data: u16,
    4 => delay: u8 => 0..4,
    5 => second_byte: bool,
});
const EMPTY: Entry = Entry {
    address: 0,
    code: 0,
    data: 0,
    delay: 0,
    second_byte: false,
};

// Keep the native File layouts for v3 (before Mode 4) and v4 (before fill retargeting).
macro_rules! port_scalars {
    ($($id:literal => $field:ident: $ty:ty $(=> $lo:tt .. $hi:tt)?),+ $(,)?) => {
        #[derive(Clone, Copy)]
        struct PortScalarsV3 { $($field: $ty),+ }
        pod_struct!(PortScalarsV3 { $($id => $field: $ty $(=> $lo..$hi)?),+ });
        #[derive(Clone, Copy)]
        struct PortScalarsV4 { $($field: $ty),+, mode4: MdMode4Picture }
        pod_struct!(PortScalarsV4 {
            $($id => $field: $ty $(=> $lo..$hi)?),+,
            13 => mode4: MdMode4Picture,
        });
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct PortScalars { $($field: $ty),+, mode4: MdMode4Picture, address_high: u8 }
        pod_struct!(PortScalars {
            $($id => $field: $ty $(=> $lo..$hi)?),+,
            13 => mode4: MdMode4Picture,
            14 => address_high: u8 => 0..8,
        });
        impl From<PortScalarsV4> for PortScalarsV3 {
            fn from(s: PortScalarsV4) -> Self { Self { $($field: s.$field),+ } }
        }
        impl From<PortScalarsV3> for PortScalarsV4 {
            fn from(s: PortScalarsV3) -> Self { Self { $($field: s.$field),+, mode4: MdMode4Picture::default() } }
        }
        impl From<PortScalars> for PortScalarsV4 {
            fn from(s: PortScalars) -> Self { Self { $($field: s.$field),+, mode4: s.mode4 } }
        }
        impl From<PortScalarsV4> for PortScalars {
            fn from(s: PortScalarsV4) -> Self {
                let mut out = Self {
                    $($field: s.$field),+,
                    mode4: s.mode4,
                    address_high: (s.raster.address >> 14).to_le_bytes()[0],
                };
                out.restore_v4_fill();
                out
            }
        }
    };
}

port_scalars! {
    1 => raster: Scalars,
    2 => fifo: [Entry;4],
    3 => count: u8 => 0..5,
    4 => residue: u16,
    5 => prefetch: bool,
    6 => first_byte: Option<u8>,
    7 => buffer: Option<u16>,
    8 => locked: bool,
    9 => dma: Dma,
    10 => fetch_address: u32 => 0..131_072,
    11 => fetch_code: u8 => 0..32,
    12 => picture: Pipeline,
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum PortRead {
    Wait,
    Locked,
    Word(u16),
    UnsupportedDma,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortView {
    pub registers: [u8; 24],
    pub address: u32,
    pub code: u8,
    pub second_word: bool,
    pub pending: u8,
    pub status: u16,
}

/// Borrowed storage and sprite pipeline state. See host-api's `VdpDebug`.
pub struct DebugView<'a> {
    pub vram: &'a [u8],
    pub cram: &'a [u8],
    pub vsram: &'a [u8],
    pub registers: [u8; 24],
    pub sat_cache: &'a [[u8; 4]; 80],
    pub raster: [u16; 2],
    pub sprite_line: u16,
    pub sprite_selected: &'a [u8],
    pub sprite_masked: bool,
    pub sprite_flags: u8,
}

pub struct Ports {
    raster: Raster,
    address_high: u8,
    fifo: [Entry; 4],
    count: u8,
    residue: u16,
    prefetch: bool,
    fetch_address: u32,
    fetch_code: u8,
    first_byte: Option<u8>,
    buffer: Option<u16>,
    locked: bool,
    dma: Dma,
    picture: Pipeline,
    mode4_picture: MdMode4Picture,
    // Derived from the register file and debug word. Rebuilt on restore.
    sample_plan: Result<render::DotPlan, RenderError>,
    line_schedule: crate::Line,
    line_program: &'static [crate::slots::Slot],
    line_active: bool,
    plane_size: Option<(u16, u16)>, // stride and cell-row mask, derived from R01/R10
    vram: MemBlock,
    cram: MemBlock,
    palette: [u16; 64],
    vsram: MemBlock,
    pbc: Option<alloc::boxed::Box<pbc::BytePorts>>,
}

impl Ports {
    /// Model 1 board. Undefined power-on RAM is supplied as a repeatable fixture.
    #[must_use]
    pub fn new(config: Config, seed: u32) -> Self {
        let mut pattern = seed;
        let mut block = |key, len| {
            let mut b = MemBlock::new(
                MemId {
                    path: *b"VDP ",
                    key,
                },
                MemClass::Volatile,
                len,
            );
            for i in 0..len {
                pattern = pattern.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let _ = b.set(i, pattern.to_be_bytes()[0]);
            }
            b
        };
        let mut ports = Self {
            sample_plan: Err(RenderError::LegacySchedule),
            line_schedule: crate::Line::Inactive,
            line_program: crate::Width::H32.program(crate::Line::Inactive),
            line_active: false,
            plane_size: None,
            raster: Raster::new(config),
            address_high: 0,
            fifo: [EMPTY; 4],
            count: 0,
            residue: 0,
            prefetch: false,
            fetch_address: 0,
            fetch_code: 0,
            first_byte: None,
            buffer: None,
            locked: false,
            picture: Pipeline::new(seed),
            mode4_picture: MdMode4Picture::default(),
            dma: Dma {
                phase: DmaPhase::Idle,
                startup: 0,
                byte: 0,
                after_refresh: false,
                source_high_written: false,
            },
            vram: block(1, 65_536),
            cram: block(2, 128),
            palette: [0; 64],
            pbc: None,
            vsram: block(3, 80),
        };
        ports.refresh_palette();
        ports.refresh_line();
        ports.refresh_plane_size();
        ports.refresh_sample_plan();
        ports
    }
    fn refresh_palette(&mut self) {
        for (code, bytes) in self
            .palette
            .iter_mut()
            .zip(self.cram.bytes().chunks_exact(2))
        {
            *code = u16::from_be_bytes([bytes[0], bytes[1]]) & 0xeee;
        }
    }
    #[must_use]
    pub fn raster(&self) -> &Raster {
        &self.raster
    }
    #[inline]
    fn tick_dac(&mut self) {
        self.picture.dot_pixels = self.picture.dot_pixels.saturating_sub(1);
        if self.picture.dot_delay != 0 {
            self.picture.dot_delay -= 1;
            if self.picture.dot_delay == 0 {
                self.picture.dot = self.picture.pending_dot;
                self.picture.dot_pixels = self.picture.pending_pixels;
            }
        }
    }
    #[inline]
    pub fn tick_pixel(&mut self) {
        self.tick_dac();
        // Both horizontal orbits simply count up between the first-blank
        // IRQ/field edges and the earliest possible window latch (H32).
        if (2..0x107).contains(&self.raster.state.h) {
            self.raster.state.h += 1;
            return;
        }
        let border = self.raster.state.border;
        self.raster.tick_pixel();
        if self.raster.state.border != border {
            self.refresh_line();
        }
        let latch = if self.raster.width() == crate::Width::H40 {
            0x148
        } else {
            0x108
        };
        if self.raster.state.h == latch {
            self.picture.window[0] = self.raster.state.reg[17];
            if self.raster.state.reg[1] & 4 != 0 {
                self.picture.window[1] = self.raster.state.reg[18];
            }
        }
    }
    #[inline]
    pub fn hl_falling(&mut self) {
        self.raster.hl_falling();
    }
    #[inline]
    pub fn acknowledge(&mut self, level: u8) {
        self.raster.acknowledge(level);
    }
    /// Whether this control word can start DMA under the current command latch.
    #[must_use]
    pub fn control_starts_dma(&self, word: u16) -> bool {
        self.raster.state.second && self.dma_command(word.to_le_bytes()[0] >> 2)
    }
    fn dma_command(&self, code: u8) -> bool {
        self.dma.phase == DmaPhase::Idle && code & 32 != 0 && self.raster.state.reg[1] & 16 != 0
    }
    pub fn write_control(&mut self, word: u16) -> Control {
        // SPEC-QUESTION: 13 (U-0112), register/address AND collision window
        // during VRAM read-ahead is unmeasured. Keep the pending fetch intact.
        let was_mode4 = self.raster.mode4();
        let previous = [self.raster.state.reg[1], self.raster.state.reg[12]];
        if self.raster.state.second {
            self.address_high = (word & 7) as u8;
        } else if matches!(self.dma.phase, DmaPhase::Fill | DmaPhase::AwaitFillWord) {
            // Even register-shaped first halves drive the live fill address.
            let s = &mut self.raster.state;
            s.address = (u32::from(self.address_high) << 14) | u32::from(word & 0x3fff);
            s.code = (s.code & !3) | (word >> 14) as u8;
        }
        let event = self.raster.write_control(word);
        if event == Control::Register && matches!((word >> 8) & 31, 1 | 16) {
            self.refresh_plane_size();
        }
        if was_mode4 != self.raster.mode4() {
            self.mode4_picture = MdMode4Picture::default();
            self.picture.line = self.raster.state.v;
        }
        if event == Control::Register && matches!((word >> 8) & 31, 0 | 1 | 12) {
            self.refresh_line();
            self.refresh_sample_plan();
        }
        if event == Control::Register
            && self.picture.running
            && ((previous[0] ^ self.raster.state.reg[1]) & 64 != 0
                || (previous[1] ^ self.raster.state.reg[12]) & 0x81 != 0)
        {
            self.picture.transition = true;
        }
        if event == Control::Register && (word >> 8) & 31 == 23 && word & 128 == 0 {
            self.dma.source_high_written = true;
        }
        if let Control::Command { code, .. } = event {
            self.buffer = None;
            self.first_byte = None;
            self.arm_prefetch();
            if self.dma.phase == DmaPhase::AwaitFillWord && code & 32 == 0 {
                self.dma.phase = DmaPhase::Idle;
            }
            if self.dma_command(code) {
                self.dma.phase = match (self.raster.state.reg[23] >> 6, code & 15) {
                    (0 | 1, 1 | 3 | 5) => {
                        self.dma.startup = 3;
                        DmaPhase::Bus
                    }
                    (2, 1) if !self.wide() => DmaPhase::AwaitFillWord,
                    (2, 3 | 5) if self.raster.state.reg[1] & 4 != 0 => DmaPhase::AwaitFillWord,
                    (3, _) if code & 16 == 0 => {
                        self.prefetch = false;
                        // No copy starts (U-0300 models no lock-up), so the
                        // armed CD5 must not leave DMA busy set.
                        self.raster.state.code &= !32;
                        return Control::CopyWithoutCd4;
                    }
                    (3, _) if !self.wide() => DmaPhase::CopyRead,
                    // SPEC-QUESTION: 11 (U-0111): unresolved destination or read DMA.
                    _ => DmaPhase::Unsupported,
                };
            }
            // SPEC-QUESTION: 12 (U-0104), no reset other than a running DMA is known.
            if self.dma.phase == DmaPhase::Idle
                && self.dma.source_high_written
                && matches!(code & 15, 0 | 1 | 12)
            {
                return Control::DmaSourceHazard;
            }
        }
        event
    }
    fn arm_prefetch(&mut self) {
        self.fetch_address = self.raster.state.address;
        self.fetch_code = self.raster.state.code & 31;
        self.prefetch = matches!(self.fetch_code, 0 | 4 | 8 | 12);
        self.first_byte = None;
    }
    fn increment(&mut self) {
        let s = &mut self.raster.state;
        s.address = (s.address + u32::from(s.reg[15])) & 0x1ffff;
    }
    /// False holds DTACK. The caller retries the same word after another slot.
    pub fn write_data(&mut self, data: u16) -> bool {
        self.raster.cancel_command();
        if self.dma.phase == DmaPhase::Fill && self.fill_selected() {
            self.dma.phase = DmaPhase::AwaitFillWord;
        }
        if !accepts_write(self.count, self.locked) {
            return false;
        }
        self.enqueue(data);
        true
    }
    fn fill_selected(&self) -> bool {
        self.raster.state.code & 32 != 0 && self.raster.state.reg[23] >> 6 == 2
    }
    fn enqueue(&mut self, data: u16) {
        let s = &self.raster.state;
        // SPEC-QUESTION: 7 (U-0102), adopted three-slot latency.
        self.fifo[usize::from(self.count)] = Entry {
            address: s.address,
            code: s.code,
            data,
            delay: 3,
            second_byte: false,
        };
        self.count += 1;
        self.increment();
    }
    /// How far the composition may defer this chip: the number of dots from
    /// the current raster position to the next dot that can move an
    /// interrupt, and a lower bound of a dot's length in master clocks.
    ///
    /// `Raster::tick_pixel` changes a pending interrupt only on the dot that
    /// brings H to 1 (VINT, and the interim Z80 INT edge) or to the V step
    /// (HINT, and the end of the Z80 INT pulse). Every dot before that one
    /// moves only state a CPU reaches through a port, so it may be rendered
    /// late, in order, before the next access, cut or deadline.
    ///
    /// `None` asks for the next dot. That is the case while the chip can
    /// change something the composition reads without an access: internal DMA,
    /// an unsupported phase, a pending read-ahead
    /// (`data_ready` for a read) and a full FIFO (`data_ready` for a write).
    /// With fewer than four entries queued a stale count only overstates
    /// the true one, so a write is admitted either way. During bus DMA the
    /// distance also bounds the next slot able to take a source word.
    #[must_use]
    pub fn quiet_interrupt_distance(&self) -> Option<(u64, u64)> {
        let r = &self.raster.state;
        if self.raster.mode4() {
            return None;
        }
        if self.bus_request() {
            return self.bus_dma_distance();
        }
        if self.count == 4 || self.prefetch || self.dma.phase != DmaPhase::Idle {
            return None;
        }
        // The same H sequence as `Raster::tick_pixel`.
        let (jump_from, jump_to, v_step, clocks) = match r.reg[12] & 0x81 {
            0 => (0x127, 0x1d2, 0x10a, 10),
            // Fast H32 has no known dot clock (U-0118): the renderer stops.
            0x80 => return None,
            // H40 dots take 8 to 10 clocks under EDCLK and 8 without it.
            _ => (0x16c, 0x1c9, 0x14a, 8),
        };
        let h = r.h;
        let next = if h == 0 {
            1
        } else if h < v_step {
            v_step - h
        } else if h <= jump_from {
            jump_from - h + 0x202 - jump_to
        } else if h >= jump_to {
            0x201 - h
        } else {
            // Inside the counter hole after a width change mid-line.
            return None;
        };
        Some((u64::from(next), clocks))
    }

    #[must_use]
    pub fn data_ready(&self, write: bool) -> bool {
        data_ready(
            write,
            self.locked,
            self.dma.phase,
            self.count,
            self.buffer,
            self.raster.state.code,
        )
    }

    /// An asserted read strobe can schedule a fetch before DTACK.
    pub fn start_data_read(&mut self) {
        self.raster.cancel_command();
        if !matches!(self.raster.state.code & 31, 0 | 4 | 8 | 12) {
            self.locked = true;
        } else if !self.locked && self.buffer.is_none() && !self.prefetch {
            self.arm_prefetch();
        }
    }

    pub fn read_data(&mut self) -> PortRead {
        self.raster.cancel_command();
        if self.dma.phase == DmaPhase::Unsupported {
            return PortRead::UnsupportedDma;
        }
        if self.locked || !matches!(self.raster.state.code & 31, 0 | 4 | 8 | 12) {
            self.locked = true;
            return PortRead::Locked;
        }
        if let Some(word) = self.buffer.take() {
            self.increment();
            self.arm_prefetch();
            PortRead::Word(word)
        } else {
            if !self.prefetch {
                self.arm_prefetch();
            }
            PortRead::Wait
        }
    }
    /// Borrow the storage directly. Never services a slot or reads a port.
    #[must_use]
    pub fn debug_view(&self) -> DebugView<'_> {
        DebugView {
            vram: self.vram.bytes(),
            cram: self.cram.bytes(),
            vsram: self.vsram.bytes(),
            registers: self.raster.state.reg,
            sat_cache: &self.picture.sat,
            raster: [self.raster.state.h, self.raster.state.v],
            sprite_line: self.picture.target,
            sprite_selected: &self.picture.selected[..usize::from(self.picture.count)],
            sprite_masked: self.picture.masked,
            sprite_flags: self.picture.flags,
        }
    }

    /// Debug storage mutation, admitted by the session between fields. No port
    /// transaction or raster event is synthesized. The RAM dirty stamp and
    /// derived palette both change, so state snapshots include the edit.
    pub fn debug_set_cram(&mut self, index: u8, word: u16) -> bool {
        if index >= 64 {
            return false;
        }
        let word = word & 0x0eee;
        let _ = self.cram.set16(usize::from(index) * 2, word);
        self.palette[usize::from(index)] = word;
        true
    }

    /// Side-effect-free view of the CPU-facing port registers and status.
    /// The two-word latch and the sticky sprite flags stay live on the device.
    #[must_use]
    pub fn inspect_ports(&self) -> PortView {
        let raster = self.raster.state;
        let mut copy = self.raster;
        PortView {
            registers: raster.reg,
            address: raster.address,
            code: raster.code,
            second_word: raster.second,
            pending: raster.pending,
            status: copy.read_raster_status(false) | self.port_status(),
        }
    }

    fn port_status(&self) -> u16 {
        u16::from(self.picture.flags)
            | (u16::from(self.raster.state.code & 32) >> 4)
            | (u16::from(self.count == 0) << 9)
            | (u16::from(self.count == 4) << 8)
    }

    /// Samples and clears COL/SOVR together with the command latch.
    pub fn read_status(&mut self, residue: u16, second_half_pixel: bool) -> u16 {
        let ports = self.port_status();
        self.picture.flags = 0;
        ports | self.raster.read_raster_status(second_half_pixel) | (residue & 0xfc00)
    }
    fn color_mask(&self) -> u16 {
        if self.raster.mode4() { 0xee } else { 0xeee }
    }
    fn vram_address(&self, address: u32) -> u32 {
        if self.raster.mode4() {
            address & 0x3fff
        } else {
            address
        }
    }
    fn wide(&self) -> bool {
        self.raster.state.reg[1] & 0x84 == 0x84
    }
    fn remap(a: u32) -> usize {
        ((((a & 2) >> 1) ^ 1) | ((a & 0x400) >> 9) | (a & 0x3fc) | ((a & 0x1f800) >> 1)) as usize
    }
    fn pop_byte_or_word(&mut self) {
        let entry = self.fifo[0];
        // SPEC-QUESTION: U-0109. Mark an odd-command write into a cached
        // half-entry for the pixel-output policy. Ordinary even word writes
        // also use the swapped physical lane and do not trigger this case.
        let delta = entry.address.wrapping_sub(self.sat_base());
        if entry.code & 15 == 1
            && !self.wide()
            && entry.address & 1 != 0
            && delta < 640
            && delta & 7 < 4
        {
            self.picture.uncertain_sat = true;
        }
        let [high, low] = entry.data.to_be_bytes();
        match entry.code & 15 {
            1 if self.wide() => {
                let _ = self.vram.set(Self::remap(entry.address), low);
                // The cache snoops the port word before the external DRAM lanes.
                self.cache_byte(entry.address & !1, low);
                self.cache_byte(entry.address | 1, high);
            }
            1 if !entry.second_byte => {
                self.store_byte(self.vram_address(entry.address) ^ 1, high);
                self.fifo[0].second_byte = true;
                return;
            }
            1 => {
                self.store_byte(self.vram_address(entry.address), low);
            }
            3 => self.store_colour(
                entry.address,
                entry.data,
                self.count > 1 && self.fifo[1].code & 15 == 3,
            ),
            5 => self.store_scroll(entry.address, entry.data),
            // Invalid writes consume FIFO bandwidth (single-source).
            _ if entry.code & 6 == 0 && !entry.second_byte => {
                self.fifo[0].second_byte = true;
                return;
            }
            _ => (),
        }
        self.residue = entry.data;
        self.fifo.rotate_left(1);
        // Rotate the ring so the read head stays at zero. Retain the two
        // fields sampled by fill; count is now the relative next-push index.
        self.fifo[3] = Entry {
            data: entry.data,
            code: entry.code,
            ..EMPTY
        };
        self.count -= 1;
        if self.count == 0 && self.dma.phase == DmaPhase::AwaitFillWord && self.fill_selected() {
            self.dma.phase = DmaPhase::Fill;
        }
    }
    fn store_colour(&mut self, address: u32, data: u16, next_cram: bool) {
        // The palette write commits now. Its dot reaches the DAC two pixels later.
        let address = address as usize & 0x7e;
        self.picture.pending_address = address.to_le_bytes()[0];
        let old = &self.cram.bytes()[address..address + 2];
        self.picture.previous_colour = u16::from_be_bytes([old[0], old[1]]);
        self.picture.dot_delay = 2;
        self.picture.pending_dot = data & self.color_mask();
        self.picture.pending_pixels = if next_cram { 2 } else { 1 };
        let _ = self.cram.set16(address, self.picture.pending_dot);
        self.palette[address / 2] = self.picture.pending_dot & 0xeee;
    }
    fn store_scroll(&mut self, address: u32, data: u16) {
        let index = address as usize & 0x7e;
        if index < self.vsram.bytes().len() {
            let _ = self.vsram.set16(index, data & 0x03ff);
        }
    }
    fn read_slot(&mut self) {
        let a = self.vram_address(self.fetch_address) as usize & 0xffff;
        let word = match self.fetch_code {
            0 if self.wide() => {
                let byte = self.vram.bytes()[Self::remap(self.fetch_address)];
                u16::from_be_bytes([byte, byte])
            }
            0 => {
                if let Some(high) = self.first_byte.take() {
                    u16::from_be_bytes([high, self.vram.bytes()[a]])
                } else {
                    self.first_byte = Some(self.vram.bytes()[a ^ 1]);
                    return;
                }
            }
            12 => (self.residue & 0xff00) | u16::from(self.vram.bytes()[a ^ 1]),
            code @ (4 | 8) => {
                let (ram, mask) = if code == 4 {
                    (&self.vsram, 0x03ff)
                } else {
                    (&self.cram, self.color_mask())
                };
                let index = a & 0x7e;
                // SPEC-QUESTION: 8 (U-0012), use FIFO residue for absent VSRAM.
                let stored = match (ram.get(index), ram.get(index + 1)) {
                    (Some(hi), Some(lo)) => u16::from_be_bytes([hi, lo]),
                    _ => self.residue,
                };
                (self.residue & !mask) | (stored & mask)
            }
            _ => return,
        };
        self.first_byte = None;
        self.buffer = Some(word);
        self.prefetch = false;
    }
    #[must_use]
    pub fn address(&self) -> u32 {
        self.raster.state.address
    }
    /// Raw length register. Zero at startup encodes 65,536 beats.
    #[must_use]
    pub fn dma_length(&self) -> u16 {
        let r = &self.raster.state.reg;
        u16::from_le_bytes([r[19], r[20]])
    }
    #[must_use]
    pub fn dma_phase(&self) -> DmaPhase {
        self.dma.phase
    }

    /// Bus request is asserted immediately and released on the final accepted source word.
    #[must_use]
    pub fn bus_request(&self) -> bool {
        self.dma.phase == DmaPhase::Bus
    }

    /// Current 68000 byte address of the programmed DMA source.
    #[must_use]
    pub fn source_address(&self) -> u32 {
        let r = &self.raster.state.reg;
        u32::from_le_bytes([r[21], r[22], r[23] & 127, 0]) << 1
    }

    /// After accepting a source word, a one-slot destination can sustain
    /// another read immediately if there is space left in the FIFO.
    #[must_use]
    pub fn next_fast_dma_source(&self) -> Option<u32> {
        let code = self.raster.state.code & 15;
        let fast = matches!(code, 3 | 5) || (code == 1 && self.wide());
        (self.bus_request() && self.count < 4 && fast).then(|| self.source_address())
    }

    fn finish_beat(&mut self) {
        self.dma.source_high_written = false;
        let r = &mut self.raster.state.reg;
        let next = u16::from_le_bytes([r[21], r[22]]).wrapping_add(1);
        [r[21], r[22]] = next.to_le_bytes();
        let length = u16::from_le_bytes([r[19], r[20]]).wrapping_sub(1);
        [r[19], r[20]] = length.to_le_bytes();
        if length == 0 {
            self.raster.state.code &= !32;
            self.dma.phase = DmaPhase::Idle;
        }
    }

    fn internal_dma_slot(&mut self) {
        let address = self.raster.state.address;
        match self.dma.phase {
            DmaPhase::Fill => {
                if self.raster.state.reg[23] >> 6 != 2 {
                    return;
                }
                // Empty ring: slot 0 is next to push, slot 3 was last pushed.
                match self.fifo[3].code & 15 {
                    1 if !self.wide() => {
                        self.store_byte(address ^ 1, self.fifo[3].data.to_be_bytes()[0]);
                    }
                    3 if self.raster.state.reg[1] & 4 != 0 => {
                        self.store_colour(address, self.fifo[0].data, false);
                    }
                    5 if self.raster.state.reg[1] & 4 != 0 => {
                        self.store_scroll(address, self.fifo[0].data);
                    }
                    _ => {
                        self.dma.phase = DmaPhase::Unsupported;
                        return;
                    }
                }
            }
            DmaPhase::CopyRead if !self.wide() => {
                let r = &self.raster.state.reg;
                let source = u16::from_le_bytes([r[21], r[22]]);
                self.dma.byte = self.vram.bytes()[usize::from(source ^ 1)];
                self.dma.phase = DmaPhase::CopyWrite;
                return;
            }
            DmaPhase::CopyWrite if !self.wide() => {
                self.store_byte(address ^ 1, self.dma.byte);
                self.dma.phase = DmaPhase::CopyRead;
            }
            _ => {
                self.dma.phase = DmaPhase::Unsupported;
                return;
            }
        }
        self.increment();
        self.finish_beat();
    }
    /// Advance a slot with the system bus unavailable.
    #[inline]
    pub fn service_slot(&mut self, access: Access) {
        self.service_bus_slot(access, |_| None);
    }

    /// Call once per slot. The callback attempts one aligned source word and
    /// returns None while bus grant or read completion is outstanding.
    #[inline]
    pub fn service_bus_slot(&mut self, access: Access, read: impl FnOnce(u32) -> Option<u16>) {
        let source_allowed = access != Access::Refresh && !self.dma.after_refresh;
        self.dma.after_refresh = access == Access::Refresh;
        self.dma.startup = self.dma.startup.saturating_sub(1);
        self.destination_slot(access);
        if self.bus_request()
            && self.dma.startup == 0
            && source_allowed
            && self.count < 4
            && let Some(data) = read(self.source_address())
        {
            self.enqueue(data);
            self.finish_beat();
        }
    }

    #[inline]
    fn destination_slot(&mut self, access: Access) {
        // Only queued entries age.
        for entry in &mut self.fifo[..usize::from(self.count)] {
            entry.delay = entry.delay.saturating_sub(1);
        }
        if access != Access::External {
            return;
        }
        // SPEC-QUESTION: 9, prioritize queued writes over read-ahead.
        if self.count != 0 {
            if self.fifo[0].delay == 0 {
                self.pop_byte_or_word();
            }
        } else if matches!(
            self.dma.phase,
            DmaPhase::Fill | DmaPhase::CopyRead | DmaPhase::CopyWrite
        ) {
            self.internal_dma_slot();
        } else if self.prefetch {
            self.read_slot();
        }
    }
    #[must_use]
    pub fn scalars(&self) -> PortScalars {
        PortScalars {
            mode4: self.mode4_picture,
            raster: self.raster.scalars(),
            address_high: self.address_high,
            fifo: self.fifo,
            count: self.count,
            residue: self.residue,
            prefetch: self.prefetch,
            fetch_address: self.fetch_address,
            fetch_code: self.fetch_code,
            first_byte: self.first_byte,
            buffer: self.buffer,
            locked: self.locked,
            dma: self.dma,
            picture: self.picture,
        }
    }
}
/// Whether a data-port write finds a free FIFO entry (`Ports::write_data`).
/// The DMA phase does not matter here, only to whether the write is readied.
const fn accepts_write(count: u8, locked: bool) -> bool {
    count < 4 && !locked
}

/// Whether a data-port access can complete: a write needs a free FIFO
/// entry, a read a buffered word under a read code.
fn data_ready(
    write: bool,
    locked: bool,
    phase: DmaPhase,
    count: u8,
    buffer: Option<u16>,
    code: u8,
) -> bool {
    if locked || phase == DmaPhase::Unsupported {
        return false;
    }
    if write {
        accepts_write(count, locked)
    } else {
        buffer.is_some() && matches!(code & 31, 0 | 4 | 8 | 12)
    }
}

impl PortScalars {
    fn restore_v4_fill(&mut self) {
        // Old files kept the VRAM fill byte but discarded retired slots.
        if self.dma.phase == DmaPhase::Fill && self.count == 0 {
            self.fifo[3].data = u16::from(self.dma.byte) << 8;
            self.fifo[3].code = 1;
        }
        if self.dma.phase == DmaPhase::Idle {
            self.raster.code &= !32;
        }
    }

    /// Visit the native VDP chunk, upgrading older Mode 4 and DMA fill state.
    /// # Errors
    /// Reports incompatible layouts and malformed scalar values.
    pub fn visit_file(
        &mut self,
        path: [u8; 4],
        visitor: &mut impl top_state::file::Visitor,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;
        visitor.instance(
            path,
            &Schema {
                tag: Ports::CHUNK,
                version: Ports::VERSION,
                previous: Some(|prior, current: &mut Self| {
                    let mut old = PortScalarsV4::from(*current);
                    prior.decode(
                        &Schema {
                            tag: Ports::CHUNK,
                            version: 4,
                            previous: Some(|prior, current| {
                                let mut old = PortScalarsV3::from(*current);
                                prior.decode(
                                    &Schema {
                                        tag: Ports::CHUNK,
                                        version: 3,
                                        previous: None,
                                    },
                                    &mut old,
                                )?;
                                *current = old.into();
                                Ok(())
                            }),
                        },
                        &mut old,
                    )?;
                    *current = old.into();
                    Ok(())
                }),
            },
            self,
        )
    }

    /// Whether these scalars let a data-port access complete
    /// (`Ports::data_ready`).
    #[must_use]
    pub fn data_ready(&self, write: bool) -> bool {
        data_ready(
            write,
            self.locked,
            self.dma.phase,
            self.count,
            self.buffer,
            self.raster.code,
        )
    }

    /// Whether a data-port write's effect finds a free FIFO entry
    /// (`Ports::write_data`). A write is readied only when `data_ready`,
    /// but a DMA slot between its grant and its effect can make the DMA
    /// unsupported, which does not stop the write.
    #[must_use]
    pub const fn accepts_data_write(&self) -> bool {
        accepts_write(self.count, self.locked)
    }

    /// The 68000 interrupt level these scalars drive (`Raster::ipl`).
    #[must_use]
    pub fn ipl(&self) -> u8 {
        self.raster.ipl()
    }

    /// Whether the Z80 INT line can stand asserted at this raster position
    /// (`Scalars::z80_int_may_stand`).
    #[must_use]
    pub const fn z80_int_may_stand(&self) -> bool {
        self.raster.z80_int_may_stand()
    }

    /// Whether these scalars hold the 68000 bus request (`Ports::bus_request`).
    #[must_use]
    pub fn bus_request(&self) -> bool {
        self.dma.phase == DmaPhase::Bus
    }
}

impl Stateful for Ports {
    type Config = Config;
    type Scalars = PortScalars;
    const CHUNK: [u8; 4] = *b"VDP ";
    const VERSION: u16 = 5;
    fn config(&self) -> &Config {
        self.raster.config()
    }
    fn save_scalars(&self, s: &mut PortScalars) {
        *s = self.scalars();
    }
    fn load_scalars(&mut self, s: &PortScalars) {
        self.mode4_picture = s.mode4;
        self.raster.load_scalars(&s.raster);
        self.address_high = s.address_high;
        self.fifo = s.fifo;
        self.count = s.count;
        self.residue = s.residue;
        self.prefetch = s.prefetch;
        self.fetch_address = s.fetch_address;
        self.fetch_code = s.fetch_code;
        self.first_byte = s.first_byte;
        self.buffer = s.buffer;
        self.locked = s.locked;
        self.dma = s.dma;
        self.picture = s.picture;
        self.refresh_plane_size();
        self.refresh_line();
        self.refresh_sample_plan();
    }
    fn validate(s: &PortScalars, c: &Config) -> Result<(), StateError> {
        if !s.mode4.valid() {
            return Err(StateError::InvalidScalar);
        }
        if s.count > 4
            || s.fifo[usize::from(s.count.min(4))..]
                .iter()
                .any(|e| e.address != 0 || e.delay != 0 || e.second_byte)
            || (s.prefetch && s.buffer.is_some())
            || (s.first_byte.is_some() && !s.prefetch)
        {
            return Err(StateError::InvalidScalar);
        }
        Raster::validate(&s.raster, c)
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.vram);
        f(&self.cram);
        f(&self.vsram);
        if let Some(pbc) = &self.pbc {
            f(pbc.block());
        }
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.vram);
        f(&mut self.cram);
        self.refresh_palette();
        f(&mut self.vsram);
        if let Some(pbc) = &mut self.pbc {
            f(pbc.block_mut());
        }
    }
}

impl Ports {
    /// Mode 4 pattern slot, given the two word addresses generated by the SMS
    /// sequencer. Four bitplane bytes cover eight output pixels. The full slot
    /// string and nametable layout are missing from vdp.md (U-0002).
    #[must_use]
    pub fn mode4_pattern_row(&self, words: [u16; 2]) -> [u8; 8] {
        let mut planes = [0; 4];
        for (pair, word) in planes.chunks_exact_mut(2).zip(words) {
            let (data, _extra) = self.mode4_fetch(word);
            pair.copy_from_slice(&data.to_be_bytes());
        }
        crate::mode4_planes::unpack(planes)
    }
    /// Driven and discarded words of one SMS fetch. The extra address
    /// crosses the 16 KiB boundary without wrapping (vdp.md, 128 KiB mode).
    #[must_use]
    pub fn mode4_fetch(&self, byte_address: u16) -> (u16, u16) {
        let a = usize::from(byte_address & 0x3ffe);
        let ram = self.vram.bytes();
        let word = |i: usize| u16::from_le_bytes([ram[i], ram[i + 1]]);
        (word(a), word(a + 512))
    }
}

#[cfg(test)]
mod fill_migration_tests {
    use super::*;
    use crate::{Level4Ack, PalInterlace, Region};

    #[test]
    fn v4_running_vram_fill_keeps_its_byte_and_live_address() {
        let config = Config {
            region: Region::Ntsc,
            pal_interlace: PalInterlace::Fixed313,
            level4_ack: Level4Ack::Horizontal,
        };
        let mut ports = Ports::new(config, 42);
        let mut old = PortScalarsV4::from(ports.scalars());
        assert_eq!(
            top_state::file::layout::<PortScalarsV4>(),
            0xadbe_7b89_ac69_578b
        );
        old.raster.reg[1] = 0x14;
        old.raster.reg[19] = 1;
        old.raster.reg[23] = 0x80;
        old.raster.code = 33;
        old.raster.address = 0x4120;
        old.dma.phase = DmaPhase::Fill;
        old.dma.byte = 0x5a;
        let migrated = old.into();
        Ports::validate(&migrated, &config).unwrap();
        ports.load_scalars(&migrated);
        ports.write_control(0x4010);
        ports.service_slot(Access::External);
        assert_eq!(ports.debug_view().vram[0x4011], 0x5a);
        assert_eq!(ports.dma_phase(), DmaPhase::Idle);
    }
}
