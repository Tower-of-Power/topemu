// SPDX-License-Identifier: MPL-2.0
//! Length of an external access, as the bus state controller of the SH7604
//! is programmed.
//!
//! # Overview
//! The CPU core keeps these registers but does not use them: the board owns
//! the external pins. This copy follows each write that the core accepts.
//!
//! # Register map
//! ```text
//! FFFFFFE0 BCR1  9-8 long wait of areas 2 and 3, 7-6 of area 1,
//!                5-4 of area 0, 2-0 DRAM field (2: area 3 is DRAM)
//! FFFFFFE4 BCR2  7-6, 5-4, 3-2 width of areas 3, 2, 1 (1: 8, 2: 16, 3: 32)
//! FFFFFFE8 WCR   15-8 idle clocks, 7-0 waits, two bits per area, area 3 high
//! FFFFFFEC MCR   15 TRP, 14 RCD, 10 BE, 6 SZ (1: 32 bits)
//! ```
//! Only long writes with A55A in the upper half count. Official \[1].
//!
//! # Behaviour and quirks
//! 1. An ordinary beat lasts two clocks plus the waits of its area. Wait
//!    field 3 selects the long wait, three to six clocks \[1].
//! 2. A DRAM access pays precharge (1 + TRP), row (1 + RCD) and column
//!    (2 + waits). With BE set, the next beats of a transfer or of a line
//!    fill pay the column alone \[1].
//! 3. Idle clocks follow a read when the next access goes to another area
//!    or writes \[1].
//! 4. Area 0 is taken as 32 bits wide, as its two 16-bit program ROMs
//!    suggest. Refresh, the WAIT pin and the kept row of RASD are not
//!    modelled (U-6501).
//!
//! # References
//! - \[1] Hitachi SH7604 hardware manual ADE-602-085C §7.
//! - `docs/research/psikyo-sh2/README.md` §2, waits.

use top_state::pod_struct;

const KEY: u32 = 0xa55a;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Bsc {
    bcr1: u16,
    bcr2: u16,
    wcr: u16,
    mcr: u16,
}

pod_struct!(Bsc {
    1 => bcr1: u16,
    2 => bcr2: u16,
    3 => wcr: u16,
    4 => mcr: u16,
});

/// Clocks and lanes of one access before it is placed in time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Shape {
    /// Clocks of the first beat.
    pub first: u16,
    /// Clocks of each further beat.
    pub rest: u16,
    /// Bytes per beat.
    pub width: u8,
}

impl Bsc {
    pub(crate) const POWER: Self = Self {
        bcr1: 0x03f0,
        bcr2: 0x00fc,
        wcr: 0xaaff,
        mcr: 0,
    };

    pub(crate) fn write(&mut self, address: u32, data: u32) {
        let register = match address {
            0xffff_ffe0 => &mut self.bcr1,
            0xffff_ffe4 => &mut self.bcr2,
            0xffff_ffe8 => &mut self.wcr,
            0xffff_ffec => &mut self.mcr,
            _ => return,
        };
        let [_, _, high, low] = data.to_be_bytes();
        if data >> 16 == KEY {
            *register = u16::from_be_bytes([high, low]);
        }
    }

    /// Whether the two registers that the core shows still hold `bcr2` and
    /// `wcr`. A manual reset keeps them, a power-on reset does not.
    pub(crate) const fn agrees(self, bcr2: u16, wcr: u16) -> bool {
        self.bcr2 == bcr2 && self.wcr == wcr
    }

    const fn waits(self, area: u8) -> u16 {
        let long = match area {
            0 => self.bcr1 >> 4,
            1 => self.bcr1 >> 6,
            _ => self.bcr1 >> 8,
        };
        match (self.wcr >> (2 * area)) & 3 {
            3 => 3 + (long & 3),
            waits => waits,
        }
    }

    pub(crate) const fn idle(self, area: u8) -> u16 {
        (self.wcr >> (8 + 2 * area)) & 3
    }

    /// `continued` is a beat of a line fill after the first one.
    pub(crate) const fn shape(self, area: u8, size: u8, continued: bool) -> Shape {
        let column = 2 + self.waits(area);
        let dram = area == 3 && self.bcr1 & 7 == 2;
        let port = if dram {
            if self.mcr & 0x40 == 0 { 2 } else { 4 }
        } else if area == 0 {
            4
        } else {
            match (self.bcr2 >> (2 * area)) & 3 {
                1 => 1,
                2 => 2,
                _ => 4,
            }
        };
        let row = if dram {
            2 + (self.mcr >> 15) + ((self.mcr >> 14) & 1)
        } else {
            0
        };
        let burst = dram && self.mcr & 0x400 != 0;
        Shape {
            first: column + if continued && burst { 0 } else { row },
            rest: column + if burst { 0 } else { row },
            width: if size < port { size } else { port },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programmed() -> Bsc {
        let mut bsc = Bsc::POWER;
        for (register, value) in [
            (0xe0, 0x0362),
            (0xe4, 0x00d8),
            (0xe8, 0x157f),
            (0xec, 0x8458),
        ] {
            bsc.write(0xffff_ff00 | register, KEY << 16 | value);
        }
        bsc
    }

    #[test]
    fn power_on_waits_are_the_longest() {
        for area in 0..4 {
            let shape = Bsc::POWER.shape(area, 4, false);
            assert_eq!((shape.first, shape.rest, shape.width), (8, 8, 4));
            assert_eq!(Bsc::POWER.idle(area), 2);
        }
    }

    #[test]
    fn a_game_setup_gives_each_area_its_width_and_waits() {
        let bsc = programmed();
        let shape = |area, size| bsc.shape(area, size, false);
        assert_eq!((shape(0, 4).first, shape(0, 4).width), (7, 4));
        assert_eq!((shape(1, 4).first, shape(1, 4).width), (6, 2));
        assert_eq!((shape(2, 4).first, shape(2, 4).width), (8, 1));
        assert_eq!((shape(3, 4).first, shape(3, 4).width), (6, 4));
        assert_eq!(shape(1, 1).width, 1);
        assert_eq!([0, 1, 2, 3].map(|area| bsc.idle(area)), [1, 1, 1, 0]);
    }

    #[test]
    fn a_burst_fill_pays_the_row_once() {
        let mut bsc = programmed();
        assert_eq!(bsc.shape(3, 4, true).first, 3);
        assert_eq!(bsc.shape(3, 4, false).rest, 3);
        assert_eq!(bsc.shape(0, 4, true).first, 7);
        bsc.write(0xffff_ffec, 0xa55a_8058);
        assert_eq!(bsc.shape(3, 4, true).first, 6);
    }

    #[test]
    fn a_write_without_the_key_is_ignored() {
        let mut bsc = programmed();
        bsc.write(0xffff_ffe8, 0x0000_aaff);
        bsc.write(0xffff_fff0, 0xa55a_0000);
        assert_eq!(bsc, programmed());
        assert!(bsc.agrees(0x00d8, 0x157f));
        assert!(!Bsc::POWER.agrees(0x00d8, 0x157f));
    }
}
