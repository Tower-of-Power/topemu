// SPDX-License-Identifier: MPL-2.0
//! Slot, 6116 address wiring and event order on the shared crystal.

mod state;
pub use state::{BoardState, Contacts, Scalars};

use alloc::sync::Arc;
use top_m6801::{Inputs as Pins, M6801, Phase, Rom, Signals, Target};
use top_mc6847::{DOTS_PER_CLOCK, FetchRequest, FetchSample, Mc6847, ModePins, VideoBus};
use top_state::{MemBlock, MemClass, MemId};

use crate::{CharacterRows, DECAY_TICKS, DOT_TICKS, DotOutput, IRQ_TICKS, Inputs, Sound, Variant};

pub const VRAM_LEN: usize = 1 << 11;
const OPEN_BUS: u8 = 0xff;
const MODE_6: u8 = 0b110;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaError {
    ProgramSize(usize),
}

/// A fitted cartridge includes the CPU. Length alone cannot select its variant.
#[derive(Clone, Eq, PartialEq)]
pub struct Cartridge {
    mcu: M6801,
    program: Arc<Rom>,
}

impl Cartridge {
    /// Fit a raw mask image to an explicitly identified part.
    ///
    /// # Errors
    /// Returns the supplied byte count for any length other than 4096.
    pub fn new(image: Arc<[u8]>, part: Variant) -> Result<Self, MediaError> {
        let program = image
            .try_into()
            .map_err(|bytes: Arc<[u8]>| MediaError::ProgramSize(bytes.len()))?;
        Ok(Self {
            mcu: M6801::new(part),
            program,
        })
    }

    #[must_use]
    pub fn variant(&self) -> Variant {
        self.mcu.variant()
    }

    #[must_use]
    pub fn image(&self) -> &Rom {
        &self.program
    }
}

struct VideoRam(MemBlock);

impl Clone for VideoRam {
    fn clone(&self) -> Self {
        let mut copy = Self::new();
        assert!(copy.0.write(0, self.0.bytes()));
        copy
    }
}

impl PartialEq for VideoRam {
    fn eq(&self, other: &Self) -> bool {
        self.0.bytes() == other.0.bytes()
    }
}

impl Eq for VideoRam {}

impl VideoRam {
    fn new() -> Self {
        Self(MemBlock::new(
            MemId {
                path: [3, 0, 0, 0],
                key: 1,
            },
            MemClass::Volatile,
            VRAM_LEN,
        ))
    }

    fn read(&self, address: u16) -> u8 {
        match address {
            0x1000..=0x17ff => self.0.bytes()[usize::from(address - 0x1000)],
            _ => OPEN_BUS,
        }
    }
}

impl VideoBus for VideoRam {
    fn fetch(&mut self, request: FetchRequest) -> FetchSample {
        // MS remains high. Only the VDG side wraps on eleven address lines.
        let data = self.0.bytes()[usize::from(request.address) & (VRAM_LEN - 1)];
        FetchSample::new(data, request.pins.with_inv(data & 0x40 != 0))
    }
}

fn display_pins(data: u8) -> ModePins {
    ModePins::POWER_ON
        .with_gm1(data & 1 != 0)
        .with_gm0(data & 2 != 0)
        .with_int_ext(data & 4 != 0)
        .with_as(data & 8 != 0)
        .with_ag(data & 0x10 != 0)
        .with_css(data & 0x20 != 0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Output {
    Dot(DotOutput),
    /// Mean mono level over the preceding sample interval, in Q24.
    Sample(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeError {
    Backwards,
    Horizon,
}

/// Live board state. Cloning preserves incomplete transfers, display shifts,
/// IRQ duration and sample area. The immutable cartridge image stays shared.
#[derive(Clone, Eq, PartialEq)]
pub struct Board {
    slot: Cartridge,
    vdg: Mc6847,
    characters: CharacterRows,
    ram: VideoRam,
    pending: Option<u16>,
    sound: Sound,
    pub inputs: Inputs,
    tick: u64,
    next_dot: u64,
    // Oscillator phase at the last reset release, modulo one E cycle.
    phase_origin: u8,
    irq_end: Option<u64>,
}

impl Board {
    #[must_use]
    pub fn new(slot: Cartridge, characters: CharacterRows) -> Self {
        Self {
            slot,
            vdg: Mc6847::new(),
            characters,
            ram: VideoRam::new(),
            pending: None,
            sound: Sound::new(),
            inputs: Inputs::default(),
            tick: 0,
            next_dot: 0,
            phase_origin: 0,
            irq_end: None,
        }
    }

    /// Cold start with the same two immutable masks and no held contacts.
    #[must_use]
    pub fn power_cycle(&self) -> Self {
        let slot = Cartridge {
            mcu: M6801::new(self.slot.variant()),
            program: Arc::clone(&self.slot.program),
        };
        Self::new(slot, self.characters)
    }

    /// Warm reset at the current cut. Release the port drivers and abandon
    /// the bus cycle. The powered console and both RAMs keep their state.
    pub fn reset(&mut self) {
        let accepted = self.slot.mcu.reset(MODE_6);
        debug_assert!(accepted);
        self.pending = None;
        self.phase_origin = (self.tick.div_ceil(crate::CLOCK_TICKS) % 4).to_le_bytes()[0];
        self.sound.drive(self.tick, 0);
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.tick
    }

    #[must_use]
    pub const fn mcu(&self) -> &M6801 {
        &self.slot.mcu
    }

    #[must_use]
    pub fn program(&self) -> &Rom {
        self.slot.image()
    }

    #[must_use]
    pub const fn vdg(&self) -> &Mc6847 {
        &self.vdg
    }

    /// Current bytes of the shared 6116.
    ///
    /// # Panics
    /// Only if the state owner replaced the fixed-size memory block.
    #[must_use]
    pub fn vram(&self) -> &[u8; VRAM_LEN] {
        self.ram.0.bytes().try_into().expect("fixed 6116 geometry")
    }

    #[must_use]
    pub const fn vram_block(&self) -> &MemBlock {
        &self.ram.0
    }

    pub fn vram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.ram.0
    }

    #[must_use]
    pub const fn sound(&self) -> &Sound {
        &self.sound
    }

    #[must_use]
    pub const fn irq1_low(&self) -> bool {
        self.irq_end.is_some()
    }

    /// Absolute tick of the pending release, including a release due at this cut.
    #[must_use]
    pub const fn irq1_release(&self) -> Option<u64> {
        self.irq_end
    }

    /// Physical address held between falling AS and falling E.
    #[must_use]
    pub const fn pending_address(&self) -> Option<u16> {
        self.pending
    }

    fn pins(&self, signals: Signals) -> Pins {
        let p1 = 0x1f | (u8::from(self.vdg.signals().hs_pin()) << 7);
        Pins {
            p1,
            p2: self.inputs.returns(signals.p1.resolve(p1)),
            irq1_low: self.irq1_low(),
            ..Pins::default()
        }
    }

    /// Inspect a logical CPU address with current DDRs, without issuing
    /// a bus strobe or starting an MCU status acknowledgement.
    #[must_use]
    pub fn peek(&self, address: u16) -> u8 {
        let signals = self.mcu().signals();
        let mut pins = self.pins(signals);
        if self.mcu().target(address) == Target::External {
            let physical = address | (u16::from(!signals.p4.mask) << 8);
            pins.p3 = self.ram.read(physical);
        }
        self.mcu().peek(address, self.slot.image(), pins)
    }

    fn transfer(&mut self, address: u16, write: Option<u8>, pins: &mut Pins) {
        match (address, write) {
            (_, None) => pins.p3 = self.ram.read(address),
            (0x1000..=0x17ff, Some(data)) => {
                assert!(self.ram.0.set(usize::from(address - 0x1000), data));
            }
            (0x2000, Some(data)) => self.vdg.set_pins(display_pins(data)),
            _ => {}
        }
    }

    fn clock_mcu(&mut self) {
        let signals = self.mcu().signals();
        let mut pins = self.pins(signals);
        if signals.target == Target::External {
            match signals.phase {
                Phase::Address => self.pending = Some(signals.external_address(pins.p4)),
                Phase::Sample => {
                    let address = self.pending.take().expect("external cycle passed AS");
                    self.transfer(address, signals.write, &mut pins);
                }
                Phase::Turnaround | Phase::Data => {}
            }
        }
        self.slot.mcu.clock(&self.slot.program, pins);
        if signals.phase == Phase::Sample {
            // P15 and P16 can change on a data or direction write.
            self.sound
                .drive(self.tick, self.mcu().signals().p1.resolve(0));
        }
    }

    fn clock_dot(&mut self) -> DotOutput {
        let dot = self.vdg.step_dot(&mut self.ram, &self.characters);
        if dot.fs_fell {
            self.irq_end = Some(self.tick + IRQ_TICKS);
        }
        if dot.dot % DOTS_PER_CLOCK == 0 {
            self.clock_mcu();
        }
        self.next_dot += DOT_TICKS;
        dot
    }

    /// Consume events in `[tick(), end)`. Apply contact changes at a cut
    /// before running again. Output timestamps are absolute board ticks.
    /// The sample ending on a dot edge precedes the new dot.
    ///
    /// # Errors
    /// Rejects backwards cuts or insufficient headroom for the longest
    /// future deadline (one decay period), without advancing the board.
    pub fn run_until(
        &mut self,
        end: u64,
        mut emit: impl FnMut(u64, Output),
    ) -> Result<(), TimeError> {
        if end < self.tick {
            return Err(TimeError::Backwards);
        }
        if end.checked_add(DECAY_TICKS).is_none() {
            return Err(TimeError::Horizon);
        }
        while self.tick < end {
            if self.irq_end == Some(self.tick) {
                self.irq_end = None;
            }
            if let Some(sample) = self.sound.clock(self.tick) {
                emit(self.tick, Output::Sample(sample));
            }
            if self.tick == self.next_dot {
                emit(self.tick, Output::Dot(self.clock_dot()));
            }
            let next = end
                .min(self.next_dot)
                .min(self.irq_end.unwrap_or(u64::MAX))
                .min(self.sound.next_event());
            self.sound.integrate(next - self.tick);
            self.tick = next;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_display_side_wraps_at_eleven_bits() {
        let mut ram = VideoRam::new();
        assert!(ram.0.set(0, 0x40));
        assert!(ram.0.set(VRAM_LEN - 1, 0x80));
        for (address, data) in [(0x7ff, 0x80), (0x800, 0x40), (0x1fff, 0x80)] {
            let sample = ram.fetch(FetchRequest {
                address,
                row_in_cell: 0,
                pins: ModePins::POWER_ON,
                address_driven: true,
            });
            assert_eq!(sample.data, data);
            assert_eq!(sample.pins.inv(), data == 0x40);
            assert!(!sample.pins.a_s());
        }
        assert_eq!(ram.read(0x1800), OPEN_BUS);
    }
}
