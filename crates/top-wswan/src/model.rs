// SPDX-License-Identifier: MPL-2.0
//! The three system chips and what each one has. Citation numbers refer to
//! the crate header.

use top_state::Pod;

/// System chip of the console.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Model {
    /// ASWAN: the monochrome console.
    #[default]
    Aswan = 0,
    /// SPHINX: the first colour console.
    Sphinx = 1,
    /// SPHINX2: the colour console with the TFT panel.
    Sphinx2 = 2,
}

/// Register state when the boot ROM hands over to the cartridge \[8].
/// `single-source (WSdev)`; the page marks several values as unsure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CartridgeStart {
    pub ax: u16,
    pub bx: u16,
    pub cx: u16,
    /// Not documented.
    pub dx: Option<u16>,
    pub si: u16,
    pub di: u16,
    pub sp: u16,
    pub bp: u16,
    pub cs: u16,
    pub ds: u16,
    pub es: u16,
    pub ss: u16,
    pub ip: u16,
    /// The page gives `0xF082` or `0xF086` with a question mark; the first is
    /// kept here until a test settles it.
    pub flags: u16,
}

/// Port values that differ from power-on when a colour console starts the
/// cartridge \[8]. `single-source (WSdev)`, measured on SPHINX2 with the
/// default splash. Port `0x14` is left out: the page gives `0x01` or `0x03`,
/// which is the contrast setting of the internal EEPROM (`inferred`). The
/// panel timing ports `0x70-0x77` come from the EEPROM and are also left out.
/// No such table is documented for ASWAN.
pub const COLOUR_CARTRIDGE_START_PORTS: &[(u8, u8)] = &[
    (0x07, 0x00),
    (0x10, 0x00),
    (0x11, 0x00),
    (0x12, 0x00),
    (0x13, 0x00),
    (0x60, 0x0A),
    (0x80, 0x00),
    (0x81, 0x00),
    (0x82, 0x00),
    (0x83, 0x00),
    (0x84, 0x00),
    (0x85, 0x00),
    (0x86, 0x00),
    (0x87, 0x00),
    (0x88, 0x00),
    (0x89, 0x00),
    (0x8A, 0x00),
    (0x8B, 0x00),
    (0x8C, 0x00),
    (0x8F, 0x00),
    (0x90, 0x00),
    (0x91, 0x00),
    (0x94, 0x00),
    (0x9E, 0x03),
    (0xA0, 0x87),
    (0xB0, 0x00),
    (0xB2, 0x00),
    (0xB5, 0x40),
    (0xBA, 0x00),
    (0xBB, 0x00),
    (0xBE, 0x80),
    (0xC2, 0xFF),
    (0xC3, 0xFF),
];

/// Processor registers at power-on \[8]: `CS = 0xFFFF`, everything else zero,
/// flags `0xF002`. Stored as `(cs, ip, flags)`. `single-source (WSdev)`.
pub const POWER_ON_ENTRY: (u16, u16, u16) = (0xFFFF, 0x0000, 0xF002);

impl Model {
    /// Colour chip (SPHINX or SPHINX2).
    #[must_use]
    pub const fn is_colour(self) -> bool {
        !matches!(self, Self::Aswan)
    }

    /// Internal RAM size \[3]. The 16 KiB of ASWAN follows from the highest
    /// screen and sprite table bases the page allows: `inferred`.
    #[must_use]
    pub const fn ram_bytes(self) -> u32 {
        if self.is_colour() { 0x1_0000 } else { 0x4000 }
    }

    /// Internal EEPROM size: 128 bytes (93LC46) or 2048 bytes (93LC86)
    /// \[15]. `single-source (WSdev)`.
    #[must_use]
    pub const fn internal_eeprom_bytes(self) -> u32 {
        if self.is_colour() { 2048 } else { 128 }
    }

    /// Boot ROM size \[8]. `single-source (WSdev)`.
    #[must_use]
    pub const fn boot_rom_bytes(self) -> u32 {
        if self.is_colour() { 0x2000 } else { 0x1000 }
    }

    /// First physical address of the boot ROM overlay \[8].
    #[must_use]
    pub const fn boot_rom_base(self) -> u32 {
        0x10_0000 - self.boot_rom_bytes()
    }

    /// Hyper Voice exists on the colour chips \[14].
    #[must_use]
    pub const fn has_hyper_voice(self) -> bool {
        self.is_colour()
    }

    /// General and sound DMA exist on the colour chips \[9].
    #[must_use]
    pub const fn has_dma(self) -> bool {
        self.is_colour()
    }

    /// Value an unmapped port reads \[4]: `0x90` on ASWAN and on the colour
    /// chips in monochrome mode. The value in colour mode is not documented,
    /// so the caller gets `None` there.
    #[must_use]
    pub const fn open_bus_port_value(self, colour_mode: bool) -> Option<u8> {
        if self.is_colour() && colour_mode {
            None
        } else {
            Some(0x90)
        }
    }

    /// Port `0xA0` at power-on, before the cartridge check sets bit 7 \[8].
    /// Not documented for SPHINX2; it is taken to equal SPHINX (`inferred`).
    #[must_use]
    pub const fn power_on_system_control(self) -> u8 {
        if self.is_colour() { 0x06 } else { 0x04 }
    }

    /// Port `0x16` (last line) at power-on as the page lists it \[8]. The
    /// display page gives 158 as the working default \[7]; the two disagree
    /// for ASWAN and the difference is recorded in U-4364. `None` where the
    /// page has no value.
    #[must_use]
    pub const fn power_on_last_line(self) -> Option<u8> {
        match self {
            Self::Aswan => Some(0x9C),
            Self::Sphinx => Some(0x9E),
            Self::Sphinx2 => None,
        }
    }

    /// Port `0x17` (back porch line) at power-on \[8]. `None` where the page
    /// has no value.
    #[must_use]
    pub const fn power_on_back_porch(self) -> Option<u8> {
        match self {
            Self::Aswan => Some(0x92),
            Self::Sphinx => Some(0x9B),
            Self::Sphinx2 => None,
        }
    }

    /// Port `0x1A` at power-on \[8]. `None` where the page has no value.
    #[must_use]
    pub const fn power_on_icon_latch(self) -> Option<u8> {
        match self {
            Self::Aswan => Some(0x22),
            Self::Sphinx => Some(0x20),
            Self::Sphinx2 => None,
        }
    }

    /// Registers when the cartridge starts \[8]. `AL` is the value of port
    /// `0xA0`; `DS` points at the boot ROM base.
    #[must_use]
    pub const fn cartridge_start(self) -> CartridgeStart {
        let colour = self.is_colour();
        CartridgeStart {
            ax: if colour { 0xFF87 } else { 0xFF85 },
            bx: if colour { 0x0043 } else { 0x0040 },
            cx: 0x0000,
            dx: None,
            si: if colour { 0x0457 } else { 0x023D },
            di: if colour { 0x040B } else { 0x040D },
            sp: 0x2000,
            bp: 0x0000,
            cs: 0xFFFF,
            ds: if colour { 0xFE00 } else { 0xFF00 },
            es: 0x0000,
            ss: 0x0000,
            ip: 0x0000,
            flags: 0xF082,
        }
    }
}
