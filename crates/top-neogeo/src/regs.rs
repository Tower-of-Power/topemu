// SPDX-License-Identifier: MPL-2.0
//! The board registers the 68000 sees outside memory and chips: inputs, the
//! Z80 link, the system latch, the watchdog and the interrupt flops (S-NG-SYS).
//!
//! Reads here have no side effect, so a debugger peek and a bus read agree.
//! The LSPC, palette, card, backup RAM and the cartridge are other devices.
//! Byte lanes: a word access is two byte accesses, the even address on the high
//! lane. Only odd-byte writes act on the latch and the output range (quirk 20).

use crate::{
    irq::Interrupts,
    latch::{LatchWrite, SystemLatch},
    link::Link,
    map::{Region, decode},
    profile::Board,
    watchdog::Watchdog,
};
use top_state::pod_struct;
use top_time::NeoGeoTimebase;

/// Host-driven input levels (S-NG-MVS owns the cabinet side).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Inputs {
    /// Up, Down, Left, Right, A, B, C, D of ports 1 and 2; one means pressed.
    pub pads: [u8; 2],
    /// Bit 0 P1 start, 1 P1 select, 2 P2 start, 3 P2 select; one means pressed.
    pub start_select: u8,
    /// Coins 1 to 4 in bits 0 to 3; one means a pulse.
    pub coins: u8,
    pub service: bool,
    pub test: bool,
    /// The DIP byte at `$300001`, active low. Boot-class bits belong to S-NG-MVS.
    pub dips: u8,
}

pod_struct!(Inputs {
    1 => pads: [u8; 2], 2 => start_select: u8 => 0..16, 3 => coins: u8 => 0..16,
    4 => service: bool, 5 => test: bool, 6 => dips: u8,
});

impl Default for Inputs {
    fn default() -> Self {
        Self {
            pads: [0; 2],
            start_select: 0,
            coins: 0,
            service: false,
            test: false,
            dips: 0xff,
        }
    }
}

/// What a register write changed beyond its own state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Applied {
    /// The write reached no register.
    Ignored,
    /// The watchdog restarted.
    Kick,
    /// The command latch was posted.
    Command(u8),
    /// A latch bit changed.
    Latch(LatchWrite),
}

/// The register file of one board.
#[derive(Clone, Copy, Debug)]
pub struct Registers {
    pub board: Board,
    pub latch: SystemLatch,
    pub irq: Interrupts,
    pub link: Link,
    pub watchdog: Watchdog,
    pub inputs: Inputs,
}

pod_struct!(Registers {
    1 => board: Board, 2 => latch: SystemLatch, 3 => irq: Interrupts, 4 => link: Link,
    5 => watchdog: Watchdog, 6 => inputs: Inputs,
});

impl Registers {
    /// Cold power-on at tick `at`.
    #[must_use]
    pub fn power_on(board: Board, at: u64) -> Self {
        Self {
            board,
            latch: SystemLatch::power_on(),
            irq: Interrupts::power_on(),
            link: Link::default(),
            watchdog: Watchdog::new(board.grid(), at),
            inputs: Inputs::default(),
        }
    }

    /// A soft reset at tick `at` (watchdog expiry or a host reset): the latch
    /// returns the vectors and the source to the board, the link clears, the
    /// watchdog restarts and level 3 is not raised again. Flops that are set stay.
    pub fn reset(&mut self, at: u64) {
        self.latch.reset();
        self.link.reset();
        self.watchdog = Watchdog::new(self.board.grid(), at);
    }

    /// One byte of a read from the register ranges, `None` for open bus.
    #[must_use]
    pub fn read(&self, address: u32) -> Option<u8> {
        let mvs = self.board == Board::Mvs;
        let i = &self.inputs;
        let odd = address & 1 != 0;
        match decode(address) {
            Region::Inputs300 => match address & 0x81 {
                0 => Some(!i.pads[0]),
                1 if mvs => Some(i.dips),
                0x81 if mvs => Some(0x3f | u8::from(!i.test) << 7),
                _ => None,
            },
            Region::Link320 => match (odd, self.board) {
                (false, _) => Some(self.link.reply_byte()),
                (true, Board::Mvs) => Some(Self::coin_byte(*i)),
                // No coin, service or calendar bits on the AES. Bits 3 and 4 read clear
                // so the Universe BIOS sees a console (quirk 9).
                (true, Board::Aes) => Some(0xe7),
            },
            Region::Inputs340 if !odd => Some(!i.pads[1]),
            Region::Status380 if !odd => Some(self.status_b()),
            _ => None,
        }
    }

    fn coin_byte(i: Inputs) -> u8 {
        let coin = |bit: u8| u8::from(i.coins >> bit & 1 == 0);
        // Bits 6 and 7 are the calendar's pulse and data (S-NG-MVS); idle high.
        coin(0) | coin(1) << 1 | u8::from(!i.service) << 2 | coin(2) << 3 | coin(3) << 4 | 0xe0
    }

    /// Status B (`$380000`): start and select active low, no card, board type.
    #[must_use]
    pub fn status_b(&self) -> u8 {
        let buttons = !self.inputs.start_select & 0x0f;
        buttons | 0x70 | self.board.type_bit()
    }

    /// A 68000 write to the register ranges. `value` carries the byte in the
    /// low lane for a byte write and the word for a word write.
    pub fn write(&mut self, address: u32, word: bool, value: u16, at: u64) -> Applied {
        let odd = address & 1 != 0;
        match decode(address) {
            Region::Inputs300 if odd || word => {
                self.watchdog.kick(self.board.grid(), at);
                Applied::Kick
            }
            Region::Link320 if !odd => {
                let data = if word {
                    value.to_be_bytes()[0]
                } else {
                    value.to_le_bytes()[0]
                };
                self.link.post(data, at);
                Applied::Command(data)
            }
            Region::Latch if odd && !word => self
                .latch
                .write(address)
                .map_or(Applied::Ignored, Applied::Latch),
            _ => Applied::Ignored,
        }
    }

    /// The 16-bit write to the LSPC acknowledge register `$3C000C`.
    pub fn acknowledge(&mut self, mask: u16) {
        self.irq.acknowledge(mask);
    }

    /// The grid of this board.
    #[must_use]
    pub const fn grid(&self) -> NeoGeoTimebase {
        self.board.grid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mvs() -> Registers {
        Registers::power_on(Board::Mvs, 0)
    }

    #[test]
    fn controller_bytes_are_active_low_on_their_own_lanes() {
        let mut regs = mvs();
        regs.inputs.pads = [0x11, 0x80];
        assert_eq!(regs.read(0x30_0000), Some(!0x11));
        assert_eq!(regs.read(0x34_0000), Some(!0x80));
        // The odd lane of the second port and a mirror of the first.
        assert_eq!(regs.read(0x34_0001), None);
        assert_eq!(regs.read(0x31_0000), Some(!0x11));
    }

    #[test]
    fn the_dip_byte_and_the_test_button_exist_on_the_mvs_only() {
        let mut regs = mvs();
        regs.inputs.dips = 0xbf;
        assert_eq!(regs.read(0x30_0001), Some(0xbf));
        assert_eq!(regs.read(0x30_0081), Some(0xbf));
        regs.inputs.test = true;
        assert_eq!(regs.read(0x30_0081), Some(0x3f));
        let aes = Registers::power_on(Board::Aes, 0);
        assert_eq!(aes.read(0x30_0001), None);
        assert_eq!(aes.read(0x30_0081), None);
    }

    #[test]
    fn coins_and_service_are_active_low_and_the_aes_has_none() {
        let mut regs = mvs();
        assert_eq!(regs.read(0x32_0001), Some(0xff));
        regs.inputs.coins = 0b0101;
        regs.inputs.service = true;
        assert_eq!(regs.read(0x32_0001), Some(0xf2));
        let aes = Registers::power_on(Board::Aes, 0);
        assert_eq!(aes.read(0x32_0001), Some(0xe7));
    }

    #[test]
    fn status_b_reports_buttons_card_absence_and_board_type() {
        let mut regs = mvs();
        regs.inputs.start_select = 0b0101;
        assert_eq!(regs.status_b(), 0b1111_1010);
        assert_eq!(regs.read(0x38_0000), Some(0b1111_1010));
        assert_eq!(regs.read(0x38_0001), None);
        let aes = Registers::power_on(Board::Aes, 0);
        assert_eq!(aes.status_b() & 0x80, 0);
        assert_eq!(aes.status_b() & 0x70, 0x70);
    }

    #[test]
    fn the_command_is_a_byte_write_to_the_even_address() {
        let mut regs = mvs();
        assert_eq!(
            regs.write(0x32_0000, false, 0x5a, 7),
            Applied::Command(0x5a)
        );
        assert_eq!(regs.link.command_byte(), 0x5a);
        // A word write sends the high byte.
        assert_eq!(
            regs.write(0x32_0000, true, 0x1234, 8),
            Applied::Command(0x12)
        );
        // The odd byte is not the command.
        assert_eq!(regs.write(0x32_0001, false, 0x77, 9), Applied::Ignored);
        assert_eq!(regs.link.command_byte(), 0x12);
        // The reply reads back at the even address.
        regs.link.reply(0x9c);
        assert_eq!(regs.read(0x32_0000), Some(0x9c));
    }

    #[test]
    fn the_watchdog_kick_is_an_odd_byte_write_or_a_word_write() {
        let mut regs = mvs();
        let first = regs.watchdog.due();
        assert_eq!(regs.write(0x30_0000, false, 1, 100), Applied::Ignored);
        assert_eq!(regs.watchdog.due(), first);
        assert_eq!(regs.write(0x30_0001, false, 1, 100), Applied::Kick);
        assert_eq!(regs.watchdog.due(), 100 + first);
        assert_eq!(regs.write(0x30_0000, true, 0, 200), Applied::Kick);
        assert_eq!(regs.watchdog.due(), 200 + first);
    }

    #[test]
    fn latch_writes_act_on_odd_bytes_only_and_ignore_words() {
        let mut regs = mvs();
        assert_eq!(
            regs.write(0x3a_0013, false, 0, 1),
            Applied::Latch(LatchWrite {
                bit: 1,
                value: true
            })
        );
        assert!(regs.latch.cartridge_vectors());
        assert_eq!(regs.write(0x3a_0003, true, 0, 2), Applied::Ignored);
        assert!(regs.latch.cartridge_vectors());
        assert_eq!(regs.write(0x3a_0002, false, 0, 3), Applied::Ignored);
    }

    #[test]
    fn a_soft_reset_keeps_flops_and_work_and_restarts_the_watchdog() {
        let mut regs = mvs();
        regs.irq.vblank();
        regs.write(0x3a_0013, false, 0, 1);
        regs.link.enable_nmi(0);
        regs.reset(1_000);
        assert!(!regs.latch.cartridge_vectors());
        assert!(!regs.link.nmi_enabled());
        assert_eq!(
            regs.irq.level(),
            3,
            "the power-on flop was never cleared here"
        );
        regs.irq.acknowledge(7);
        regs.reset(2_000);
        assert_eq!(regs.irq.level(), 0, "a reset does not raise level 3 again");
        assert_eq!(regs.watchdog.due(), 2_000 + regs.grid().watchdog());
    }
}
