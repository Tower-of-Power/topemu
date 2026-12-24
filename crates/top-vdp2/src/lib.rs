// SPDX-License-Identifier: MPL-2.0
//! # Sega Saturn VDP2 (Sega 315-5690)
//!
//! ## Used in
//!
//! Sega Saturn, all console models.
//!
//! ## Overview
//!
//! VDP2 generates the raster. It draws four normal scroll planes (NBG0 to
//! NBG3) and two rotation planes (RBG0, RBG1), reads the VDP1 display buffer
//! as the sprite layer, and combines everything by priority with windows,
//! colour calculation, colour offset, shadow, a line colour screen and a
//! back screen. It owns 512 KiB of VRAM in up to four banks (A0, A1, B0, B1)
//! and 4 KiB of colour RAM. Official \[1].
//!
//! It runs on the system clock; the dot clock is the system clock / 4 in the
//! normal modes and / 2 in the high-resolution modes. A line has 427 dots in
//! the 320-dot modes and 455 in the 352-dot modes; a field has 263 lines on
//! NTSC and 313 on PAL without interlace. Reading of \[1], figures to be
//! confirmed with the page open (research ticket R-01).
//!
//! ## Register / port map
//!
//! Offsets from the VDP2 register base (CPU address `05F8_0000h`); 16-bit
//! registers. Official \[1].
//!
//! ```text
//! 000 TVMD     002 EXTEN    004 TVSTAT   006 VRSIZE
//! 008 HCNT     00A VCNT     00C (none)   00E RAMCTL
//! 010 CYCA0L   012 CYCA0U   014 CYCA1L   016 CYCA1U
//! 018 CYCB0L   01A CYCB0U   01C CYCB1L   01E CYCB1U
//! 020 BGON     022 MZCTL    024 SFSEL    026 SFCODE
//! 028 CHCTLA   02A CHCTLB   02C BMPNA    02E BMPNB
//! 030 PNCN0    032 PNCN1    034 PNCN2    036 PNCN3
//! 038 PNCR     03A PLSZ     03C MPOFN    03E MPOFR
//! 040 MPABN0   042 MPCDN0   044 MPABN1   046 MPCDN1
//! 048 MPABN2   04A MPCDN2   04C MPABN3   04E MPCDN3
//! 050 MPABRA   052 MPCDRA   054 MPEFRA   056 MPGHRA
//! 058 MPIJRA   05A MPKLRA   05C MPMNRA   05E MPOPRA
//! 060 MPABRB   062 MPCDRB   064 MPEFRB   066 MPGHRB
//! 068 MPIJRB   06A MPKLRB   06C MPMNRB   06E MPOPRB
//! 070 SCXIN0   072 SCXDN0   074 SCYIN0   076 SCYDN0
//! 078 ZMXIN0   07A ZMXDN0   07C ZMYIN0   07E ZMYDN0
//! 080 SCXIN1   082 SCXDN1   084 SCYIN1   086 SCYDN1
//! 088 ZMXIN1   08A ZMXDN1   08C ZMYIN1   08E ZMYDN1
//! 090 SCXN2    092 SCYN2    094 SCXN3    096 SCYN3
//! 098 ZMCTL    09A SCRCTL   09C VCSTAU   09E VCSTAL
//! 0A0 LSTA0U   0A2 LSTA0L   0A4 LSTA1U   0A6 LSTA1L
//! 0A8 LCTAU    0AA LCTAL    0AC BKTAU    0AE BKTAL
//! 0B0 RPMD     0B2 RPRCTL   0B4 KTCTL    0B6 KTAOF
//! 0B8 OVPNRA   0BA OVPNRB   0BC RPTAU    0BE RPTAL
//! 0C0 WPSX0    0C2 WPSY0    0C4 WPEX0    0C6 WPEY0
//! 0C8 WPSX1    0CA WPSY1    0CC WPEX1    0CE WPEY1
//! 0D0 WCTLA    0D2 WCTLB    0D4 WCTLC    0D6 WCTLD
//! 0D8 LWTA0U   0DA LWTA0L   0DC LWTA1U   0DE LWTA1L
//! 0E0 SPCTL    0E2 SDCTL    0E4 CRAOFA   0E6 CRAOFB
//! 0E8 LNCLEN   0EA SFPRMD   0EC CCCTL    0EE SFCCMD
//! 0F0 PRISA    0F2 PRISB    0F4 PRISC    0F6 PRISD
//! 0F8 PRINA    0FA PRINB    0FC PRIR     0FE (none)
//! 100 CCRSA    102 CCRSB    104 CCRSC    106 CCRSD
//! 108 CCRNA    10A CCRNB    10C CCRR     10E CCRLB
//! 110 CLOFEN   112 CLOFSL   114 COAR     116 COAG
//! 118 COAB     11A COBR     11C COBG     11E COBB
//!
//! TVMD    bit 15 DISP, bit 8 BDCLMD, bits 7..6 LSMD, bits 5..4 VRESO,
//!         bits 2..0 HRESO
//! EXTEN   bit 9 EXLTEN, bit 8 EXSYEN, bit 1 DASEL, bit 0 EXBGEN
//! TVSTAT  bit 9 EXLTFG, bit 8 EXSYFG, bit 3 VBLANK, bit 2 HBLANK, bit 1 ODD,
//!         bit 0 PAL (read only)
//! VRSIZE  bit 15 VRAMSZ, bits 3..0 version (read)
//! RAMCTL  bit 15 CRKTE, bits 13..12 CRMD, bit 9 VRBMD, bit 8 VRAMD,
//!         bits 7..0 rotation data bank selects (2 bits per bank)
//! CYCxxx  four 4-bit access codes per register, slot 0 in the top nibble;
//!         two registers (L then U) give the eight slots of a bank
//! BGON    bits 12..8 transparency off for R0, N3, N2, N1, N0;
//!         bits 5..0 display on for R1, R0, N3, N2, N1, N0
//! SPCTL   bits 13..12 SPCCCS, bits 10..8 SPCCN, bit 5 SPCLMD, bit 4 SPWINEN,
//!         bits 3..0 SPTYPE
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **VRAM access is scheduled by software.** Each bank has eight access
//!    slots per unit of dots. The cycle pattern registers give each slot to
//!    the pattern name read or the character read of one normal plane, to a
//!    vertical cell scroll table read, to the CPU, or to nothing. A plane
//!    needs a number of slots that depends on its colour depth and
//!    reduction setting, in an order that leaves time between the pattern
//!    name and the character. Official \[1]. What the chip displays for a
//!    plane whose slots are missing, late or in a forbidden bank is U-4820.
//! 2. **Register latching.** Some registers act at once, some at the next
//!    line and some at the next field. \[1] states it for the scroll
//!    registers and the screen mode and leaves others open: U-4821. This
//!    crate keeps the written values; the renderer takes its per-line copy
//!    at H-blank-in (plan decision D6).
//! 3. **Resolutions.** `HRESO` 0 to 3 select 320, 352, 640 and 704 dots; 4
//!    to 7 are the same widths for the 31 kHz monitor and are out of scope.
//!    `VRESO` 0 to 2 select 224, 240 and 256 lines; 256 exists on PAL only.
//!    `LSMD` 0 is no interlace, 2 single-density and 3 double-density
//!    interlace. Official \[1].
//! 4. **Colour RAM modes.** `CRMD` 0: 1024 colours of 15 bits. 1: 2048
//!    colours of 15 bits. 2 and 3: 1024 colours of 24 bits. Official \[1].
//! 5. **Read access.** Only the first registers (TVMD to RAMCTL) are
//!    documented as readable; reads of the others are part of U-4801. A read
//!    of TVSTAT clears the two latch flags. Official \[1] for the flags.
//! 6. **Counter latch.** HCNT and VCNT hold the counters as last latched: by
//!    the external latch signal when EXTEN bit 9 enables it (the light gun),
//!    otherwise by a read of TVSTAT. Reading of \[1], to be confirmed
//!    (ticket V2-21). The bit position of the count inside HCNT in each
//!    screen mode is ticket V2-02; this crate stores the raw dot and line.
//!
//! ## Known unknowns
//!
//! - U-4820: display result of illegal or late VRAM cycle patterns.
//! - U-4821: which registers latch per line, per field or at once.
//!
//! ## References
//!
//! 1. Sega, *VDP2 User's Manual*: registers, VRAM access, scroll screens,
//!    rotation, windows, priority and colour calculation chapters. Page
//!    numbers are owed (research ticket R-01 in
//!    `docs/research/saturn/plan.md`).
//! 2. Tower of Power, `docs/research/saturn/README.md` §4.1 and §4.3.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, ordered_blocks, pod_struct};

/// VRAM size in bytes.
pub const VRAM_BYTES: usize = 0x8_0000;
/// Colour RAM size in bytes.
pub const COLOUR_RAM_BYTES: usize = 0x1000;
/// Number of 16-bit registers (offsets 0 to `11Eh`).
pub const REGISTERS: usize = 144;
/// Dots per line in the 320-dot modes, at the normal dot clock.
pub const LINE_DOTS_320: u32 = 427;
/// Dots per line in the 352-dot modes, at the normal dot clock.
pub const LINE_DOTS_352: u32 = 455;
/// Lines per field without interlace, NTSC.
pub const FIELD_LINES_NTSC: u32 = 263;
/// Lines per field without interlace, PAL.
pub const FIELD_LINES_PAL: u32 = 313;

/// Register offsets from the VDP2 register base.
pub mod reg {
    pub const TVMD: u32 = 0x000;
    pub const EXTEN: u32 = 0x002;
    pub const TVSTAT: u32 = 0x004;
    pub const VRSIZE: u32 = 0x006;
    pub const HCNT: u32 = 0x008;
    pub const VCNT: u32 = 0x00A;
    pub const RAMCTL: u32 = 0x00E;
    pub const CYCA0L: u32 = 0x010;
    pub const CYCA0U: u32 = 0x012;
    pub const CYCA1L: u32 = 0x014;
    pub const CYCA1U: u32 = 0x016;
    pub const CYCB0L: u32 = 0x018;
    pub const CYCB0U: u32 = 0x01A;
    pub const CYCB1L: u32 = 0x01C;
    pub const CYCB1U: u32 = 0x01E;
    pub const BGON: u32 = 0x020;
    pub const MZCTL: u32 = 0x022;
    pub const SFSEL: u32 = 0x024;
    pub const SFCODE: u32 = 0x026;
    pub const CHCTLA: u32 = 0x028;
    pub const CHCTLB: u32 = 0x02A;
    pub const BMPNA: u32 = 0x02C;
    pub const BMPNB: u32 = 0x02E;
    pub const PNCN0: u32 = 0x030;
    pub const PNCN1: u32 = 0x032;
    pub const PNCN2: u32 = 0x034;
    pub const PNCN3: u32 = 0x036;
    pub const PNCR: u32 = 0x038;
    pub const PLSZ: u32 = 0x03A;
    pub const MPOFN: u32 = 0x03C;
    pub const MPOFR: u32 = 0x03E;
    pub const MPABN0: u32 = 0x040;
    pub const MPCDN0: u32 = 0x042;
    pub const MPABN1: u32 = 0x044;
    pub const MPCDN1: u32 = 0x046;
    pub const MPABN2: u32 = 0x048;
    pub const MPCDN2: u32 = 0x04A;
    pub const MPABN3: u32 = 0x04C;
    pub const MPCDN3: u32 = 0x04E;
    pub const MPABRA: u32 = 0x050;
    pub const MPCDRA: u32 = 0x052;
    pub const MPEFRA: u32 = 0x054;
    pub const MPGHRA: u32 = 0x056;
    pub const MPIJRA: u32 = 0x058;
    pub const MPKLRA: u32 = 0x05A;
    pub const MPMNRA: u32 = 0x05C;
    pub const MPOPRA: u32 = 0x05E;
    pub const MPABRB: u32 = 0x060;
    pub const MPCDRB: u32 = 0x062;
    pub const MPEFRB: u32 = 0x064;
    pub const MPGHRB: u32 = 0x066;
    pub const MPIJRB: u32 = 0x068;
    pub const MPKLRB: u32 = 0x06A;
    pub const MPMNRB: u32 = 0x06C;
    pub const MPOPRB: u32 = 0x06E;
    pub const SCXIN0: u32 = 0x070;
    pub const SCXDN0: u32 = 0x072;
    pub const SCYIN0: u32 = 0x074;
    pub const SCYDN0: u32 = 0x076;
    pub const ZMXIN0: u32 = 0x078;
    pub const ZMXDN0: u32 = 0x07A;
    pub const ZMYIN0: u32 = 0x07C;
    pub const ZMYDN0: u32 = 0x07E;
    pub const SCXIN1: u32 = 0x080;
    pub const SCXDN1: u32 = 0x082;
    pub const SCYIN1: u32 = 0x084;
    pub const SCYDN1: u32 = 0x086;
    pub const ZMXIN1: u32 = 0x088;
    pub const ZMXDN1: u32 = 0x08A;
    pub const ZMYIN1: u32 = 0x08C;
    pub const ZMYDN1: u32 = 0x08E;
    pub const SCXN2: u32 = 0x090;
    pub const SCYN2: u32 = 0x092;
    pub const SCXN3: u32 = 0x094;
    pub const SCYN3: u32 = 0x096;
    pub const ZMCTL: u32 = 0x098;
    pub const SCRCTL: u32 = 0x09A;
    pub const VCSTAU: u32 = 0x09C;
    pub const VCSTAL: u32 = 0x09E;
    pub const LSTA0U: u32 = 0x0A0;
    pub const LSTA0L: u32 = 0x0A2;
    pub const LSTA1U: u32 = 0x0A4;
    pub const LSTA1L: u32 = 0x0A6;
    pub const LCTAU: u32 = 0x0A8;
    pub const LCTAL: u32 = 0x0AA;
    pub const BKTAU: u32 = 0x0AC;
    pub const BKTAL: u32 = 0x0AE;
    pub const RPMD: u32 = 0x0B0;
    pub const RPRCTL: u32 = 0x0B2;
    pub const KTCTL: u32 = 0x0B4;
    pub const KTAOF: u32 = 0x0B6;
    pub const OVPNRA: u32 = 0x0B8;
    pub const OVPNRB: u32 = 0x0BA;
    pub const RPTAU: u32 = 0x0BC;
    pub const RPTAL: u32 = 0x0BE;
    pub const WPSX0: u32 = 0x0C0;
    pub const WPSY0: u32 = 0x0C2;
    pub const WPEX0: u32 = 0x0C4;
    pub const WPEY0: u32 = 0x0C6;
    pub const WPSX1: u32 = 0x0C8;
    pub const WPSY1: u32 = 0x0CA;
    pub const WPEX1: u32 = 0x0CC;
    pub const WPEY1: u32 = 0x0CE;
    pub const WCTLA: u32 = 0x0D0;
    pub const WCTLB: u32 = 0x0D2;
    pub const WCTLC: u32 = 0x0D4;
    pub const WCTLD: u32 = 0x0D6;
    pub const LWTA0U: u32 = 0x0D8;
    pub const LWTA0L: u32 = 0x0DA;
    pub const LWTA1U: u32 = 0x0DC;
    pub const LWTA1L: u32 = 0x0DE;
    pub const SPCTL: u32 = 0x0E0;
    pub const SDCTL: u32 = 0x0E2;
    pub const CRAOFA: u32 = 0x0E4;
    pub const CRAOFB: u32 = 0x0E6;
    pub const LNCLEN: u32 = 0x0E8;
    pub const SFPRMD: u32 = 0x0EA;
    pub const CCCTL: u32 = 0x0EC;
    pub const SFCCMD: u32 = 0x0EE;
    pub const PRISA: u32 = 0x0F0;
    pub const PRISB: u32 = 0x0F2;
    pub const PRISC: u32 = 0x0F4;
    pub const PRISD: u32 = 0x0F6;
    pub const PRINA: u32 = 0x0F8;
    pub const PRINB: u32 = 0x0FA;
    pub const PRIR: u32 = 0x0FC;
    pub const CCRSA: u32 = 0x100;
    pub const CCRSB: u32 = 0x102;
    pub const CCRSC: u32 = 0x104;
    pub const CCRSD: u32 = 0x106;
    pub const CCRNA: u32 = 0x108;
    pub const CCRNB: u32 = 0x10A;
    pub const CCRR: u32 = 0x10C;
    pub const CCRLB: u32 = 0x10E;
    pub const CLOFEN: u32 = 0x110;
    pub const CLOFSL: u32 = 0x112;
    pub const COAR: u32 = 0x114;
    pub const COAG: u32 = 0x116;
    pub const COAB: u32 = 0x118;
    pub const COBR: u32 = 0x11A;
    pub const COBG: u32 = 0x11C;
    pub const COBB: u32 = 0x11E;
}

/// Index of the register at `offset` in the register array.
#[must_use]
pub const fn index(offset: u32) -> usize {
    (offset as usize / 2) % REGISTERS
}

/// A display layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layer {
    Nbg0,
    Nbg1,
    Nbg2,
    Nbg3,
    Rbg0,
    Rbg1,
    Sprite,
    Back,
}

/// Interlace mode, TVMD bits 7..6. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interlace {
    None,
    SingleDensity,
    DoubleDensity,
    /// Code 1, which \[1] does not define.
    Undefined,
}

/// Colour RAM mode, RAMCTL bits 13..12. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColourRamMode {
    /// 1024 colours of 15 bits; the upper half holds the same colours.
    Rgb555x1024,
    /// 2048 colours of 15 bits.
    Rgb555x2048,
    /// 1024 colours of 24 bits in two words each.
    Rgb888x1024,
}

/// Who owns one VRAM access slot. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// Pattern name read of NBG0..NBG3.
    PatternName(u8),
    /// Character (or bitmap) read of NBG0..NBG3.
    Character(u8),
    /// Vertical cell scroll table read of NBG0 or NBG1.
    VerticalCellScroll(u8),
    Cpu,
    None,
    /// Codes 8 to B, which \[1] does not define (U-4820).
    Undefined(u8),
}

impl Access {
    /// Decode one 4-bit access code.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code & 0xF {
            plane @ 0..=3 => Self::PatternName(plane),
            code @ 4..=7 => Self::Character(code - 4),
            code @ 12..=13 => Self::VerticalCellScroll(code - 12),
            14 => Self::Cpu,
            15 => Self::None,
            code => Self::Undefined(code),
        }
    }
}

/// VRAM bank: A0, A1, B0, B1.
pub const BANKS: usize = 4;
/// Access slots per bank.
pub const SLOTS: usize = 8;

/// The register file with typed views of the fields the timing and bus
/// model needs. Layer-specific fields are read by the renderer from the raw
/// words (plan tickets V2-05 onwards).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub words: [u16; REGISTERS],
}

impl Registers {
    #[must_use]
    pub const fn get(&self, offset: u32) -> u16 {
        self.words[index(offset)]
    }

    /// The display is on (TVMD bit 15).
    #[must_use]
    pub const fn display(&self) -> bool {
        self.get(reg::TVMD) & 0x8000 != 0
    }

    #[must_use]
    pub const fn interlace(&self) -> Interlace {
        match (self.get(reg::TVMD) >> 6) & 3 {
            0 => Interlace::None,
            2 => Interlace::SingleDensity,
            3 => Interlace::DoubleDensity,
            _ => Interlace::Undefined,
        }
    }

    /// Active dots per line: 320, 352, 640 or 704. The 31 kHz codes give the
    /// same widths.
    #[must_use]
    pub const fn width(&self) -> u32 {
        match self.get(reg::TVMD) & 3 {
            0 => 320,
            1 => 352,
            2 => 640,
            _ => 704,
        }
    }

    /// True in the 640 and 704 dot modes, where the dot clock doubles.
    #[must_use]
    pub const fn high_resolution(&self) -> bool {
        self.get(reg::TVMD) & 2 != 0
    }

    /// True for the 31 kHz monitor codes of `HRESO`, which are out of scope.
    #[must_use]
    pub const fn exclusive_monitor(&self) -> bool {
        self.get(reg::TVMD) & 4 != 0
    }

    /// Active lines per field before interlace doubling: 224, 240 or 256.
    /// Code 3 is not defined by \[1] and is read as 256 here; 256 on an NTSC
    /// console is likewise undefined (U-4821 covers the screen mode).
    #[must_use]
    pub const fn height(&self) -> u32 {
        match (self.get(reg::TVMD) >> 4) & 3 {
            0 => 224,
            1 => 240,
            _ => 256,
        }
    }

    /// Dots per line at the normal dot clock.
    #[must_use]
    pub const fn line_dots(&self) -> u32 {
        if self.get(reg::TVMD) & 1 == 0 {
            LINE_DOTS_320
        } else {
            LINE_DOTS_352
        }
    }

    #[must_use]
    pub const fn colour_ram_mode(&self) -> ColourRamMode {
        match (self.get(reg::RAMCTL) >> 12) & 3 {
            0 => ColourRamMode::Rgb555x1024,
            1 => ColourRamMode::Rgb555x2048,
            _ => ColourRamMode::Rgb888x1024,
        }
    }

    /// VRAM A is split into A0 and A1, and VRAM B into B0 and B1.
    #[must_use]
    pub const fn bank_split(&self) -> (bool, bool) {
        let ramctl = self.get(reg::RAMCTL);
        (ramctl & 0x100 != 0, ramctl & 0x200 != 0)
    }

    /// A layer is switched on in BGON. The sprite layer and the back screen
    /// have no switch.
    #[must_use]
    pub const fn enabled(&self, layer: Layer) -> bool {
        let bgon = self.get(reg::BGON);
        match layer {
            Layer::Nbg0 => bgon & 0x01 != 0,
            Layer::Nbg1 => bgon & 0x02 != 0,
            Layer::Nbg2 => bgon & 0x04 != 0,
            Layer::Nbg3 => bgon & 0x08 != 0,
            Layer::Rbg0 => bgon & 0x10 != 0,
            Layer::Rbg1 => bgon & 0x20 != 0,
            Layer::Sprite | Layer::Back => true,
        }
    }

    /// The eight access slots of each bank, as written.
    #[must_use]
    pub fn cycle_pattern(&self) -> [[Access; SLOTS]; BANKS] {
        let mut pattern = [[Access::None; SLOTS]; BANKS];
        for (bank, slots) in pattern.iter_mut().enumerate() {
            let first = index(reg::CYCA0L) + bank * 2;
            for (slot, access) in slots.iter_mut().enumerate() {
                let word = self.words[first + slot / 4];
                let nibble = (word >> (12 - 4 * (slot % 4))) & 0xF;
                *access = Access::from_code(nibble.to_be_bytes()[1]);
            }
        }
        pattern
    }
}

top_state::pod_struct!(Registers {
    1 => words: [u16; REGISTERS],
});

/// TVSTAT bits.
pub mod tvstat {
    pub const EXLTFG: u16 = 1 << 9;
    pub const EXSYFG: u16 = 1 << 8;
    pub const VBLANK: u16 = 1 << 3;
    pub const HBLANK: u16 = 1 << 2;
    pub const ODD: u16 = 1 << 1;
    pub const PAL: u16 = 1 << 0;
}

/// Registers, counters and latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vdp2State {
    pub registers: Registers,
    /// Dot within the line, at the normal dot clock.
    pub dot: u16,
    /// Line within the field.
    pub line: u16,
    /// The odd field is being scanned.
    pub odd_field: bool,
    /// HCNT as latched.
    pub hcnt: u16,
    /// VCNT as latched.
    pub vcnt: u16,
    /// TVSTAT latch flags (bits 9 and 8).
    pub latch_flags: u16,
}

pod_struct!(Vdp2State {
    1 => registers: Registers,
    2 => dot: u16,
    3 => line: u16,
    4 => odd_field: bool,
    5 => hcnt: u16,
    6 => vcnt: u16,
    7 => latch_flags: u16,
});

impl Vdp2State {
    /// All registers zero: display off, 320 x 224, no interlace.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            registers: Registers {
                words: [0; REGISTERS],
            },
            dot: 0,
            line: 0,
            odd_field: false,
            hcnt: 0,
            vcnt: 0,
            latch_flags: 0,
        }
    }
}

/// Board identity of the fitted VDP2.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// The console outputs 50 Hz video (TVSTAT bit 0).
    pub pal: bool,
    /// Value of the version field of VRSIZE.
    pub version: u8,
}

const VRAM_ID: MemId = MemId {
    path: [0; 4],
    key: 1,
};
const COLOUR_RAM_ID: MemId = MemId {
    path: [0; 4],
    key: 2,
};

/// The VDP2.
pub struct Vdp2 {
    config: Config,
    state: Vdp2State,
    vram: MemBlock,
    colour_ram: MemBlock,
}

impl Vdp2 {
    /// A chip with cleared memories. The power-on contents are undefined on
    /// hardware; integration replaces the zero fill with the project's
    /// seeded fill.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            state: Vdp2State::power_on(),
            vram: MemBlock::new(VRAM_ID, MemClass::Volatile, VRAM_BYTES),
            colour_ram: MemBlock::new(COLOUR_RAM_ID, MemClass::Volatile, COLOUR_RAM_BYTES),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &Vdp2State {
        &self.state
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    /// Store `bytes` at byte address `address`, wrapped into VRAM. The bus
    /// writes one, two or four bytes at an aligned address, which never cross
    /// the end; a longer range that would is refused and returns `false`.
    #[must_use = "a refused write is a core bug"]
    pub fn write_vram(&mut self, address: u32, bytes: &[u8]) -> bool {
        self.vram
            .write((address as usize) & (VRAM_BYTES - 1), bytes)
    }

    #[must_use]
    pub fn colour_ram(&self) -> &[u8] {
        self.colour_ram.bytes()
    }

    /// Store `bytes` at byte address `address`, wrapped into colour RAM. The bus
    /// writes one, two or four bytes at an aligned address, which never cross
    /// the end; a longer range that would is refused and returns `false`.
    #[must_use = "a refused write is a core bug"]
    pub fn write_colour_ram(&mut self, address: u32, bytes: &[u8]) -> bool {
        self.colour_ram
            .write((address as usize) & (COLOUR_RAM_BYTES - 1), bytes)
    }

    /// Lines per field for this console, without interlace.
    #[must_use]
    pub const fn field_lines(&self) -> u32 {
        if self.config.pal {
            FIELD_LINES_PAL
        } else {
            FIELD_LINES_NTSC
        }
    }

    /// TVSTAT as the bus reads it now. The blanking flags follow the
    /// counters with the active area of the current mode; the exact dot of
    /// each edge is U-4802.
    #[must_use]
    pub fn tvstat(&self) -> u16 {
        let s = &self.state;
        let registers = &s.registers;
        let active_dots = if registers.high_resolution() {
            registers.width() / 2
        } else {
            registers.width()
        };
        let mut value = s.latch_flags & (tvstat::EXLTFG | tvstat::EXSYFG);
        if u32::from(s.line) >= registers.height() {
            value |= tvstat::VBLANK;
        }
        if u32::from(s.dot) >= active_dots {
            value |= tvstat::HBLANK;
        }
        if s.odd_field || registers.interlace() == Interlace::None {
            value |= tvstat::ODD;
        }
        if self.config.pal {
            value |= tvstat::PAL;
        }
        value
    }

    /// Word read of the register at `offset`. Registers that \[1] does not
    /// document as readable return `None`; the board decides the bus value
    /// (U-4801). A read of TVSTAT clears the latch flags, so this is a bus
    /// read, never a debugger peek.
    pub fn read(&mut self, offset: u32) -> Option<u16> {
        match offset {
            reg::TVMD | reg::EXTEN | reg::RAMCTL => Some(self.state.registers.get(offset)),
            reg::TVSTAT => {
                let value = self.tvstat();
                self.state.latch_flags = 0;
                if self.state.registers.get(reg::EXTEN) & 0x200 == 0 {
                    // Without the external latch a status read latches the
                    // counters (quirk 6).
                    self.state.hcnt = self.state.dot;
                    self.state.vcnt = self.state.line;
                }
                Some(value)
            }
            reg::VRSIZE => Some(
                self.state.registers.get(reg::VRSIZE) & 0x8000
                    | u16::from(self.config.version & 0xF),
            ),
            reg::HCNT => Some(self.state.hcnt),
            reg::VCNT => Some(self.state.vcnt),
            _ => None,
        }
    }

    /// Word write of the register at `offset`. Read-only registers and
    /// offsets beyond the last register ignore the write.
    pub fn write(&mut self, offset: u32, value: u16) {
        if offset >= 0x120 || matches!(offset, reg::TVSTAT | reg::HCNT | reg::VCNT) {
            return;
        }
        self.state.registers.words[index(offset)] = value;
    }
}

impl Stateful for Vdp2 {
    type Scalars = Vdp2State;
    type Config = Config;
    /// Provisional: the tag is assigned at integration (plan decision D16).
    const CHUNK: [u8; 4] = *b"VDP2";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let lines = if config.pal {
            FIELD_LINES_PAL
        } else {
            FIELD_LINES_NTSC
        };
        if u32::from(st.dot) < LINE_DOTS_352
            && u32::from(st.line) < lines
            && st.latch_flags & !(tvstat::EXLTFG | tvstat::EXSYFG) == 0
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    ordered_blocks!(vram => VRAM_ID, colour_ram => COLOUR_RAM_ID);
}

#[cfg(test)]
mod tests;
