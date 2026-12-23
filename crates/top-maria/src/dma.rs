// SPDX-License-Identifier: MPL-2.0
//! Ordered logical bus transaction and charged wait (quirks 3, 4 and 6–9).

use top_state::{Pod, pod_enum};

use crate::{LINE_DOTS, LineRam, Maria, Region, Zone, raster::PackedLineRam};

/// Dot at which MARIA swaps Line RAM and may request SALLY's bus.
pub const DMA_DOT: u16 = 28;
const LIMIT: u16 = 430;
const BASE_CHARGE: u16 = 16;
const MAX_CHARGE: u16 = LIMIT - 1 + 10 + 8 + 17;
// At most this many headers fit below the admission limit. Each can have
// 32 map entries with up to two pattern reads each, even though charges
// tighten that bound in practice. Add two DLL entries and an end marker.
const MAX_READS: u16 = (LIMIT - BASE_CHARGE).div_ceil(8) * (5 + 32 * 3) + 8;
const MAX_HANDOFF_DOTS: u64 = 5;

// DMA holds for complete fast-cycle durations, or until line wrap on overrun.
fn release_dot(request: u64, charge: u16) -> u64 {
    request
        + u64::from(if charge >= LIMIT {
            LINE_DOTS - DMA_DOT
        } else {
            charge.div_ceil(4) * 4
        })
}

/// Chip-side bus lifecycle. The board arbitrates the physical handoff.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaBus {
    /// No MARIA HALT request.
    Idle,
    /// HALT requested and an earlier CPU grant may still be in flight.
    Requested,
    /// MARIA can issue its ordered logical reads at the grant timestamp.
    Granted,
    /// All reads are done. HALT remains asserted until the charged deadline.
    Holding,
}

/// The role of one logical DMA read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FetchKind {
    /// DLL entry byte or the line-16 lookahead flag byte.
    Dll,
    /// DL header byte, including the two bytes of a terminator.
    Header,
    /// Character-map byte before its graphics bytes.
    Map,
    /// Direct or indirect pattern byte.
    Graphics,
}

/// One read on the logical DMA bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaAccess {
    /// Raw address before any board decoding.
    pub address: u16,
    /// Zero-based ordinal at the board's grant timestamp.
    pub ordinal: u16,
    /// DLL, header, map, or pattern.
    pub kind: FetchKind,
}

impl DmaAccess {
    /// Whether MARIA satisfies this logical read with the profile's raw-low zero.
    #[must_use]
    pub const fn forced_zero(self) -> bool {
        self.address < 0x20
    }
}

/// Board-provided MARIA memory view. Called once per external read at the
/// grant timestamp, in ordinal order. Raw addresses below `$0020` are
/// satisfied internally and are still reported by [`DmaStep::Read`].
pub trait DmaMemory {
    /// Returns the byte seen by MARIA for this access.
    fn read_dma(&mut self, access: DmaAccess) -> u8;
}

/// The next unit suppressed by the admission threshold, if any.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cutoff {
    /// The DL terminator was reached.
    None = 0,
    /// The budget ran out before inspecting the next header.
    Header = 1,
    /// The budget ran out with more data left in the current object.
    Graphics = 2,
}

pod_enum!(Cutoff: u8 { None = 0, Header = 1, Graphics = 2 });

/// Accounting and delivery schedule of a complete logical pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaPass {
    /// Dot-28 request timestamp, even if the bus grant was later.
    pub request_dot: u64,
    /// Total charged clocks including shutdown.
    pub charged_dots: u16,
    /// Release timestamp in absolute MARIA dots.
    pub release_dot: u64,
    /// Whether execution stopped at the admission threshold.
    pub cutoff: Cutoff,
    /// Whether a DLI is scheduled for the release timestamp.
    pub dli: bool,
}

/// Progress from one call to [`Maria::step_dma`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaStep {
    /// No granted transaction is in progress.
    Inactive,
    /// One logical read consumed. Its effects are now in the continuation.
    Read(DmaAccess, u8),
    /// Shutdown complete and the HALT deadline installed.
    Complete(DmaPass),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Phase {
    Idle = 0,
    Requested = 1,
    FirstDll = 2,
    Header = 3,
    Object = 4,
    FirstPattern = 5,
    SecondPattern = 6,
    Shutdown = 7,
    NextDll = 8,
    LeadInLookahead = 9,
    Complete = 10,
    Hold = 11,
}

pod_enum!(Phase: u8 {
    Idle = 0, Requested = 1, FirstDll = 2, Header = 3, Object = 4,
    FirstPattern = 5, SecondPattern = 6, Shutdown = 7, NextDll = 8,
    LeadInLookahead = 9, Complete = 10, Hold = 11,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Dma {
    #[id(1)]
    pub(crate) phase: Phase,
    #[id(2)]
    request: u64,
    #[id(3)]
    pub(crate) release: u64,
    #[id(4)]
    charge: u16,
    #[id(5)]
    ordinal: u16,
    #[id(6)]
    lead_in: bool,
    #[id(7)]
    pub(crate) dli: bool,
    #[id(8)]
    list: u16,
    #[id(9)]
    bytes: [u8; 5],
    #[id(10)]
    bytes_read: u8,
    #[id(11)]
    pub(crate) object: Object,
    #[id(12)]
    cutoff: Cutoff,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Object {
    #[id(1)]
    source: u16,
    #[id(2)]
    remaining: u8,
    #[id(3)]
    pub(crate) palette: u8,
    #[id(4)]
    pub(crate) hpos: u8,
    #[id(5)]
    indirect: bool,
    #[id(6)]
    hole_seen: bool,
    #[id(7)]
    pattern: u16,
    #[id(8)]
    double_width: bool,
}

impl Dma {
    pub(crate) const IDLE: Self = Self {
        phase: Phase::Idle,
        request: 0,
        release: 0,
        charge: 0,
        ordinal: 0,
        lead_in: false,
        dli: false,
        list: 0,
        bytes: [0; 5],
        bytes_read: 0,
        object: Object {
            source: 0,
            remaining: 0,
            palette: 0,
            hpos: 0,
            indirect: false,
            hole_seen: false,
            pattern: 0,
            double_width: false,
        },
        cutoff: Cutoff::None,
    };

    pub(crate) const fn requested(dot: u64, lead_in: bool) -> Self {
        Self {
            phase: Phase::Requested,
            request: dot,
            charge: BASE_CHARGE,
            lead_in,
            ..Self::IDLE
        }
    }

    pub(crate) fn valid(&self, next_dot: u64, started: bool, region: Region) -> bool {
        if self.phase == Phase::Idle {
            return *self == Self::IDLE;
        }
        let line_dots = u64::from(LINE_DOTS);
        let line = (self.request / line_dots) % u64::from(region.field_lines());
        if self.request >= next_dot
            || self.request % line_dots != u64::from(DMA_DOT)
            || !(16..u64::from(region.vblank_line())).contains(&line)
            || self.lead_in != (line == 16)
            || !(BASE_CHARGE..=MAX_CHARGE).contains(&self.charge)
            || self.ordinal > MAX_READS
            || self.object.palette >= 8
            || self.object.remaining > 32
        {
            return false;
        }
        if self.phase == Phase::Hold {
            return self.release == release_dot(self.request, self.charge)
                && (next_dot < self.release || (next_dot == self.release && !started))
                && *self
                    == Self {
                        phase: Phase::Hold,
                        request: self.request,
                        release: self.release,
                        charge: self.charge,
                        lead_in: self.lead_in,
                        dli: self.dli,
                        ..Self::IDLE
                    };
        }
        let pin_dot = if started { next_dot } else { next_dot - 1 };
        if self.release != 0 || pin_dot - self.request > MAX_HANDOFF_DOTS {
            return false;
        }
        match self.phase {
            Phase::Requested => *self == Self::requested(self.request, self.lead_in),
            Phase::FirstDll => {
                self.lead_in
                    && self.bytes_read < 3
                    && u16::from(self.bytes_read) == self.ordinal
                    && self.object == Self::IDLE.object
                    && self.charge == BASE_CHARGE
            }
            Phase::NextDll => !self.lead_in && self.bytes_read < 3,
            Phase::Header => {
                self.bytes_read < self.header_len()
                    && self.object.remaining == 0
                    && (self.bytes_read < 2 || self.bytes[1] & 0x5f != 0)
            }
            Phase::Object => self.bytes_read == 0 && self.object.remaining > 0,
            Phase::FirstPattern => {
                self.bytes_read == 0 && self.object.indirect && self.object.remaining > 0
            }
            Phase::SecondPattern => {
                self.bytes_read == 0
                    && self.object.indirect
                    && self.object.double_width
                    && self.object.remaining > 0
            }
            Phase::LeadInLookahead => self.bytes_read == 0 && self.lead_in,
            Phase::Shutdown => match self.cutoff {
                Cutoff::None => self.bytes_read == 2 && self.bytes[1] & 0x5f == 0,
                Cutoff::Header => self.bytes_read == 0 && self.object.remaining == 0,
                Cutoff::Graphics => self.bytes_read == 0 && self.object.remaining > 0,
            },
            Phase::Complete => self.bytes_read == 0,
            Phase::Idle | Phase::Hold => false,
        }
    }

    fn header_len(&self) -> u8 {
        let width_code = self.bytes[1] & 0x1f;
        if self.bytes_read >= 2 && width_code == 0 {
            5
        } else {
            4
        }
    }
}

impl Maria {
    /// Reports HALT and the logical transaction's ownership phase.
    #[must_use]
    pub const fn dma_bus(&self) -> DmaBus {
        match self.dma.phase {
            Phase::Idle => DmaBus::Idle,
            Phase::Requested => DmaBus::Requested,
            Phase::Hold => DmaBus::Holding,
            _ => DmaBus::Granted,
        }
    }

    /// The dot-28 request timestamp while HALT is requested or asserted.
    #[must_use]
    pub const fn dma_request_dot(&self) -> Option<u64> {
        if matches!(self.dma.phase, Phase::Idle) {
            None
        } else {
            Some(self.dma.request)
        }
    }

    /// The charged HALT release deadline, available after the logical walk.
    #[must_use]
    pub const fn dma_release_dot(&self) -> Option<u64> {
        if matches!(self.dma.phase, Phase::Hold) {
            Some(self.dma.release)
        } else {
            None
        }
    }

    /// Ordinal of the next logical read while the bus grant is active.
    /// At the end of the walk this is the number of reads already consumed.
    #[must_use]
    pub fn dma_next_ordinal(&self) -> Option<u16> {
        (self.dma_bus() == DmaBus::Granted).then_some(self.dma.ordinal)
    }

    /// Current write-mode latch, including inheritance across DMA passes.
    #[must_use]
    pub const fn write_mode(&self) -> bool {
        self.wide_cells
    }

    /// Whether the next step completes a DLL entry, updating the latched zone.
    #[must_use]
    pub const fn dma_next_read_enters_zone(&self) -> bool {
        matches!(self.dma.phase, Phase::FirstDll | Phase::NextDll) && self.dma.bytes_read == 2
    }

    /// Grants a requested pass after completion of any in-flight CPU access.
    /// Call at the board's grant timestamp, then consume logical reads
    /// in ordinal order before advancing to a later edge.
    pub fn grant_dma(&mut self) -> bool {
        if self.dma.phase != Phase::Requested {
            return false;
        }
        self.dma.list = self.zone.list;
        self.dma.phase = if self.dma.lead_in {
            Phase::FirstDll
        } else {
            Phase::Header
        };
        true
    }

    /// Advances a granted pass by at most one logical read. Bookkeeping
    /// without reads may run before or after it. The board can save after
    /// each return, including between the two bytes of a wide character.
    pub fn step_dma(&mut self, ram: &mut LineRam, memory: &mut impl DmaMemory) -> DmaStep {
        let Ok(ram) = ram.as_flattened_mut().try_into() else {
            return DmaStep::Inactive;
        };
        self.step_dma_in(ram, memory)
    }

    /// As [`Self::step_dma`], for a board with contiguous line RAM.
    pub fn step_dma_in(&mut self, ram: &mut PackedLineRam, memory: &mut impl DmaMemory) -> DmaStep {
        loop {
            match self.dma.phase {
                Phase::Idle | Phase::Requested | Phase::Hold => return DmaStep::Inactive,
                Phase::FirstDll => return self.fetch_dll(memory, self.zone.dll),
                Phase::NextDll => return self.fetch_dll(memory, self.zone.dll.wrapping_add(3)),
                Phase::LeadInLookahead => {
                    let step = self.read_dma(memory, self.zone.dll.wrapping_add(3), FetchKind::Dll);
                    self.charge_dli_flag(step.1);
                    self.dma.phase = Phase::Complete;
                    return DmaStep::Read(step.0, step.1);
                }
                Phase::Header => {
                    if self.dma.bytes_read > 0 || self.dma.charge < LIMIT {
                        return self.fetch_header(memory);
                    }
                    self.dma.cutoff = Cutoff::Header;
                    self.dma.phase = Phase::Shutdown;
                }
                Phase::Object => {
                    if self.dma.charge >= LIMIT {
                        self.dma.cutoff = Cutoff::Graphics;
                        self.dma.phase = Phase::Shutdown;
                    } else if let Some(step) = self.fetch_object(ram, memory) {
                        return step;
                    }
                }
                Phase::FirstPattern | Phase::SecondPattern => {
                    return self.fetch_pattern(ram, memory);
                }
                Phase::Shutdown => self.begin_shutdown(),
                Phase::Complete => return self.finish_pass(),
            }
        }
    }

    fn read_dma(
        &mut self,
        memory: &mut impl DmaMemory,
        address: u16,
        kind: FetchKind,
    ) -> (DmaAccess, u8) {
        let access = DmaAccess {
            address,
            ordinal: self.dma.ordinal,
            kind,
        };
        self.dma.ordinal += 1;
        let byte = if access.forced_zero() {
            0
        } else {
            memory.read_dma(access)
        };
        (access, byte)
    }

    fn fetch_dll(&mut self, memory: &mut impl DmaMemory, address: u16) -> DmaStep {
        let index = self.dma.bytes_read;
        let (access, byte) = self.read_dma(
            memory,
            address.wrapping_add(u16::from(index)),
            FetchKind::Dll,
        );
        self.dma.bytes[usize::from(index)] = byte;
        self.dma.bytes_read += 1;
        if self.dma.bytes_read == 3 {
            let [flags, hi, lo, ..] = self.dma.bytes;
            self.zone = Zone {
                dll: address,
                list: u16::from_be_bytes([hi, lo]),
                offset: flags & 15,
                hole_16: flags & 0x40 != 0,
                hole_8: flags & 0x20 != 0,
            };
            self.dma.bytes_read = 0;
            self.dma.dli = flags & 0x80 != 0;
            if self.dma.phase == Phase::FirstDll {
                self.dma.list = self.zone.list;
                self.dma.phase = Phase::Header;
            } else {
                self.dma.phase = Phase::Complete;
            }
        } else if index == 0 && self.dma.phase == Phase::NextDll {
            self.charge_dli_flag(byte);
        }
        DmaStep::Read(access, byte)
    }

    fn fetch_header(&mut self, memory: &mut impl DmaMemory) -> DmaStep {
        let index = self.dma.bytes_read;
        let address = self.dma.list.wrapping_add(u16::from(index));
        let (access, byte) = self.read_dma(memory, address, FetchKind::Header);
        self.dma.bytes[usize::from(index)] = byte;
        self.dma.bytes_read += 1;
        if index == 1 {
            if byte & 0x5f == 0 {
                self.dma.phase = Phase::Shutdown;
            } else {
                self.dma.charge += 2 * u16::from(self.dma.header_len());
            }
        }
        if self.dma.bytes_read == self.dma.header_len() {
            self.begin_object();
        }
        DmaStep::Read(access, byte)
    }

    fn begin_object(&mut self) {
        let [lo, tag, hi, fourth, fifth] = self.dma.bytes;
        let long = self.dma.header_len() == 5;
        let (attributes, hpos) = if long {
            self.wide_cells = tag & 0x80 != 0;
            (fourth, fifth)
        } else {
            (tag, fourth)
        };
        let indirect = long && tag & 0x20 != 0;
        let mut source = u16::from_le_bytes([lo, hi]);
        if !indirect {
            source = source.wrapping_add(u16::from(self.zone.offset) << 8);
        }
        self.dma.list = self.dma.list.wrapping_add(u16::from(self.dma.bytes_read));
        self.dma.bytes_read = 0;
        self.dma.object = Object {
            source,
            remaining: 32 - (attributes & 31),
            palette: attributes >> 5,
            hpos,
            indirect,
            hole_seen: false,
            pattern: 0,
            double_width: false,
        };
        self.dma.phase = Phase::Object;
    }

    fn fetch_object(
        &mut self,
        ram: &mut PackedLineRam,
        memory: &mut impl DmaMemory,
    ) -> Option<DmaStep> {
        let address = self.dma.object.source;
        self.dma.object.source = address.wrapping_add(1);
        if self.dma.object.indirect {
            let (access, byte) = self.read_dma(memory, address, FetchKind::Map);
            let pattern = u16::from_be_bytes([self.charbase.wrapping_add(self.zone.offset), byte]);
            if self.is_hole(pattern) {
                self.skip_hole();
            } else {
                self.dma.object.pattern = pattern;
                self.dma.object.double_width = self.ctrl & 0x10 != 0;
                self.dma.charge += if self.dma.object.double_width { 9 } else { 6 };
                self.dma.phase = Phase::FirstPattern;
            }
            Some(DmaStep::Read(access, byte))
        } else if self.is_hole(address) {
            self.skip_hole();
            None
        } else {
            self.dma.charge += 3;
            let (access, byte) = self.read_dma(memory, address, FetchKind::Graphics);
            self.draw_byte(ram, byte);
            self.finish_unit();
            Some(DmaStep::Read(access, byte))
        }
    }

    fn fetch_pattern(&mut self, ram: &mut PackedLineRam, memory: &mut impl DmaMemory) -> DmaStep {
        let (access, byte) = self.read_dma(memory, self.dma.object.pattern, FetchKind::Graphics);
        self.draw_byte(ram, byte);
        if self.dma.phase == Phase::FirstPattern && self.dma.object.double_width {
            self.dma.object.pattern = self.dma.object.pattern.wrapping_add(1);
            self.dma.phase = Phase::SecondPattern;
        } else {
            self.finish_unit();
        }
        DmaStep::Read(access, byte)
    }

    fn is_hole(&self, address: u16) -> bool {
        address & 0x8000 != 0
            && ((self.zone.hole_16 && address & 0x1000 != 0)
                || (self.zone.hole_8 && address & 0x0800 != 0))
    }

    fn skip_hole(&mut self) {
        if !self.dma.object.hole_seen {
            self.dma.charge += 3;
            self.dma.object.hole_seen = true;
        }
        self.finish_unit();
    }

    fn finish_unit(&mut self) {
        self.dma.object.remaining -= 1;
        self.dma.phase = if self.dma.object.remaining == 0 {
            Phase::Header
        } else {
            Phase::Object
        };
    }

    fn begin_shutdown(&mut self) {
        self.dma.bytes_read = 0;
        self.dma.phase = if self.zone.offset == 0 {
            self.dma.charge += 8;
            if self.dma.lead_in {
                Phase::LeadInLookahead
            } else {
                Phase::NextDll
            }
        } else {
            if !self.dma.lead_in {
                self.zone.offset -= 1;
            }
            Phase::Complete
        };
    }

    fn charge_dli_flag(&mut self, flags: u8) {
        if flags & 0x80 != 0 {
            self.dma.charge += 17;
        }
    }

    fn finish_pass(&mut self) -> DmaStep {
        let release = release_dot(self.dma.request, self.dma.charge);
        let pass = DmaPass {
            request_dot: self.dma.request,
            charged_dots: self.dma.charge,
            release_dot: release,
            cutoff: self.dma.cutoff,
            dli: self.dma.dli,
        };
        self.dma = Dma {
            phase: Phase::Hold,
            request: pass.request_dot,
            release,
            charge: pass.charged_dots,
            lead_in: self.dma.lead_in,
            dli: pass.dli,
            ..Dma::IDLE
        };
        DmaStep::Complete(pass)
    }
}

#[cfg(test)]
mod tests {
    use super::{BASE_CHARGE, DMA_DOT, Dma, LINE_DOTS, Phase, Region};

    #[test]
    fn rejects_a_header_cursor_left_in_an_object() {
        let request = 16 * u64::from(LINE_DOTS) + u64::from(DMA_DOT);
        let mut dma = Dma::requested(request, true);
        dma.phase = Phase::Object;
        dma.charge = BASE_CHARGE + 8;
        dma.object.remaining = 1;
        assert!(dma.valid(request + 1, false, Region::Ntsc));
        dma.bytes_read = u8::MAX;
        assert!(!dma.valid(request + 1, false, Region::Ntsc));
    }
}
