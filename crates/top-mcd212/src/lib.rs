// SPDX-License-Identifier: MPL-2.0
//! # Motorola MCD212 Video Decoder and System Controller
//!
//! ## Used in
//!
//! Philips CD-i players built on the Mono-I to Mono-IV and Roboco boards.
//! Wired by `top-machine-cdi`.
//!
//! ## Overview
//!
//! One chip is the whole video path and the system controller of the
//! player. It reads two planes (A and B) from two DRAM banks, decodes them
//! (colour table, run-length, DYUV, RGB555), mixes them per pixel with
//! transparency, mattes and weights, and adds a cursor in front and a
//! backdrop behind. It also multiplexes the DRAM between video and the
//! processor, selects the ROM, steers the first reads after reset to the ROM
//! and generates the bus acknowledge. Official \[1].
//!
//! The specification is split by module, each with its own register map,
//! numbered quirks, unknowns and references:
//!
//! - [`regs`]: the 16-bit registers the processor writes, and the status
//!   byte it reads.
//! - [`program`]: the display control program (ICA per field, DCA per line)
//!   and the internal registers it loads.
//! - [`coding`]: image coding methods, transparency tests, weights and
//!   mixing.
//! - [`timing`]: raster formats, DRAM slots, ROM acknowledge, boot overlay.
//! - [`beam`]: line and field counters, and when the control programs run.
//! - [`render`]: a line of coded bytes to a line of colours.
//! - [`memory`]: DRAM slots, acknowledge delays and the bus-error time.
//!
//! ## Address decode
//!
//! | Range | Target |
//! |---|---|
//! | `0x000000–0x3FFFFF` | DRAM; a 1 MB machine has 512 KB at `0x000000` (plane A) and 512 KB at `0x200000` (plane B) |
//! | `0x400000–0x4FFBFF` | ROM chip select |
//! | `0x4FFC00–0x4FFFDF` | system I/O, not acknowledged by this chip |
//! | `0x4FFFE0–0x4FFFFF` | the registers in [`regs`] |
//!
//! Official \[1] §3–4. With `TD` = 0 the two DRAM banks decode at
//! `0x000000–0x03FFFF` plus `0x040000–0x07FFFF`, and the same from
//! `0x200000`. An access to unpopulated DRAM gets no acknowledge.
//!
//! ## What this crate holds today
//!
//! The register file with its masks, the line and field counters, both
//! control programs running at their lines, the status and interrupt bits,
//! every internal register as saved state, and the line renderer for every
//! coding method, and the waits of a processor access. The bus interface
//! belongs to the board. Where behaviour is not documented the code
//! names the unknown at the decision point.
//!
//! ## Behaviour and quirks
//!
//! 1. **Reset.** Control bits are cleared and the boot overlay is armed
//!    (`timing`, quirk 7). The internal registers loaded by the control
//!    program are not documented as cleared; this crate zeroes them at power
//!    on only and keeps them across reset. Inferred.
//! 2. **Colour table address.** A colour table load goes to
//!    `bank * 64 + entry`, where the bank is the one last selected by the
//!    loading channel. Channel 2 reaches banks 2 and 3 only, so its bank
//!    select is forced into that half. The forcing is inferred from "channel
//!    2 can load only banks 2 and 3" (\[1] §5.4.4).
//! 3. **Register ownership.** A register code loaded by the channel that the
//!    datasheet does not list for it is ignored here. Not documented
//!    ([U-4624]).
//! 4. **Status read.** Reading the channel 2 status byte clears the two
//!    interrupt flags and the bus-error flag. Official \[1] §9.
//!
//! ## Known unknowns
//!
//! - [U-4620]: positions of the DCA fetch, the `DA` edges, the interrupt.
//! - [U-4621]: clocks per control instruction.
//! - [U-4622]: weight scale.
//! - [U-4623]: interrupt-disable polarity.
//! - [U-4624]: undefined inputs.
//!
//! ## References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995. <https://www.icdia.co.uk/docs/mcd212rev0.pdf>
//! - \[2] *CD-i Full Functional Specification* (Green Book), chapter V.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NAME/video>
//! - Project research note: `docs/research/cdi/README.md`.
//!
//! [U-4620]: ../../../docs/unknowns/U-4620-cdi-mcd212-fetch-positions.md
//! [U-4621]: ../../../docs/unknowns/U-4621-cdi-mcd212-instruction-cost.md
//! [U-4622]: ../../../docs/unknowns/U-4622-cdi-mcd212-weight-scale.md
//! [U-4623]: ../../../docs/unknowns/U-4623-cdi-mcd212-interrupt-disable-polarity.md
//! [U-4624]: ../../../docs/unknowns/U-4624-cdi-mcd212-undefined-inputs.md

#![no_std]
#![forbid(unsafe_code)]

pub mod beam;
pub mod coding;
pub mod memory;
pub mod program;
pub mod regs;
pub mod render;
pub mod timing;

#[cfg(test)]
mod beam_tests;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod program_tests;
#[cfg(test)]
mod programs;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;

use beam::{Beam, Line};
use program::{Area, Instruction, PARAMETER_MASK, RegisterWrite};
use regs::{
    CSR, CSR1R_DA, CSR1R_PA, CSR1W_DI1, CSR2R_BE, CSR2R_IT1, CSR2R_IT2, CSR2W_DI2, Channel,
    ChannelRegisters, DCR_DE,
};
use render::Blink;
use timing::{BOOT_OVERLAY_WORD_READS, Raster};
use top_state::{MemBlock, StateError, Stateful, pod_struct};

/// Entries in the colour table: four banks of 64.
pub const CLUT_ENTRIES: usize = 256;

/// Complete scalar state. Per-channel arrays are indexed channel 1 first;
/// per-plane arrays plane A first. Registers loaded by the control program
/// are kept as the 24-bit parameter last written, and decoded on use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mcd212State {
    channels: [ChannelRegisters; 2],
    /// `IT1`, `IT2` and `BE` as read in the channel 2 status byte.
    flags: u8,
    clut: [u32; CLUT_ENTRIES],
    image_coding: u32,
    transparency: u32,
    plane_order: u8,
    clut_bank: [u8; 2],
    transparent: [u32; 2],
    mask: [u32; 2],
    dyuv_start: [u32; 2],
    cursor_position: u32,
    cursor_control: u32,
    cursor_pattern: [u16; 16],
    mattes: [u32; 8],
    backdrop: u8,
    hold: [u32; 2],
    weight: [u8; 2],
    /// Word reads still steered to the ROM after reset.
    boot_reads: u8,
    beam: Beam,
    blink: Blink,
}

pod_struct!(Mcd212State {
    1 => channels: [ChannelRegisters; 2],
    2 => flags: u8,
    3 => clut: [u32; CLUT_ENTRIES],
    4 => image_coding: u32,
    5 => transparency: u32,
    6 => plane_order: u8,
    7 => clut_bank: [u8; 2],
    8 => transparent: [u32; 2],
    9 => mask: [u32; 2],
    10 => dyuv_start: [u32; 2],
    11 => cursor_position: u32,
    12 => cursor_control: u32,
    13 => cursor_pattern: [u16; 16],
    14 => mattes: [u32; 8],
    15 => backdrop: u8,
    16 => hold: [u32; 2],
    17 => weight: [u8; 2],
    20 => boot_reads: u8,
    21 => beam: Beam,
    22 => blink: Blink,
});

impl Mcd212State {
    /// Power-on state, also suitable as a decode destination.
    #[must_use]
    pub fn power_on() -> Self {
        Self {
            channels: [ChannelRegisters::CLEARED; 2],
            flags: 0,
            clut: [0; CLUT_ENTRIES],
            image_coding: 0,
            transparency: 0,
            plane_order: 0,
            clut_bank: [0, 2],
            transparent: [0; 2],
            mask: [0; 2],
            dyuv_start: [0; 2],
            cursor_position: 0,
            cursor_control: 0,
            cursor_pattern: [0; 16],
            mattes: [0; 8],
            backdrop: 0,
            hold: [0; 2],
            weight: [0; 2],
            boot_reads: BOOT_OVERLAY_WORD_READS,
            beam: Beam::START,
            blink: Blink::START,
        }
    }

    /// The registers written by the processor for one channel.
    #[must_use]
    pub const fn channel(&self, channel: Channel) -> &ChannelRegisters {
        &self.channels[channel.index()]
    }

    /// One stored colour table entry (6 bits per component, upper bits).
    #[must_use]
    pub const fn clut(&self, index: u8) -> u32 {
        self.clut[index as usize]
    }

    /// Raw image coding register (`C0`).
    #[must_use]
    pub const fn image_coding(&self) -> u32 {
        self.image_coding
    }

    /// Raw transparency control register (`C1`).
    #[must_use]
    pub const fn transparency(&self) -> u32 {
        self.transparency
    }

    /// True when plane B is in front.
    #[must_use]
    pub const fn b_in_front(&self) -> bool {
        self.plane_order != 0
    }

    /// Raw matte register `index` (0–7).
    #[must_use]
    pub const fn matte(&self, index: u8) -> u32 {
        self.mattes[(index & 7) as usize]
    }

    /// Plane weight, 0–63, plane A first.
    #[must_use]
    pub const fn weights(&self) -> [u8; 2] {
        self.weight
    }

    /// Transparent colour and mask colour of a plane, as stored.
    #[must_use]
    pub const fn color_key(&self, plane: program::Plane) -> (u32, u32) {
        (self.transparent[plane.index()], self.mask[plane.index()])
    }

    /// Raw DYUV start value of a plane: Y 23–16, U 15–8, V 7–0.
    #[must_use]
    pub const fn dyuv_start(&self, plane: program::Plane) -> u32 {
        self.dyuv_start[plane.index()]
    }

    /// Raw mosaic hold register of a plane (`D9`, `DA`).
    #[must_use]
    pub const fn hold(&self, plane: program::Plane) -> u32 {
        self.hold[plane.index()]
    }

    /// Raw cursor position and control registers, and the 16 pattern rows.
    #[must_use]
    pub const fn cursor(&self) -> (u32, u32, &[u16; 16]) {
        (
            self.cursor_position,
            self.cursor_control,
            &self.cursor_pattern,
        )
    }

    /// Backdrop colour, 4 bits.
    #[must_use]
    pub const fn backdrop(&self) -> u8 {
        self.backdrop
    }
}

/// One MCD212.
#[derive(Clone, Debug)]
pub struct Mcd212 {
    state: Mcd212State,
}

impl Default for Mcd212 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mcd212 {
    /// A chip at power on.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mcd212State::power_on(),
        }
    }

    /// Reset pin (quirk 1): clears the processor-written control bits and
    /// the flags, arms the boot overlay and restarts the raster ([`beam`],
    /// quirk 10).
    pub fn reset(&mut self) {
        self.state.channels = [ChannelRegisters::CLEARED; 2];
        self.state.flags = 0;
        self.state.boot_reads = BOOT_OVERLAY_WORD_READS;
        self.state.beam = Beam::START;
    }

    #[must_use]
    pub const fn state(&self) -> &Mcd212State {
        &self.state
    }

    /// Raster format selected by `DCR1` and `CSR1W`.
    #[must_use]
    pub const fn raster(&self) -> Raster {
        let channel = &self.state.channels[0];
        Raster::from_registers(channel.dcr, channel.csrw)
    }

    /// `DE`: display enabled.
    #[must_use]
    pub const fn display_enabled(&self) -> bool {
        self.state.channels[0].dcr & DCR_DE != 0
    }

    /// The ICA of `channel` runs this field.
    #[must_use]
    pub const fn ica_enabled(&self, channel: Channel) -> bool {
        self.display_enabled() && self.state.channels[channel.index()].ica_enabled()
    }

    /// The DCA of `channel` runs this line.
    #[must_use]
    pub const fn dca_enabled(&self, channel: Channel) -> bool {
        self.display_enabled() && self.state.channels[channel.index()].dca_enabled()
    }

    /// A word write by the processor to `address` inside the register file.
    /// Returns false when no register is there.
    pub fn write_word(&mut self, address: u32, value: u16) -> bool {
        self.write(address, value, 0xffff)
    }

    /// The same for the byte lanes set in `lanes`.
    pub fn write(&mut self, address: u32, value: u16, lanes: u16) -> bool {
        let Some(channel) = Channel::of_address(address) else {
            return false;
        };
        self.state.channels[channel.index()].write(channel, address & 0xe, value, lanes)
    }

    /// The status byte of `channel` without side effects.
    #[must_use]
    pub const fn peek_status(&self, channel: Channel) -> u8 {
        match channel {
            Channel::One => {
                let da = match self.line() {
                    Line::Active(_) => CSR1R_DA,
                    Line::Retrace { .. } => 0,
                };
                let pa = if self.state.beam.odd_field() {
                    CSR1R_PA
                } else {
                    0
                };
                da | pa
            }
            Channel::Two => self.state.flags,
        }
    }

    /// A read of the status byte (offset 1 of a channel block). Reading the
    /// channel 2 byte clears its three flags (quirk 4).
    pub fn read_status(&mut self, channel: Channel) -> u8 {
        let value = self.peek_status(channel);
        if matches!(channel, Channel::Two) {
            self.state.flags = 0;
        }
        value
    }

    /// Level of the interrupt output. Polarity of the disable bits per
    /// `regs` quirk 4 ([U-4623]).
    ///
    /// [U-4623]: ../../../docs/unknowns/U-4623-cdi-mcd212-interrupt-disable-polarity.md
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        let one = self.state.flags & CSR2R_IT1 != 0 && self.state.channels[0].csrw & CSR1W_DI1 == 0;
        let two = self.state.flags & CSR2R_IT2 != 0 && self.state.channels[1].csrw & CSR2W_DI2 == 0;
        one || two
    }

    /// Latches the bus-error flag (`timing`, quirk 8).
    pub const fn flag_bus_error(&mut self) {
        self.state.flags |= CSR2R_BE;
    }

    /// True while word reads are still steered to the ROM after reset.
    #[must_use]
    pub const fn boot_overlay(&self) -> bool {
        self.state.boot_reads != 0
    }

    /// Counts one word access against the boot overlay.
    pub const fn count_boot_access(&mut self) {
        self.state.boot_reads = self.state.boot_reads.saturating_sub(1);
    }

    /// Applies one control instruction read by `channel` from `area` and
    /// returns its decoded form. The fetch addresses belong to [`beam`].
    fn execute(&mut self, channel: Channel, area: Area, word: u32) -> Instruction {
        let instruction = Instruction::decode(word, area);
        match instruction {
            Instruction::Stop | Instruction::Nop | Instruction::IcaJump { .. } => {}
            Instruction::ReloadDcp { address, .. } => {
                self.state.channels[channel.index()].set_dca_pointer(address);
            }
            Instruction::ReloadVsr { address, .. } => {
                self.state.channels[channel.index()].set_video_start(address);
                self.state.beam.reload_video(channel, address);
            }
            Instruction::Interrupt => {
                self.state.flags |= match channel {
                    Channel::One => CSR2R_IT1,
                    Channel::Two => CSR2R_IT2,
                };
            }
            Instruction::Parameters(parameters) => {
                self.state.channels[channel.index()].set_display_parameters(parameters);
            }
            Instruction::Register(write) => self.write_register(channel, write, word),
        }
        instruction
    }

    fn write_register(&mut self, channel: Channel, write: RegisterWrite, word: u32) {
        if !write.listed_for(channel) {
            // Quirk 3: a load from the channel that does not own the
            // register, or a reserved code. The effect is not documented
            // (U-4624); it is ignored until evidence says otherwise.
            return;
        }
        let parameter = word & PARAMETER_MASK;
        let state = &mut self.state;
        match write {
            RegisterWrite::Clut { entry, rgb } => {
                let bank = usize::from(state.clut_bank[channel.index()] & 3);
                state.clut[bank * 64 + usize::from(entry & 0x3f)] = rgb;
            }
            RegisterWrite::ImageCoding { .. } => state.image_coding = parameter,
            RegisterWrite::Transparency { .. } => state.transparency = parameter,
            RegisterWrite::PlaneOrder { b_in_front } => state.plane_order = u8::from(b_in_front),
            RegisterWrite::ClutBank { bank } => {
                // Quirk 2: channel 2 is confined to banks 2 and 3.
                state.clut_bank[channel.index()] = match channel {
                    Channel::One => bank & 3,
                    Channel::Two => (bank & 1) | 2,
                };
            }
            RegisterWrite::TransparentColor { plane, rgb } => {
                state.transparent[plane.index()] = rgb;
            }
            RegisterWrite::MaskColor { plane, rgb } => state.mask[plane.index()] = rgb,
            RegisterWrite::DyuvStart { plane, .. } => state.dyuv_start[plane.index()] = parameter,
            RegisterWrite::CursorPosition { .. } => state.cursor_position = parameter,
            RegisterWrite::CursorControl { .. } => state.cursor_control = parameter,
            RegisterWrite::CursorPattern { row, pixels } => {
                state.cursor_pattern[usize::from(row & 0xf)] = pixels;
            }
            RegisterWrite::Matte { index, .. } => {
                state.mattes[usize::from(index & 7)] = parameter;
            }
            RegisterWrite::Backdrop { color } => state.backdrop = color & 0xf,
            RegisterWrite::MosaicHold { plane, .. } => state.hold[plane.index()] = parameter,
            RegisterWrite::Weight { plane, weight } => {
                state.weight[plane.index()] = weight & 0x3f;
            }
            RegisterWrite::Reserved { .. } => {}
        }
    }
}

impl Stateful for Mcd212 {
    type Scalars = Mcd212State;
    type Config = ();
    /// The layout is registered in `schemas/cdi.lock`.
    const CHUNK: [u8; 4] = *b"M212";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, (): &Self::Config) -> Result<(), StateError> {
        let flags = CSR2R_IT1 | CSR2R_IT2 | CSR2R_BE;
        let valid = st.flags & !flags == 0
            && st.plane_order < 2
            && st.clut_bank[0] < 4
            && (2..4).contains(&st.clut_bank[1])
            && st.backdrop < 16
            && st.weight.iter().all(|&weight| weight < 64)
            && st.boot_reads <= BOOT_OVERLAY_WORD_READS
            && st.beam.is_valid()
            && st.blink.is_valid();
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

/// Offset of the status byte inside a channel block.
pub const STATUS_OFFSET: u32 = CSR + 1;
