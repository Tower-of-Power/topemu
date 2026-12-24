// SPDX-License-Identifier: MPL-2.0
//! System control registers. Bit layouts from crate header \[1]\[4]\[5],
//! `single-source (WSdev)`.

/// Port `0xA0`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemControl(pub u8);

impl SystemControl {
    /// Bit 0: boot ROM lock-out. Once set it stays set until reset.
    #[must_use]
    pub const fn boot_locked(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 1 (read): the chip is a colour model.
    #[must_use]
    pub const fn colour_model(self) -> bool {
        self.0 & 0x02 != 0
    }
    /// Bit 2: cartridge ROM bus width, 16-bit when set.
    #[must_use]
    pub const fn rom_bus_16(self) -> bool {
        self.0 & 0x04 != 0
    }
    /// Bit 3: one extra clock per cartridge ROM access.
    #[must_use]
    pub const fn rom_wait(self) -> bool {
        self.0 & 0x08 != 0
    }
    /// Bit 7 (read): the cartridge check of the boot ROM passed.
    #[must_use]
    pub const fn cartridge_ok(self) -> bool {
        self.0 & 0x80 != 0
    }
    /// Applies a write: the lock-out bit can only be set, and the two status
    /// bits (7 and 1) keep their value. `inferred`: \[1] and \[4] describe the
    /// bits without saying which of them a program can change.
    #[must_use]
    pub const fn written(self, value: u8) -> Self {
        const STATUS: u8 = 0x82;
        Self((value & !STATUS) | (self.0 & (STATUS | 0x01)))
    }
}

/// Port `0x60` (colour chips).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemControl2(pub u8);

impl SystemControl2 {
    /// Bit 0: cartridge clock speed. Meaning uncertain (U-4371).
    #[must_use]
    pub const fn cartridge_clock_fast(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 1: one extra clock per save RAM access.
    #[must_use]
    pub const fn save_wait(self) -> bool {
        self.0 & 0x02 != 0
    }
    /// Bit 3: one extra clock per cartridge port access.
    #[must_use]
    pub const fn cartridge_io_wait(self) -> bool {
        self.0 & 0x08 != 0
    }
    /// Bit 7: colour mode, which also opens the colour-only resources.
    #[must_use]
    pub const fn colour(self) -> bool {
        self.0 & 0x80 != 0
    }
    /// Bit 6, effective only with bit 7: 4-bit tiles.
    #[must_use]
    pub const fn four_bit(self) -> bool {
        self.colour() && self.0 & 0x40 != 0
    }
    /// Bit 5, effective only with bits 7 and 6: packed 4-bit tiles.
    #[must_use]
    pub const fn packed(self) -> bool {
        self.four_bit() && self.0 & 0x20 != 0
    }
}

/// Port `0x62` (colour chips).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemControl3(pub u8);

impl SystemControl3 {
    /// Bit 0: power-off request; a halt after it shuts the console down.
    #[must_use]
    pub const fn power_off(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 7 (read): the chip is SPHINX2.
    #[must_use]
    pub const fn crystal(self) -> bool {
        self.0 & 0x80 != 0
    }
}

/// Port `0xA3`. A word write to `0xA2` does not reach it. The timer test
/// behaviour is unknown (U-4362).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemTest(pub u8);

impl SystemTest {
    /// Bit 0: horizontal blank timer test.
    #[must_use]
    pub const fn hblank_timer_test(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 1: vertical blank timer test.
    #[must_use]
    pub const fn vblank_timer_test(self) -> bool {
        self.0 & 0x02 != 0
    }
    /// Bit 3: serial test, 192 000 baud.
    #[must_use]
    pub const fn serial_test(self) -> bool {
        self.0 & 0x08 != 0
    }
}

/// Port `0xB7`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NmiControl(pub u8);

impl NmiControl {
    /// Bit 4: raise the non-maskable interrupt when the battery is low.
    #[must_use]
    pub const fn low_battery(self) -> bool {
        self.0 & 0x10 != 0
    }
}
