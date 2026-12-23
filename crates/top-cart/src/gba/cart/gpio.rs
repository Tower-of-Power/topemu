// SPDX-License-Identifier: MPL-2.0
//! Four-pin Game Pak GPIO overlay.
//!
//! ## Used in
//!
//! GPIO-capable mask-ROM boards, including Boktai (RTC/solar) and `WarioWare`:
//! Twisted! (gyro/rumble). Population and wiring are board metadata. \[1]
//!
//! ## Overview
//!
//! The cart ROM chip provides four GPIO lines. Writes take effect on bus
//! beats, and attached peripherals sample the effective pin levels and
//! direction. No separate GPIO clock is required. \[1]\[2]
//!
//! ## Register / port map
//!
//! | WS0 address | Width | Meaning |
//! |---|---|---|
//! | 080000C4 | 16 | Data pins 3:0 |
//! | 080000C6 | 16 | Write mask bits 3:0 (1 = host output, 0 = input) |
//! | 080000C8 | 16 | Bit 0 enables GPIO reads |
//!
//! ## Behaviour and quirks
//!
//! 1. **Overlay (documented, single-source NanoBoyAdvance for aliases and
//!    widths, \[1]\[2]).** With GPIO absent, reads are ordinary ROM and the
//!    registers have no effects. With GPIO present, writes reach the
//!    registers even when reads are disabled. Reads return underlying ROM
//!    in write-only mode. Reset clears data and read enable, and sets all
//!    four directions to input. Ignore upper write bits. NanoBoyAdvance
//!    mirrors the overlay at the same offsets in WS1/WS2 and issues byte
//!    writes as a replicated-byte halfword at the aligned address. Aligned
//!    word writes apply low halfword then high halfword. GBATEK indicates
//!    STRB may be ignored on hardware, and Mesen2 only decodes WS0 here.
//! 2. **Data and direction (divergence, \[1]\[2]\[3]).** Data writes modify
//!    only output latch bits. Notify attached devices with the pin state on
//!    a data write and with the new direction on a direction write.
//!    Readback in NanoBoyAdvance returns the OR of device drivers, and
//!    reading direction returns the complement of the written mask in
//!    bits 3:0. Its internal latch retains output bits and replaces input
//!    bits with device samples on a read. Mesen2 returns the actual written
//!    direction and merges latched outputs with peripheral inputs, which
//!    matches the documented direction polarity and the Wario read/modify/
//!    write sequence to preserve rumble. Use the NanoBoyAdvance contract
//!    for its RTC/solar boards. NanoBoyAdvance has no gyro/rumble model.
//!    On those boards use merged readback so software can preserve the
//!    motor output. Return the written direction and combine output state
//!    with device inputs. Other returned bits are zero.
//! 3. **Board routing (documented, \[1]).** RTC uses 0=SCK, 1=SIO, 2=CS,
//!    with IRQ separately wired to Game Pak IRQ through an inverter. RTC
//!    shares pins with solar (0=CLK, 1=RST, 3=FLG). Gyro uses 0=start,
//!    1=CLK and 2=data, with 3 driving the rumble motor on combined boards.
//!    Fan out pin writes according to board wiring. The separate tilt
//!    registers are on the byte-wide backup bus.
//!
//! ## Independent test vectors
//!
//! 1. Seed the ROM halfword at offset C6h with 4321h on a GPIO board. At
//!    power-on the read is 4321h. Write direction 5h while read-disabled.
//!    Enable C8h bit 0 and read C6h again. The RTC/solar model returns Ah.
//! 2. On a gyro/rumble board configure directions Bh, enable reads and
//!    drive bit 3 high, with gyro data low. C4h readback retains bit 3.
//!    A read-modify-write affecting only bits 0/1 keeps the motor on.
//! 3. A word 00050007h at 080000C4h with reset direction writes data before
//!    direction. The initial data write has no output effect. C6h changes
//!    direction, and a subsequent halfword write to C4h can drive pins 0/2.
//!
//! ## Known unknowns
//!
//! - U-2659 — Electrical input levels, readback by board, byte writes and
//!   WS aliases. Use the specified reference/board contract.
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartioportgpio),
//!    `gbatek.htm:4253–4310,4496–4530`.
//! 2. [NanoBoyAdvance], `src/nba/src/hw/rom/gpio/gpio.cc:8–79`,
//!    `src/nba/include/nba/rom/rom.hh:118–127,150–161,184–195,212–215` and
//!    `src/nba/src/bus/bus.cc:244–259`.
//! 3. [Mesen2], `Core/GBA/Cart/GbaGpio.cpp:11–55` and
//!    `Core/GBA/Cart/GbaCart.cpp:67–74`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2

use top_state::Pod;

/// How the data and direction registers read back (quirk 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpioReadback {
    /// RTC and solar boards: device drivers and the inverted direction mask.
    #[default]
    Device,
    /// Gyro and rumble boards: outputs merged with inputs, written direction.
    Merged,
}

/// The three overlay registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Gpio {
    #[id(1)]
    latch: u8,
    #[id(2)]
    direction: u8,
    #[id(3)]
    read_enabled: bool,
}

/// Canonical WS0 offsets of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GpioRegister {
    Data,
    Direction,
    Control,
}

impl GpioRegister {
    pub(super) const fn decode(offset: u32) -> Option<Self> {
        match offset {
            0xc4 => Some(Self::Data),
            0xc6 => Some(Self::Direction),
            0xc8 => Some(Self::Control),
            _ => None,
        }
    }
}

impl Gpio {
    /// Reset clears the data latch and the read enable, and sets all four
    /// pins to input (note 1).
    pub(super) const COLD: Self = Self {
        latch: 0,
        direction: 0,
        read_enabled: false,
    };

    pub(super) const fn valid(self) -> bool {
        self.latch < 16 && self.direction < 16
    }

    pub(super) const fn read_enabled(self) -> bool {
        self.read_enabled
    }

    /// Levels the console drives, one bit per output pin.
    pub(super) const fn pins(self) -> u8 {
        self.latch & self.direction
    }

    pub(super) fn write(&mut self, register: GpioRegister, value: u16) {
        let low = value.to_le_bytes()[0] & 0x0f;
        match register {
            GpioRegister::Data => {
                self.latch = self.latch & !self.direction | low & self.direction;
            }
            GpioRegister::Direction => self.direction = low,
            GpioRegister::Control => self.read_enabled = low & 1 != 0,
        }
    }

    const fn sample(self, driven: u8) -> u8 {
        self.latch & self.direction | driven & !self.direction & 0x0f
    }

    /// A register value without the data read's effect on the latch.
    pub(super) fn peek(self, register: GpioRegister, driven: u8, readback: GpioReadback) -> u16 {
        let value = match (register, readback) {
            (GpioRegister::Data, GpioReadback::Device) => driven & 0x0f,
            (GpioRegister::Data, GpioReadback::Merged) => self.sample(driven),
            (GpioRegister::Direction, GpioReadback::Device) => !self.direction & 0x0f,
            (GpioRegister::Direction, GpioReadback::Merged) => self.direction,
            (GpioRegister::Control, _) => u8::from(self.read_enabled),
        };
        u16::from(value)
    }

    pub(super) fn read(
        &mut self,
        register: GpioRegister,
        driven: u8,
        readback: GpioReadback,
    ) -> u16 {
        let value = self.peek(register, driven, readback);
        if register == GpioRegister::Data {
            self.latch = self.sample(driven);
        }
        value
    }
}
