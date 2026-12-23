// SPDX-License-Identifier: MPL-2.0
//! Opt-in facts from the physical SNES bus. The collector lives in the session.

use alloc::vec::Vec;
use top_sppu::{PpuRam, Raster};
use top_time::Time;

use super::{
    Board, BusBeat, Memory,
    machine::{Machine, offset, system_bank, wram_offset},
    ppu::profile,
    witness::BusSource,
};

/// An observed byte or pair in physical SNES memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FaultCell {
    pub memory: Memory,
    pub byte: u32,
    pub width: u8,
}

impl FaultCell {
    const fn byte(memory: Memory, byte: u32) -> Self {
        Self {
            memory,
            byte,
            width: 1,
        }
    }

    const fn pair(memory: Memory, byte: u32) -> Self {
        Self {
            memory,
            byte,
            width: 2,
        }
    }
}

/// Facts emitted only during opted-in, committed board execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FaultEvent {
    Access {
        beat: BusBeat,
        storage: Option<FaultCell>,
    },
    VramBlocked {
        beat: BusBeat,
        byte: u32,
    },
    VramRefill(Option<u16>),
    VramRead {
        beat: BusBeat,
        high: bool,
    },
    Redirect {
        beat: BusBeat,
        requested: u32,
        actual: FaultCell,
    },
    WramConflict {
        at: Time,
        source: BusSource,
        a: u32,
        reverse: bool,
    },
    DmaHalt {
        at: Time,
        board: Board,
        source: BusSource,
    },
    DmaRejected {
        beat: BusBeat,
        board: Board,
    },
    ManualJoyRead(BusBeat),
    /// A result read, or a write that should have started an operation, with
    /// `remaining` cycles of the running one left at the access.
    MathBusy {
        beat: BusBeat,
        dividing: bool,
        remaining: u8,
    },
    /// The DMA dropped the A-bus side of a byte, because the address decodes to
    /// the B bus or to its own registers.
    DmaForbidden {
        at: Time,
        source: BusSource,
        a: u32,
        reverse: bool,
    },
    EchoWrite {
        at: Time,
        address: u16,
    },
}

/// Temporary observer workspace. Its tagged bytes are read only by side-effect-free PPU
/// peeks or by a copied PPU's address preload. It contains no guest memory.
pub struct FaultProbe {
    tags: PpuRam,
    palette_high_tags: PpuRam,
    pub(super) events: Vec<FaultEvent>,
}

impl Default for FaultProbe {
    fn default() -> Self {
        let mut tags = PpuRam::default();
        for word in 0..0x8000_u16 {
            let [lo, hi] = word.to_le_bytes();
            tags.write_vram_low(word, lo);
            tags.write_vram_high(word, hi);
        }
        let mut palette_high_tags = PpuRam::default();
        for index in 0..=u8::MAX {
            let lo = u16::from(index);
            tags.write_cgram_word(index, lo | ((lo & 0x7f) << 8));
            palette_high_tags.write_cgram_word(index, (lo & 0x80) << 1);
        }
        for entry in 0..128_u8 {
            tags.write_oam_byte(usize::from(entry) * 4, entry);
        }
        Self {
            tags,
            palette_high_tags,
            events: Vec::new(),
        }
    }
}

#[derive(Default)]
enum Sample {
    #[default]
    None,
    Storage(FaultCell),
    VramData {
        byte: u32,
        allowed: bool,
    },
    VramRead {
        vmadd: u16,
        word: u16,
        allowed: bool,
    },
    Cgram {
        requested: u8,
        low_index: u8,
        high_index: u8,
    },
    Oam {
        requested: u16,
        entry: Option<u8>,
    },
    Joy,
    DmaRejected,
    Math {
        dividing: bool,
        remaining: u8,
    },
}

fn io(beat: BusBeat) -> Option<u16> {
    system_bank(beat.address).then(|| offset(beat.address))
}

fn vram_allowed(m: &Machine) -> bool {
    m.state.ppu.force_blank() || m.state.raster.in_vblank()
}

impl FaultProbe {
    fn vram_word(&mut self, m: &Machine) -> u16 {
        let mut ppu = m.state.ppu;
        let mut blank = Raster::cold();
        blank.v = blank.display_end;
        let [lo, _] = ppu.vram_addr().to_le_bytes();
        ppu.write(&mut blank, &mut self.tags, 0x2116, lo);
        let peek = |register| ppu.peek(blank, &self.tags, profile(m.board), register, 0);
        u16::from_le_bytes([peek(0x2139), peek(0x213a)])
    }

    fn sample(&mut self, m: &Machine, beat: BusBeat) -> Sample {
        if let Some(byte) = wram_offset(beat.address) {
            return Sample::Storage(FaultCell::byte(
                Memory::Wram,
                u32::try_from(byte).expect("WRAM byte offset fits in 17 bits"),
            ));
        }
        let Some(reg) = io(beat) else {
            return Sample::None;
        };
        let raster = m.state.raster.inner();
        let ppu = &m.state.ppu;
        let peek = |ram, reg| ppu.peek(raster, ram, profile(m.board), reg, 0);
        match (beat.write, reg) {
            (_, 0x2180) => Sample::Storage(FaultCell::byte(Memory::Wram, m.state.wram_addr)),
            (true, 0x2118..=0x2119) => Sample::VramData {
                byte: 2 * u32::from(self.vram_word(m)) + u32::from(reg & 1),
                allowed: vram_allowed(m),
            },
            (false, 0x2139..=0x213a) => Sample::VramRead {
                vmadd: ppu.vram_addr(),
                word: self.vram_word(m),
                allowed: vram_allowed(m),
            },
            (true, 0x2122) | (false, 0x213b) => Sample::Cgram {
                requested: ppu.cgadd(),
                low_index: peek(&self.tags, 0x213b),
                high_index: (peek(&self.tags, 0x213b) & 0x7f)
                    | ((peek(&self.palette_high_tags, 0x213b) & 1) << 7),
            },
            (true, 0x2104) | (false, 0x2138) => Sample::Oam {
                requested: ppu.oam_addr(),
                entry: (!ppu.force_blank() && !raster.in_vblank())
                    .then(|| peek(&self.tags, 0x2138)),
            },
            (false, 0x4016..=0x4017) if m.peek(0x4212) & 1 != 0 => Sample::Joy,
            (true, 0x420b) if beat.data != 0 && m.state.dma.inidisp_pending() => {
                Sample::DmaRejected
            }
            (true, 0x4203 | 0x4206) | (false, 0x4214..=0x4217) => {
                let (dividing, remaining) = m.state.math.busy_state();
                Sample::Math {
                    dividing,
                    remaining,
                }
            }
            _ => Sample::None,
        }
    }

    #[allow(clippy::needless_pass_by_value)]
    fn finish(&mut self, m: &Machine, beat: BusBeat, sample: Sample) {
        let storage = match sample {
            Sample::Storage(cell) => Some(cell),
            Sample::VramData { byte, allowed } => {
                if !allowed {
                    self.events.push(FaultEvent::VramBlocked { beat, byte });
                }
                allowed.then(|| FaultCell::byte(Memory::Vram, byte))
            }
            Sample::VramRead {
                vmadd,
                word,
                allowed,
            } => {
                self.events.push(FaultEvent::VramRead {
                    beat,
                    high: io(beat) == Some(0x213a),
                });
                if m.state.ppu.vram_addr() != vmadd {
                    self.events
                        .push(FaultEvent::VramRefill(allowed.then_some(word)));
                }
                None
            }
            Sample::Cgram {
                requested,
                low_index,
                high_index,
            } => {
                let high = requested != m.state.ppu.cgadd();
                let actual = if high { high_index } else { low_index };
                let byte = 2 * u32::from(actual);
                if beat.write {
                    high.then(|| {
                        self.destination(
                            beat,
                            2 * u32::from(requested),
                            FaultCell::pair(Memory::Cgram, byte),
                        )
                    })
                } else {
                    Some(FaultCell::byte(Memory::Cgram, byte + u32::from(high)))
                }
            }
            Sample::Oam { requested, entry } => self.oam(beat, requested, entry),
            Sample::Joy => {
                self.events.push(FaultEvent::ManualJoyRead(beat));
                None
            }
            Sample::DmaRejected => {
                self.events.push(FaultEvent::DmaRejected {
                    beat,
                    board: m.board,
                });
                None
            }
            Sample::Math {
                dividing,
                remaining,
            } => {
                // A write on the last cycle finds no cycle left and still starts nothing.
                let refused = beat.write && m.state.math.busy_state().1 == 0;
                if remaining != 0 || refused {
                    self.events.push(FaultEvent::MathBusy {
                        beat,
                        dividing,
                        remaining,
                    });
                }
                None
            }
            Sample::None => {
                if beat.write && matches!(io(beat), Some(0x2116..=0x2117)) {
                    let word = vram_allowed(m).then(|| self.vram_word(m));
                    self.events.push(FaultEvent::VramRefill(word));
                }
                None
            }
        };
        if storage.is_some()
            || matches!(
                io(beat),
                Some(0x2181..=0x2183 | 0x4203 | 0x4206 | 0x4216..=0x4217)
            )
        {
            self.events.push(FaultEvent::Access { beat, storage });
        }
    }

    fn oam(&mut self, beat: BusBeat, requested: u16, entry: Option<u8>) -> Option<FaultCell> {
        let cpu = u32::from(if requested < 0x200 {
            requested
        } else {
            0x200 | (requested & 0x1f)
        });
        if let Some(entry) = entry {
            let entry = u32::from(entry);
            if beat.write {
                let cell = FaultCell::byte(Memory::Oam, 0x200 + entry / 4);
                return Some(self.destination(beat, cpu, cell));
            }
            return Some(FaultCell::byte(Memory::Oam, entry * 4));
        }
        if !beat.write || requested >= 0x200 {
            Some(FaultCell::byte(Memory::Oam, cpu))
        } else {
            (requested & 1 != 0).then(|| FaultCell::pair(Memory::Oam, cpu - 1))
        }
    }

    fn destination(&mut self, beat: BusBeat, requested: u32, actual: FaultCell) -> FaultCell {
        if requested != actual.byte {
            self.events.push(FaultEvent::Redirect {
                beat,
                requested,
                actual,
            });
        }
        actual
    }
}

pub(super) trait BusAccess {
    const WANTS_METADATA: bool;
    fn read(&mut self, m: &mut Machine, beat: BusBeat) -> u8;
    fn write(&mut self, m: &mut Machine, beat: BusBeat, math_finished: bool);
    fn fault(&mut self, event: FaultEvent);
}

pub(super) struct BoardBus<'a> {
    /// Absent in a quiet run, which then makes no call per bus strobe.
    pub(super) strobe: Option<&'a mut dyn FnMut(BusBeat)>,
    pub(super) faults: Option<&'a mut FaultProbe>,
    pub(super) events: Option<&'a mut alloc::vec::Vec<super::RasterEvent>>,
}

impl BusAccess for BoardBus<'_> {
    const WANTS_METADATA: bool = true;

    fn read(&mut self, m: &mut Machine, beat: BusBeat) -> u8 {
        BoardBus::read(self, m, beat)
    }

    fn write(&mut self, m: &mut Machine, beat: BusBeat, math_finished: bool) {
        BoardBus::write(self, m, beat, math_finished);
    }

    fn fault(&mut self, event: FaultEvent) {
        BoardBus::fault(self, event);
    }
}

impl BoardBus<'_> {
    pub(super) fn read(&mut self, m: &mut Machine, mut beat: BusBeat) -> u8 {
        let before = self
            .events
            .as_ref()
            .map(|_| super::events::EventIo::from(&m.state.io));
        if let Some(probe) = self.faults.as_deref_mut() {
            let sample = probe.sample(m, beat);
            beat.data = m.read_from(beat.address, beat.at.edge, beat.source);
            probe.finish(m, beat, sample);
        } else {
            beat.data = m.read_from(beat.address, beat.at.edge, beat.source);
        }
        if let (Some(events), Some(before)) = (self.events.as_deref_mut(), before) {
            m.emit_bus_events(beat, before, events);
        }
        if let Some(strobe) = &mut self.strobe {
            strobe(beat);
        }
        beat.data
    }

    pub(super) fn write(&mut self, m: &mut Machine, mut beat: BusBeat, math_finished: bool) {
        let write = |m: &mut Machine, beat: &mut BusBeat| {
            beat.raster_write = m.write_from(
                beat.address,
                beat.data,
                beat.at.edge,
                math_finished,
                beat.source,
            );
        };
        let before = self
            .events
            .as_ref()
            .map(|_| super::events::EventIo::from(&m.state.io));
        if let Some(probe) = self.faults.as_deref_mut() {
            let sample = probe.sample(m, beat);
            write(m, &mut beat);
            probe.finish(m, beat, sample);
        } else {
            write(m, &mut beat);
        }
        if let (Some(events), Some(before)) = (self.events.as_deref_mut(), before) {
            m.emit_bus_events(beat, before, events);
        }
        if let Some(strobe) = &mut self.strobe {
            strobe(beat);
        }
    }

    pub(super) fn fault(&mut self, event: FaultEvent) {
        if let Some(probe) = self.faults.as_deref_mut() {
            probe.events.push(event);
        }
    }
}
