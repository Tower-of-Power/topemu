// SPDX-License-Identifier: MPL-2.0
//! The PIF: a microcontroller that starts the console, checks the cartridge
//! and runs the joybus. The registers that reach its RAM are in [`crate::si`].
//!
//! The model follows the firmware (`doc-verified` \[6]\[19]) at the level of
//! its commands. The names in parentheses are functions of \[19].
//!
//! 1. After power-on the PIF gets the seed and the checksum from the lockout
//!    chip and puts a word about the cartridge into PIF RAM (`start`). The
//!    boot ROM reads that word and sends three commands, each of which the PIF
//!    takes only in its turn: [`boot::ROM_LOCKOUT`],
//!    [`boot::ACQUIRE_CHECKSUM`] and [`boot::RUN_CHECKSUM`] (`boot`). A
//!    command that comes early waits in the command byte.
//! 2. The word about the cartridge is there until the second command only. The
//!    PIF exchanges those bytes and the checksum with its internal memory at
//!    the start and again at that command (`memSwapRanges`), so afterwards
//!    PIF RAM has what it had before the start.
//! 3. After the third command the program has about 5 seconds for
//!    [`boot::TERMINATE`]. The reset button does nothing before that.
//! 4. When something is wrong, the PIF pulls the line of the non-maskable
//!    interrupt again and again and never stops (`signalError`). The processor
//!    then does nothing more, see [`Failure`].
//! 5. The PIF looks at the command byte after each write to its RAM, of 4 or
//!    of 64 bytes, and acts before each block read of 64 bytes
//!    (`interruptA`). A read of 4 bytes gives the RAM as it is.
//! 6. The reset button first gives the processor an ordinary interrupt
//!    (`interruptB`). The lockout chip then waits 500 milliseconds. After that
//!    and after the player let the button go, the boot ROM is visible again,
//!    the processor gets one non-maskable interrupt, and the start begins
//!    again (`cicReset`). The checksum of the chip stays the one of the first
//!    start.
//!
//! The region that the chip sends is not modelled: a cartridge of another
//! region starts, while the console stops there (\[6]). The endless exchange
//! between the PIF and the chip that follows the start has no effect as long
//! as the cartridge stays in, and is not modelled either. A command takes no
//! time here (U-5166).

use top_joybus::{Answer, Frame, PIF_RAM_BYTES, Reply, Request, parse};
use top_state::pod_struct;

use crate::cic::CHECKSUMS;

/// Offset of the command byte in PIF RAM.
pub const COMMAND_OFFSET: usize = 0x3f;

/// Command byte bits while the console boots.
pub mod boot {
    /// Ends the boot phase. It must arrive within about five seconds of
    /// reset, and it enables the reset button.
    pub const TERMINATE: u8 = 0x08;
    /// Hides the boot ROM.
    pub const ROM_LOCKOUT: u8 = 0x10;
    /// Takes the checksum that the boot ROM computed out of PIF RAM.
    pub const ACQUIRE_CHECKSUM: u8 = 0x20;
    /// Compares the checksum computed by the boot ROM with the CIC's.
    pub const RUN_CHECKSUM: u8 = 0x40;
}

/// Command byte bits while software runs.
pub mod run {
    /// The RAM holds a new joybus frame.
    pub const JOYBUS_FRAME: u8 = 0x01;
    /// Run the CIC challenge with the 15 bytes at offset `0x30` at the next
    /// block read, instead of the frame.
    pub const CHALLENGE: u8 = 0x02;
    /// While a frame runs: wait about 520 microseconds instead of 7 before
    /// listening for an answer.
    pub const LONG_WAIT: u8 = 0x04;
    /// With [`LONG_WAIT`]: do not send the stop bit.
    pub const NO_STOP_BIT: u8 = 0x08;
}

/// Set by the PIF in the command byte when a command has completed.
pub const DONE: u8 = 0x80;

/// Offset of the word about the cartridge. Its two lower bytes are the two
/// seeds that the chip sends, which are the same in all known chips
/// (`doc-verified` \[6]). Of the byte before them the PIF writes the lower
/// half, see [`info`].
const INFO_OFFSET: usize = 0x24;
/// Offset of the six bytes of checksum that the boot ROM sends.
const CHECKSUM_OFFSET: usize = 0x32;
/// Offsets of the two counts of challenge bytes, to the chip and from it. The
/// lower half of each byte counts, and ends at zero (`cicChallengeTransfer`).
const CHALLENGE_COUNTS: [usize; 2] = [0x2e, 0x2f];
const CHALLENGE_OFFSET: usize = 0x30;
const CHALLENGE_BYTES: usize = 15;

/// Bits of the second byte of the word about the cartridge (`doc-verified`
/// \[19], `OSINFO`). Bit 3 stands for a disk drive.
pub mod info {
    /// The console was started by the reset button.
    pub const RESET: u8 = 1 << 1;
    /// Version of the PIF, always set.
    pub const VERSION: u8 = 1 << 2;
}

/// RCP cycles that the program has to end the boot phase, "approximately 5
/// seconds" (`doc-verified` \[6]\[19]).
pub const BOOT_CYCLES: u32 = 312_500_000;
/// RCP cycles from the reset button to the reset, 500 milliseconds
/// (`doc-verified` \[6], "Console Reset").
pub const RESET_CYCLES: u32 = 31_250_000;

/// What the PIF waits for. The discriminant is the saved value.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Phase {
    /// The console is not switched on yet.
    #[default]
    Off = 0,
    /// The command that hides the boot ROM.
    Lockout = 1,
    /// The checksum from the boot ROM.
    Checksum = 2,
    /// The command to compare it.
    Compare = 3,
    /// The end of the boot phase.
    Program = 4,
    /// The program runs.
    Running = 5,
    /// The reset button was pressed.
    Resetting = 6,
    /// The PIF has stopped the processor, see [`Pif::failure`].
    Failed = 7,
}

/// Why the PIF stopped the processor. The discriminant is the saved value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Failure {
    /// No lockout chip answers.
    NoChip = 1,
    /// The boot code is not the one that belongs to the chip.
    WrongBootCode = 2,
    /// The program did not end the boot phase in time.
    BootTimeout = 3,
}

/// State of the PIF.
///
/// The byte of a field that is an enumeration is its saved value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pif {
    pub ram: [u8; PIF_RAM_BYTES],
    /// See [`Pif::phase`].
    phase: u8,
    /// See [`Pif::failure`].
    failure: u8,
    /// The [`Cic`] of the cartridge.
    cic: u8,
    /// RCP cycles left in [`Phase::Program`] and [`Phase::Resetting`].
    left: u32,
    /// Whether the player holds the reset button.
    button: bool,
    /// Internal side of the exchange of rule 2: the word about the cartridge
    /// without its first byte, and the checksum.
    info: [u8; 3],
    checksum: [u8; 6],
    frame: Frame,
}

pod_struct!(Pif {
    1 => ram: [u8; PIF_RAM_BYTES],
    2 => phase: u8 => 0..8,
    3 => failure: u8 => 0..4,
    4 => cic: u8 => 0..6,
    5 => left: u32,
    6 => button: bool,
    7 => info: [u8; 3],
    8 => checksum: [u8; 6],
    9 => frame: Frame,
});

impl Default for Pif {
    fn default() -> Self {
        Self {
            ram: [0; PIF_RAM_BYTES],
            phase: 0,
            failure: 0,
            cic: 0,
            left: 0,
            button: false,
            info: [0; 3],
            checksum: [0; 6],
            frame: Frame::default(),
        }
    }
}

impl Pif {
    #[must_use]
    pub const fn phase(&self) -> Phase {
        match self.phase {
            0 => Phase::Off,
            1 => Phase::Lockout,
            2 => Phase::Checksum,
            3 => Phase::Compare,
            4 => Phase::Program,
            5 => Phase::Running,
            6 => Phase::Resetting,
            _ => Phase::Failed,
        }
    }

    /// Why the PIF stopped the processor, or `None` while it does not.
    #[must_use]
    pub const fn failure(&self) -> Option<Failure> {
        match self.failure {
            1 => Some(Failure::NoChip),
            2 => Some(Failure::WrongBootCode),
            3 => Some(Failure::BootTimeout),
            _ => None,
        }
    }

    /// Whether the processor sees the boot ROM.
    #[must_use]
    pub const fn boot_rom_visible(&self) -> bool {
        matches!(self.phase(), Phase::Off | Phase::Lockout)
    }

    /// Level of the interrupt that warns of a reset (rule 6). It is the third
    /// external interrupt line of the processor.
    #[must_use]
    pub const fn reset_warning(&self) -> bool {
        matches!(self.phase(), Phase::Resetting)
    }

    /// Switches the console on, with the chip of the cartridge if there is
    /// one.
    pub fn power_on(&mut self, chip: Option<Cic>) {
        let button = self.button;
        *self = Self::default();
        self.button = button;
        let Some(chip) = chip else {
            return self.fail(Failure::NoChip);
        };
        self.cic = chip as u8;
        self.info = [info::VERSION, chip.seed(), chip.seed()];
        self.start();
    }

    /// The state in which a cartridge with this chip starts when the boot ROM
    /// has done its part.
    pub fn power_on_checked(&mut self, chip: Cic) {
        self.power_on(Some(chip));
        self.exchange();
        self.accept();
    }

    /// Finishes the boot-ROM handshake after a reset without the boot ROM
    /// (`boot::ROM_LOCKOUT`, `boot::ACQUIRE_CHECKSUM`, `boot::RUN_CHECKSUM`):
    /// clears the joybus frame, swaps the pre-reset bytes of `0x25..0x28`
    /// (lower half of `0x25`) and `0x32..0x38` back into PIF RAM, clears the
    /// command byte, and arms [`BOOT_CYCLES`] in [`Phase::Program`].
    ///
    /// Returns whether [`info::RESET`] was set in the info word before the
    /// swap back. Does nothing and returns `false` unless [`Pif::phase`] is
    /// [`Phase::Lockout`].
    pub fn warm_boot_checked(&mut self) -> bool {
        if self.phase() != Phase::Lockout {
            return false;
        }
        let reset = self.ram[INFO_OFFSET + 1] & info::RESET != 0;
        self.frame = Frame::default();
        self.exchange();
        self.ram[COMMAND_OFFSET] = 0;
        self.accept();
        reset
    }

    /// The player presses the reset button. Only the press counts: a button
    /// that is held since before the end of the boot phase does nothing. The
    /// firmware drops an earlier request there (`doc-verified` \[19], `boot`);
    /// that a button still held makes no new one is `derived`.
    pub fn press(&mut self) {
        if self.phase() == Phase::Running && !self.button {
            self.phase = Phase::Resetting as u8;
            self.left = RESET_CYCLES;
            self.ram[COMMAND_OFFSET] |= DONE;
        }
        self.button = true;
    }

    /// The player lets the reset button go. Returns the same as
    /// [`Pif::pass`]: a reset that waited for this comes now.
    #[must_use]
    pub fn release(&mut self) -> bool {
        self.button = false;
        self.pass(0)
    }

    /// Whether the player holds the reset button.
    #[must_use]
    pub const fn button(&self) -> bool {
        self.button
    }

    /// Tells the PIF that a write to its RAM is over (rule 5).
    pub fn written(&mut self) {
        if matches!(self.phase(), Phase::Off | Phase::Failed) {
            return;
        }
        if self.ram[COMMAND_OFFSET] & run::JOYBUS_FRAME != 0 {
            self.ram[COMMAND_OFFSET] &= !run::JOYBUS_FRAME;
            self.frame = parse(&self.ram);
        }
        while self.take_command() {}
    }

    /// Does what comes before a block read (rule 5): the last frame, or the
    /// challenge. `device` answers on the joybus.
    pub fn before_block_read(
        &mut self,
        device: impl FnMut(usize, Request<'_>, &mut Reply) -> Answer,
    ) {
        if matches!(self.phase(), Phase::Off | Phase::Failed) {
            return;
        }
        if self.ram[COMMAND_OFFSET] & run::CHALLENGE == 0 {
            top_joybus::run(&self.frame, &mut self.ram, device);
        } else if self.phase() == Phase::Running {
            self.ram[COMMAND_OFFSET] &= !run::CHALLENGE;
            self.challenge();
        }
    }

    /// RCP cycles of the work before a block read: the frame on the joybus.
    /// Nothing else that the PIF does has a time (U-5166).
    #[must_use]
    pub fn read_cycles(&self) -> u32 {
        const MICROSECOND: u32 = 62;
        let works = !matches!(self.phase(), Phase::Off | Phase::Failed);
        if works && self.ram[COMMAND_OFFSET] & run::CHALLENGE == 0 {
            // 62.5 cycles, without a fraction.
            let time = self.frame.microseconds(&self.ram);
            time * MICROSECOND + time / 2
        } else {
            0
        }
    }

    /// Lets time pass. Returns whether the processor gets a non-maskable
    /// interrupt for a reset now.
    #[must_use]
    pub fn pass(&mut self, cycles: u32) -> bool {
        self.left = self.left.saturating_sub(cycles);
        match self.phase() {
            Phase::Program if self.left == 0 => self.fail(Failure::BootTimeout),
            Phase::Resetting if self.left == 0 && !self.button => {
                self.start();
                return true;
            }
            _ => {}
        }
        false
    }

    /// RCP cycles until [`Pif::pass`] has something to do, or `None` when time
    /// alone changes nothing.
    #[must_use]
    pub const fn next_event(&self) -> Option<u32> {
        match self.phase() {
            Phase::Program => Some(self.left),
            Phase::Resetting if self.left > 0 => Some(self.left),
            _ => None,
        }
    }

    /// Beginning of a start, by power or by the button.
    fn start(&mut self) {
        self.exchange();
        self.ram[COMMAND_OFFSET] = 0;
        self.phase = Phase::Lockout as u8;
    }

    /// Rule 2.
    fn exchange(&mut self) {
        // Of the first byte only the lower half takes part.
        let own = self.info[0];
        let shared = &mut self.ram[INFO_OFFSET + 1];
        self.info[0] = *shared & 0x0f;
        *shared = *shared & 0xf0 | own;
        self.info[1..].swap_with_slice(&mut self.ram[INFO_OFFSET + 2..INFO_OFFSET + 4]);
        self.checksum
            .swap_with_slice(&mut self.ram[CHECKSUM_OFFSET..CHECKSUM_OFFSET + 6]);
    }

    /// Does the command that the PIF waits for, if it is there.
    fn take_command(&mut self) -> bool {
        let command = self.ram[COMMAND_OFFSET];
        match self.phase() {
            Phase::Lockout if command & boot::ROM_LOCKOUT != 0 => {
                self.frame = Frame::default();
                self.phase = Phase::Checksum as u8;
            }
            Phase::Checksum if command & boot::ACQUIRE_CHECKSUM != 0 => {
                self.exchange();
                self.ram[COMMAND_OFFSET] |= DONE;
                self.phase = Phase::Compare as u8;
            }
            Phase::Compare if command & boot::RUN_CHECKSUM != 0 => {
                self.ram[COMMAND_OFFSET] &= 0x0f;
                let sent = self
                    .checksum
                    .iter()
                    .fold(0, |sum, byte| sum << 8 | u64::from(*byte));
                if sent == CHECKSUMS[usize::from(self.cic)].1 {
                    self.accept();
                } else {
                    self.fail(Failure::WrongBootCode);
                }
            }
            Phase::Program if command & boot::TERMINATE != 0 => {
                self.ram[COMMAND_OFFSET] = 0;
                self.phase = Phase::Running as u8;
            }
            Phase::Resetting => {
                self.ram[COMMAND_OFFSET] |= DONE;
                return false;
            }
            _ => return false,
        }
        true
    }

    /// The boot code is the right one.
    fn accept(&mut self) {
        self.checksum = [0; 6];
        self.info[0] |= info::RESET;
        self.phase = Phase::Program as u8;
        self.left = BOOT_CYCLES;
    }

    fn fail(&mut self, failure: Failure) {
        self.phase = Phase::Failed as u8;
        self.failure = failure as u8;
    }

    /// Sends the challenge to the chip and stores its answer. A program sets
    /// both counts to 15; what the chip does with fewer bytes is U-5171.
    fn challenge(&mut self) {
        let mut bytes = [0; CHALLENGE_BYTES];
        bytes.copy_from_slice(&self.ram[CHALLENGE_OFFSET..CHALLENGE_OFFSET + CHALLENGE_BYTES]);
        let answer = CHECKSUMS[usize::from(self.cic)].0.answer(bytes);
        let count = usize::from(self.ram[CHALLENGE_COUNTS[1]] & 0x0f);
        self.ram[CHALLENGE_OFFSET..CHALLENGE_OFFSET + count].copy_from_slice(&answer[..count]);
        for offset in CHALLENGE_COUNTS {
            self.ram[offset] &= 0xf0;
        }
    }
}

/// Cartridge lockout chip variant. NTSC and PAL parts of one row behave the
/// same towards the boot ROM (`doc-verified` \[6]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Cic {
    /// 6101.
    Nus6101 = 0,
    /// 6102 and 7101.
    Nus6102 = 1,
    /// 7102.
    Nus7102 = 2,
    /// 6103 and 7103.
    Nus6103 = 3,
    /// 6105 and 7105. The only variant that implements the challenge.
    Nus6105 = 4,
    /// 6106 and 7106.
    Nus6106 = 5,
}

impl Cic {
    /// The seed the chip gives the boot ROM (`doc-verified` \[6]).
    #[must_use]
    pub const fn seed(self) -> u8 {
        match self {
            Self::Nus6101 | Self::Nus6102 | Self::Nus7102 => 0x3f,
            Self::Nus6103 => 0x78,
            Self::Nus6105 => 0x91,
            Self::Nus6106 => 0x85,
        }
    }

    /// Whether the chip implements the 15-byte challenge transform. The
    /// other chips answer with the challenge inverted.
    #[must_use]
    pub const fn has_challenge(self) -> bool {
        matches!(self, Self::Nus6105)
    }
}
