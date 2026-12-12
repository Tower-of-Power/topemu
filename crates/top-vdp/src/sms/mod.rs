// SPDX-License-Identifier: MPL-2.0
//! Native byte-wide Master System and Game Gear VDPs on the export NTSC clock grid.

mod legacy;
mod ports;
mod raster;
pub(crate) mod render;
#[cfg(test)]
mod tests;

pub use raster::{
    DOT_TICKS, DOTS_PER_LINE, FIELD_TICKS, LINES_PER_FIELD, PAL_LINES_PER_FIELD, source_x,
};
pub use render::{
    SOURCE_WIDTH, VideoAperture, VideoFrame, VideoSample, VideoSignal, vertical_blank,
};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_enum, pod_struct};

use ports::Transfer;
use raster::Raster;
use render::Picture;

pub const SMS2_BOOT_REGISTERS: [u8; 11] = [0x36, 0xa0, 0xff, 0xff, 0xff, 0xff, 0xfb, 0, 0, 0, 0xff];
pub const GG_BOOT_REGISTERS: [u8; 11] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];

const VRAM_MASK: u16 = 0x3fff;
const FRAME: u8 = 0x80;
const OVERFLOW: u8 = 0x40;
const COLLISION: u8 = 0x20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Revision {
    Sms2,
    GameGear3155377,
    Sms1,
}

impl Revision {
    #[must_use]
    pub const fn boot_registers(self) -> [u8; 11] {
        match self {
            Self::Sms1 | Self::Sms2 => SMS2_BOOT_REGISTERS,
            Self::GameGear3155377 => GG_BOOT_REGISTERS,
        }
    }

    #[must_use]
    pub const fn cram_bytes(self) -> usize {
        match self {
            Self::Sms1 | Self::Sms2 => 32,
            Self::GameGear3155377 => 64,
        }
    }

    // U-0406: revision-specific low bits when no overflow is pending.
    const fn idle_status(self) -> u8 {
        match self {
            Self::Sms1 | Self::Sms2 => 0x1f,
            Self::GameGear3155377 => 0x10,
        }
    }
}

/// Video chip and television timing selected at power-on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    revision: Revision,
    pal: bool,
}

impl Config {
    #[must_use]
    pub const fn new(revision: Revision, pal: bool) -> Self {
        Self {
            revision,
            pal: pal && !matches!(revision, Revision::GameGear3155377),
        }
    }

    #[must_use]
    pub const fn lines_per_field(self) -> u16 {
        if self.pal {
            PAL_LINES_PER_FIELD
        } else {
            LINES_PER_FIELD
        }
    }
}

pub struct Vdp {
    config: Config,
    state: Scalars,
    vram: MemBlock,
    cram: MemBlock,
}

// Keep the first File schema available for migration. The field IDs of the
// existing state remain the same in the current schema.
macro_rules! scalar_schemas {
    ($( $id:literal => $field:ident : $ty:ty $(=> $lo:tt .. $hi:tt)? ),+ $(,)?) => {
        #[derive(Clone, Copy, Default)]
        pub struct Scalars {
            $($field: $ty,)+
            legacy: legacy::Picture,
        }

        pod_struct!(Scalars {
            $($id => $field: $ty $(=> $lo .. $hi)?,)+
            14 => legacy: legacy::Picture,
        });

        #[derive(Clone, Copy, Default)]
        struct ScalarsV1 {
            $($field: $ty,)+
        }

        pod_struct!(ScalarsV1 { $($id => $field: $ty $(=> $lo .. $hi)?),+ });

        impl From<ScalarsV1> for Scalars {
            fn from(old: ScalarsV1) -> Self {
                Self {
                    $($field: old.$field,)+
                    legacy: legacy::Picture::from_v1(&old.registers),
                }
            }
        }
    };
}

scalar_schemas! {
    1 => registers: [u8; 11], 2 => raster: Raster, 3 => address: u16 => 0..0x4000,
    4 => code: u8 => 0..4, 5 => read_buffer: u8, 6 => second_command_byte: bool,
    7 => transfer: Option<Transfer>, 8 => h_latch: u8, 9 => sprite_status: u8 => 0..0x80,
    10 => frame_irq: FrameIrq, 11 => line_pending: bool, 12 => picture: Picture,
    13 => colour_latch: u8,
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum FrameIrq {
    #[default]
    Clear,
    Asserted,
    Visible,
}

pod_enum!(FrameIrq: u8 { Clear = 0, Asserted = 1, Visible = 2 });

/// An immutable view of native VDP storage and in-flight register state.
#[derive(Clone, Copy)]
pub struct Debug<'a> {
    pub revision: Revision,
    pub vram: &'a [u8],
    pub cram: &'a [u8],
    pub registers: [u8; 11],
    /// Physical dot and line of the next raster phase.
    pub raster: [u16; 2],
    pub height: u16,
    pub status: u8,
    pub irq: bool,
    pub address: u16,
    pub read_buffer: u8,
    pub second_command_byte: bool,
    pub h_latch: u8,
    pub colour_latch: u8,
    pub sprite_line: Option<u16>,
    pub sprite_selected: [Option<u8>; 8],
}

impl Vdp {
    #[must_use]
    pub fn debug(&self) -> Debug<'_> {
        let (line, dot) =
            raster::position(self.state.raster.next_dot, self.config.lines_per_field());
        let (sprite_line, sprite_selected) = self.state.picture.debug_scan();
        Debug {
            revision: self.config.revision,
            vram: self.vram(),
            cram: self.cram(),
            registers: self.state.registers,
            raster: [dot, line],
            height: self.height(),
            status: self.peek_status(),
            irq: self.irq_asserted(),
            address: self.state.address,
            read_buffer: self.state.read_buffer,
            second_command_byte: self.second_command_byte(),
            h_latch: self.read_h_counter(),
            colour_latch: self.state.colour_latch,
            sprite_line,
            sprite_selected,
        }
    }

    /// Apply a timestamped debugger edit to physical CRAM, leaving the CPU
    /// command/data port state and pending transfers alone.
    ///
    /// # Panics
    /// Panics if the palette entry is outside CRAM.
    pub fn debug_set_colour(&mut self, index: u8, word: u16) {
        let index = usize::from(index);
        assert!(index < 32);
        let [lo, hi] = word.to_le_bytes();
        if self.config.revision == Revision::GameGear3155377 {
            let _ = self.cram.write(index * 2, &[lo, hi & 15]);
        } else {
            let _ = self.cram.set(index, lo & 0x3f);
        }
    }

    /// Apply the direct-boot SMS2 software-start preset (system spec §3.2).
    #[must_use]
    pub fn new() -> Self {
        Self::with_revision(Revision::Sms2)
    }

    /// Apply the selected direct-boot preset (system spec §3.2).
    #[must_use]
    pub fn with_revision(revision: Revision) -> Self {
        Self::with_config(Config::new(revision, false))
    }

    #[must_use]
    pub fn with_config(config: Config) -> Self {
        Self::with_block_path(config, *b"SVDP")
    }

    /// Build a VDP whose VRAM and CRAM belong to the supplied instance path.
    #[must_use]
    pub fn with_block_path(config: Config, path: [u8; 4]) -> Self {
        let revision = config.revision;
        let block = |key, len| MemBlock::new(MemId { path, key }, MemClass::Volatile, len);
        Self {
            config,
            state: Self::direct_boot_state(revision),
            vram: block(1, 0x4000),
            cram: block(2, revision.cram_bytes()),
        }
    }

    fn direct_boot_state(revision: Revision) -> Scalars {
        let registers = revision.boot_registers();
        Scalars {
            registers,
            raster: Raster::new(registers[10]),
            sprite_status: revision.idle_status(),
            ..Scalars::default()
        }
    }

    /// Reapply the direct-boot preset through the existing stamped blocks.
    pub fn warm_reset(&mut self) {
        self.state = Self::direct_boot_state(self.config.revision);
        let _ = self.vram.fill(0, self.vram.len(), 0);
        let _ = self.cram.fill(0, self.cram.len(), 0);
    }

    /// Cold firmware startup convention from U-0403.
    pub fn firmware_reset(&mut self) {
        self.warm_reset();
        let seed = u8::from(self.config.revision == Revision::GameGear3155377);
        self.state.registers = [0; 11];
        self.state.registers[10] = seed;
        self.state.raster = Raster::new(seed);
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.state
    }

    /// Logical assertion of the active-low Z80 /INT pin.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.state.irq_asserted()
    }

    #[must_use]
    pub const fn registers(&self) -> &[u8; 11] {
        &self.state.registers
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    #[must_use]
    pub fn cram(&self) -> &[u8] {
        self.cram.bytes()
    }
}

impl Default for Vdp {
    fn default() -> Self {
        Self::new()
    }
}

impl Scalars {
    /// Visit the SMS/GG VDP File chunk, migrating states without legacy latches.
    ///
    /// # Errors
    /// Rejects incompatible chunk versions and invalid encodings.
    pub fn visit_file<V: top_state::file::Visitor>(
        &mut self,
        visitor: &mut V,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;

        visitor.instance(
            *b"SVDP",
            &Schema {
                tag: Vdp::CHUNK,
                version: 2,
                previous: Some(|prior, current| {
                    let mut old = ScalarsV1::default();
                    prior.decode(
                        &Schema {
                            tag: Vdp::CHUNK,
                            version: 1,
                            previous: None,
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

    /// Logical assertion of the active-low Z80 /INT pin.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        (!matches!(self.frame_irq, FrameIrq::Clear) && self.registers[1] & 0x20 != 0)
            || (self.line_pending && self.registers[0] & 0x10 != 0)
    }
}

impl Stateful for Vdp {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SVDP";
    const VERSION: u16 = 4;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
    }

    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        let revision = config.revision;
        if s.address > VRAM_MASK
            || s.code > 3
            || !s.raster.valid()
            || matches!(s.h_latch, 0x94..=0xe8)
            || s.sprite_status & FRAME != 0
            || s.sprite_status & OVERFLOW == 0 && s.sprite_status & 0x1f != revision.idle_status()
            || match revision {
                Revision::Sms1 | Revision::Sms2 => s.colour_latch != 0,
                Revision::GameGear3155377 => matches!(s.frame_irq, FrameIrq::Asserted),
            }
            || s.transfer.is_some_and(|transfer| !transfer.valid())
            || !s.picture.valid(config.lines_per_field())
            || !s.legacy.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.vram);
        f(&self.cram);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.vram);
        f(&mut self.cram);
    }
}
