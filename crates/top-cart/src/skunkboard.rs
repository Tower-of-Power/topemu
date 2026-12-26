// SPDX-License-Identifier: MPL-2.0
//! Skunkboard — Atari Jaguar development cartridge with flash and a USB
//! controller, revisions 2 and 3.
//!
//! # Used in
//!
//! The Jaguar cartridge slot, as a tool to run and debug programs from a
//! host computer.
//!
//! # Overview
//!
//! A 16-bit cartridge with 8 MiB of flash in two banks of 4 MiB, a USB
//! controller (Cypress EZ-HOST) with 16 KiB of internal RAM, and a CPLD that
//! connects both to the cartridge bus. The console reaches the RAM through the
//! controller's host port interface (HPI). A host computer writes programs
//! into that RAM and the board's own firmware, in the first 8 KiB of flash,
//! copies them to their place.
//!
//! The model needs only the RAM, the HPI address, the mode and the reset
//! latch of the controller: its own program matters to the console only as
//! "words appear in RAM". Only the logic of revision 1 is published, and
//! revision 1 is not modelled: it has 4 MiB of flash with another command set.
//! Statements about revisions 2 and 3 come from software that runs on them.
//!
//! # Register / port map
//!
//! The CPLD decodes one address line, so each window repeats its function at
//! every address \[1\]. All accesses are 16 bits wide; a longword is two word
//! accesses, high word first.
//!
//! ```text
//! Window            Mode      Read                    Write
//! $800000-$BFFFFF   0         flash, selected bank    flash command or data
//!                   1         flash, selected bank    ignored
//!                   3         flash bank 0            ignored
//!                   4         HPI data                HPI data
//!                   6         not driven              ignored
//! $C00000-$DFFFFF   3         flash bank 1, 1st half  bit 14 clear: HPI address
//!                   6         not driven              bit 14 set: command, never
//!                   others    HPI data                passed to the controller
//!
//! Command       Effect
//! $4000         Mode 0: flash read and write
//! $4001         Mode 1: flash read only
//! $4003         Mode 3: 6 MiB, flash in both windows
//! $4004         Mode 4: the $800000 window is HPI data
//! $4006         Mode 6: HPI boot, both controller strobes held low
//! $4BA0 $4BA1   Select flash bank 0 or 1
//! $7BAC $7BAD   Assert or release reset of the flash and the USB controller
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Command decode.** The nine values above match in all 16 bits; other
//!    values with bit 14 set do nothing. Revision 1 compares bits 15-3 of a
//!    mode command and bits 15-1 of a reset command, and also has modes 5 (HPI mailbox) and 7 (HPI status) \[1\]. What revisions
//!    2 and 3 compare, and the content of the upper window in mode 3, are
//!    provisional. `inference`, `U-3765`.
//! 2. **Reset.** At power-on the mode is 0, the bank is 0 and reset is
//!    asserted. Flash can be read during reset, which lets the console boot
//!    from it; flash writes are ignored and the HPI does not answer. A console
//!    reset does not reach the CPLD, so mode and bank survive it. `official`
//!    for revision 1 \[1\]\[5\]. An erase or a program that a reset interrupts
//!    leaves the flash unchanged in this model.
//! 3. **HPI pointer.** A data access in either direction advances the address
//!    by one word. The firmware copies blocks that way \[2\]. One pointer
//!    without a read buffer is provisional, `U-3766`. Because bit 14 marks a
//!    command, the console reaches the 16 KiB of RAM and none of the
//!    controller's registers.
//! 4. **Flash wiring.** Data and address lines are permuted between the bus
//!    and the flash \[6\]. Data reads back as written, so this shows only in
//!    commands, status and erase regions:
//!
//!    ```text
//!    Console data bit   15 14 13 12 11 10  9  8  7  6  5  4  3  2  1  0
//!    Flash data bit      9  2 10  3 11  4 13  6  5 12 15  1  7  8 14  0
//!    Console address    21 20 19 18 17 16 15 14 13 12 11 10  9  8  7  6  5  4  3  2  1
//!    Flash word address 18 12 14 20 15 16 19 17 13  3  5  7  6  4  1  2  8  9 10 11  0
//!    ```
//!
//! 5. **Sectors.** A 64 KiB sector is one value of flash address bits 15-20,
//!    so it is four separate 16 KiB blocks of the console map, selected by
//!    console bits 19 and 20. `inference` from \[6\], and three uses in the
//!    firmware agree \[2\]. In bank 0 the sector at address 0 is split into
//!    eight of 8 KiB, at `$000000`, `$002000`, `$080000`, `$082000`,
//!    `$100000`, `$102000`, `$180000` and `$182000`. `official` \[2\].
//! 6. **Commands.** As the console writes them \[2\]. "Unlock" is `$9098` to
//!    `$80036A`, then `$C501` to `$801C94`: `$AA` to flash `$555` and `$55` to
//!    `$AAA`. The published notes give `$801C93`, which does not decode.
//!
//!    ```text
//!    Program a word    unlock, $8088 to $80036A, data to the target
//!    Erase a sector    unlock, $8008 to $80036A, unlock, $8480 in the sector
//!    Lock sector 0     unlock, $8008 to $80036A, unlock, $8180 to $800000
//!    Continuous        unlock, $8008 to $80036A, unlock, $8088 to $80036A,
//!                      then each write is data
//!    ```
//!
//!    The low byte on the flash side is compared. Any other write in a
//!    sequence abandons it. Programming can only clear bits. The lock and
//!    continuous programming end only with a flash reset (`$7BAC`) or a power
//!    cycle. The locked sector is the first 8 KiB of bank 0.
//! 7. **Busy.** A read of the flash during an operation returns status: console
//!    bit 3 (DQ7) is 0 during an erase and the inverse of the data during a
//!    program, bit 7 (DQ5, failure) is 0. DQ3 is 0, because the firmware's
//!    update path takes it for a failure \[2\]. The other bits read 0. Writes
//!    during an operation are ignored. The part and its times are not
//!    published: a word takes 7 µs and a sector 0.4 s here, figures typical of
//!    64 Mbit parts with this command set. `inference`, `U-3767`.
//!    Revision 1 has another command set, each command to any address in the
//!    target sector \[6\]: `$8500` clear status; `$8180`, `$8508` unlock;
//!    `$8080`, `$8508` erase; `$8100` or `$8400`, then data, program; `$8580`
//!    read status; `$D599` read array. Its status bit 3 is 1 when ready, and
//!    bits 4, 7, 10 and 12 are lock, erase, program and voltage errors.
//! 8. **Save memory.** None. Only revisions 4 and 5 are said to have an EEPROM
//!    \[8\], `U-3768`.
//!
//! # Board firmware
//!
//! The user supplies it like any other firmware. SHA-1 of the published 8 KiB
//! images \[9\]; a dump of a real board carries its own serial number.
//!
//! ```text
//! 2.0.5  ad090719a1dc9284a56170ddc7c235b8bbd10e37
//! 3.0.1  0218b1fff9099a4c602383d8884d50ac793d967e
//! 3.0.2  322162663c4f2e992d30680f2eb45fa479815c9d
//! 4.0.0  e61c16479c09565b0134d072457fc53ddd8f41ca  (binary only, U-3769)
//!
//! $800400  $02020202, a 16-bit ROM
//! $800404  $800810, firmware entry
//! $800408  3: no logo, and the CD BIOS calls the cartridge as a subroutine
//! $800800  Firmware version, BCD
//! $800804  Entry of the flash writer, in DRAM
//! $800808  Serial number
//! ```
//!
//! 9. **Start-up** \[2\]\[5\]. The firmware copies itself to `$1400` in DRAM. If
//!    `$2400` holds `$12345678` (a CD unit started it) and button C is held, it
//!    returns to the CD BIOS. Otherwise it writes `$187B` to MEMCON1, asserts
//!    reset, enters mode 6 (written twice), releases reset, waits at least
//!    4 ms, enters mode 4 and restarts the controller's idle task: `$EE18` to
//!    HPI address 140, at least 1 ms, `$F468` to the same address. It then
//!    locks sector 0 and shows a green screen. It always leaves the board in
//!    mode 1 and bank 0.
//! 10. **Start of a program.** Unless button A is held, the characters `LION`
//!     at `$BFFFF0` of bank 1 start the program at the address in `$BFFFF4`.
//!     Without them it waits for an upload or a button: Up starts bank 0 at
//!     `$802000`, A with Up does so in 6 MiB mode, Down starts bank 1. A
//!     program is called as a subroutine and may return. Flash that matches a
//!     list of signatures is not started; the board needs nothing for that.
//!
//! # Upload protocol
//!
//! Two buffers sit in controller RAM at `$1800` and `$2800`. The host fills a
//! buffer and the firmware empties it \[2\]\[4\]\[5\]. Values are in console order.
//!
//! ```text
//! +$000  Data, up to 4064 bytes
//! +$FE0  Load address, long
//! +$FE4  Start address, long; -1 if more blocks follow; -2 to return to the
//!        waiting loop (flash writer only)
//! +$FE8  Address of the buffer that comes next
//! +$FEA  State: $FFxx free (only the high byte is tested), $0000 in both
//!        buffers when a program started or during a flash erase, $8888 in
//!        both when the start was refused, else a block of this many bytes
//! ```
//!
//! 11. **Blocks.** The firmware writes `$FFFF` to both states and waits on
//!     `$2800`, where the first block goes. It copies the length rounded up to
//!     a longword, sets the state to `$FFFF` and moves to the next buffer. When
//!     the start address is not -1 it checks the signatures, sets both states
//!     to `$0000`, selects the bank and calls the address. The top four bits
//!     select the bank: 1 for bank 1, 7 for 6 MiB mode, else bank 0.
//! 12. **Greeting.** Before the first upload the buffer at `$2800` holds
//!     `$FA57`, `$F00D`, the version and the serial number, each long with its
//!     low word first.
//! 13. **Limits.** The host tool accepts DRAM load addresses from `$2801` to
//!     `$1FFFFF` \[4\].
//! 14. **Flash upload** \[2\]\[7\]. The host first uploads a small program at
//!     `$4100`. It leaves the number of sectors to erase minus one at `$3FF0`,
//!     a copy with the low word inverted at `$3FF4`, and jumps through the
//!     vector at `$800804`. Bit 30 of the number selects bank 1. The flash
//!     writer sets both states to `$0000`, erases, sets them to `$FFFF` and
//!     takes blocks with load addresses in flash. The host tool refuses the
//!     first 8 KiB of bank 0.
//! 15. **Console services** \[5\]. A program waits for `$FFFF`, writes up to
//!     4064 bytes of text, then the length. A block that begins with `$FFFF`
//!     is a command, named by its second word: 0 none; 1 end the session; 2
//!     read a line of text from the host, returned in the other buffer; 3 and 4
//!     open a file to write or to read, its name follows and ends in 0; 5 write
//!     up to 4060 bytes; 6 read a block, returned in the other buffer, length 0
//!     on error, where the length field holds the bytes wanted; 7 close. One
//!     file is open at a time, access is sequential and paths are removed from
//!     names. A program in 6 MiB mode has to leave that mode to use the
//!     buffers. [`console`] is the host's side.
//! 16. **USB side** \[4\], for reference only. The device is `04B4:7200`, and
//!     vendor control requests read and write controller memory. The host
//!     resets the console by writing 2 and then 0 to controller register
//!     `$C028`.
//!
//! # Known unknowns
//!
//! - `U-3765` — command decode, 6 MiB window and byte writes of revisions 2 and 3.
//! - `U-3766` — HPI pointer and read buffering.
//! - `U-3767` — flash part and its times.
//! - `U-3768` — EEPROM on each revision.
//! - `U-3769` — firmware 4.0.0.
//!
//! # References
//!
//! \[1\] `tursilion/skunk_butcher@90b4e3a7698251d47fa10269df797c255ce19eeb`, `main.vhd:69-127`.
//!
//! \[2\] `tursilion/skunk_bios@8c132eacdd85f400ff7e5a74dd73e8d98702893e`, `STARTUP.S:215-300`,
//! `:595-643`, `:745-1187`, `:1338-1425`.
//!
//! \[3\] `tursilion/skunk_jcp@eeded0ed2aee2fac3a3c19090539fe06c025d6cf`, `jcp/skunk.s:134-144`.
//!
//! \[4\] Same commit as \[3\], `jcp/jcp.c:8-44`, `:607-640`, `:1034-1167`, `:1338-1375`.
//!
//! \[5\] Same commit as \[2\], `how it works.txt:45-146`.
//!
//! \[6\] Same commit as \[1\], `flashmap.txt:1-109`.
//!
//! \[7\] Same commit as \[3\], `jcp/flashstub.s:7-18`.
//!
//! \[8\] `cubanismo/skunk_pcb@9548f63cd32ec370c9bd1728f6a8010e158b95ed`, `skunk_v5.txt:1-41`.
//!
//! \[9\] `cubanismo/bjlSkunkFlash@21fbe3a9748124332f968b544976bf552eeba3c7`.

pub mod console;

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use top_state::{MemBlock, MemClass, MemId, Pod};

use crate::{
    host_files::{
        DATA_LEN, HostFileError, HostFileImage, HostFiles, HostFilesState, MAX_INPUT_LINES,
    },
    host_text::HostText,
};

const BANK_LEN: usize = 0x40_0000;
/// Both flash banks.
pub const FLASH_LEN: usize = 2 * BANK_LEN;
/// Internal RAM of the USB controller.
pub const RAM_LEN: usize = 0x4000;
/// The two windows, from `$800000`.
pub const WINDOW_LEN: u32 = 0x60_0000;
const UPPER: u32 = 0x40_0000;
const OFFSET: u32 = UPPER - 1;
const UNDRIVEN: u16 = 0xffff;

/// Console address bits that select a 64 KiB sector (note 5).
const SECTOR_BITS: u32 = 0x27_c000;
/// Console address bits that select an 8 KiB sector of the split one.
const SMALL_BITS: u32 = 0x18_2000;
const SMALL_LEN: usize = 0x2000;
const BLOCK_LEN: usize = 0x4000;

/// Flash data bit of console data bits 0 to 15 (note 4).
const DATA_BITS: [u8; 16] = [0, 14, 8, 7, 1, 15, 12, 5, 6, 13, 4, 11, 3, 10, 2, 9];
/// Flash word-address bit of console address bits 1 to 21.
const ADDRESS_BITS: [u8; 21] = [
    0, 11, 10, 9, 8, 2, 1, 4, 6, 7, 5, 3, 13, 17, 19, 16, 15, 20, 14, 12, 18,
];
const UNLOCK1: (u32, u8) = (0x555, 0xaa);
const UNLOCK2: (u32, u8) = (0xaaa, 0x55);
const DQ7: u16 = 1 << 3;

const PROGRAM_MICROS: u64 = 7;
const ERASE_MICROS: u64 = 400_000;

/// The low byte the flash sees, which holds the command.
fn command(value: u16) -> u8 {
    (0..16)
        .filter(|&bit| DATA_BITS[bit] < 8 && value >> bit & 1 != 0)
        .fold(0, |byte, bit| byte | 1 << DATA_BITS[bit])
}

fn flash_word(address: u32) -> u32 {
    (0..ADDRESS_BITS.len())
        .filter(|&bit| address >> (bit + 1) & 1 != 0)
        .fold(0, |word, bit| word | 1 << ADDRESS_BITS[bit])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Mode {
    #[default]
    Write = 0,
    Read = 1,
    Large = 3,
    Hpi = 4,
    Boot = 6,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    Unlock = 1,
    Command = 2,
    Program = 3,
    SecondUnlock1 = 4,
    SecondUnlock2 = 5,
    SecondCommand = 6,
    Programming = 7,
    Erasing = 8,
}

/// Everything but the flash and the RAM. Time is an absolute edge on the
/// caller's emulated grid.
#[allow(clippy::struct_excessive_bools)] // Independent latches of two chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct State {
    #[id(1)]
    mode: Mode,
    /// Reset of the flash and the USB controller is asserted.
    #[id(2)]
    reset: bool,
    #[id(3)]
    bank: bool,
    #[id(4)]
    hpi: u16,
    #[id(5)]
    phase: Phase,
    #[id(6)]
    locked: bool,
    #[id(7)]
    continuous: bool,
    /// Flash image offset of the running operation.
    #[id(8)]
    target: u32,
    #[id(9)]
    data: u16,
    #[id(10)]
    deadline: Option<u64>,
    /// Advances when the flash contents change.
    #[id(11)]
    pub generation: u64,
    /// Next poll by the attached host.
    #[id(12)]
    poll: Option<u64>,
    #[id(13)]
    session: console::Session,
    /// Virtual host file store metadata (detached by default).
    #[id(14)]
    files: HostFilesState,
    /// Open file slot (`0xff` when no file is open).
    #[id(15)]
    open_slot: u8,
    /// Whether the open file is opened for writing.
    #[id(16)]
    open_write: bool,
    /// Byte offset inside the open file.
    #[id(17)]
    open_pos: u32,
    /// Next typed input line slot (`0..MAX_INPUT_LINES`).
    #[id(18)]
    input_head: u8,
    /// Number of queued typed input lines (`0..=MAX_INPUT_LINES`).
    #[id(19)]
    input_count: u8,
}

impl Default for State {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl State {
    pub const POWER_ON: Self = Self {
        mode: Mode::Write,
        // The controller is held until the firmware starts it (note 2).
        reset: true,
        bank: false,
        hpi: 0,
        phase: Phase::Idle,
        locked: false,
        continuous: false,
        target: 0,
        data: 0,
        deadline: None,
        generation: 0,
        poll: None,
        session: console::Session::Idle,
        files: HostFilesState::DETACHED,
        open_slot: console::NO_FILE,
        open_write: false,
        open_pos: 0,
        input_head: 0,
        input_count: 0,
    };

    /// Whether a host reads the program's console output.
    #[must_use]
    pub const fn host_attached(&self) -> bool {
        self.poll.is_some()
    }

    /// Whether a deterministic virtual host file store is attached.
    #[must_use]
    pub const fn host_files_attached(&self) -> bool {
        self.files.attached
    }

    /// Monotonic counter incremented on every guest file mutation.
    #[must_use]
    pub const fn file_generation(&self) -> u64 {
        self.files.generation
    }

    /// Whether a restored state can exist at `at` on a grid of `rate` ticks
    /// per second.
    #[must_use]
    pub fn valid_at(&self, at: u64, rate: u64) -> bool {
        let longest = match self.phase {
            Phase::Programming => Some(PROGRAM_MICROS),
            Phase::Erasing => Some(ERASE_MICROS),
            _ => None,
        };
        let timed = match (self.deadline, longest) {
            (None, None) => self.target == 0,
            (Some(due), Some(micros)) => {
                (self.target as usize) < FLASH_LEN
                    && self.target & 1 == 0
                    && due
                        .checked_sub(at)
                        .is_some_and(|left| left <= ticks(rate, micros))
            }
            _ => false,
        };
        let polled = self
            .poll
            .map_or(self.session == console::Session::Idle, |due| {
                due.checked_sub(at)
                    .is_some_and(|left| left <= ticks(rate, console::POLL_MICROS))
            });
        let files_ok = self.files.valid()
            && usize::from(self.input_head) < MAX_INPUT_LINES
            && usize::from(self.input_count) <= MAX_INPUT_LINES
            && if self.files.attached {
                self.poll.is_some()
                    && if self.open_slot == console::NO_FILE {
                        !self.open_write && self.open_pos == 0
                    } else {
                        self.open_slot < self.files.file_count
                            && (self.open_pos as usize) <= DATA_LEN
                    }
            } else {
                self.open_slot == console::NO_FILE
                    && !self.open_write
                    && self.open_pos == 0
                    && self.input_head == 0
                    && self.input_count == 0
            };
        timed
            && polled
            && files_ok
            && (self.data == 0 || self.phase == Phase::Programming)
            && self.hpi & 0x4001 == 0
            && (!self.reset || self.phase == Phase::Idle && !self.locked && !self.continuous)
    }
}

fn ticks(rate: u64, micros: u64) -> u64 {
    u64::try_from((u128::from(rate) * u128::from(micros)).div_ceil(1_000_000)).unwrap_or(u64::MAX)
}

/// The board as the console sees it. Offsets are relative to `$800000`.
pub struct Skunkboard {
    state: State,
    rate: u64,
    /// Bank 0, then bank 1, in console byte order.
    pub flash: MemBlock,
    /// Controller RAM, in console byte order.
    pub ram: MemBlock,
    /// Optional deterministic virtual host file store and typed input queue.
    pub files: Option<HostFiles>,
    /// Text for the host's user. No part of the saved state.
    text: HostText,
}

impl Skunkboard {
    /// Fit a board with `image` at the start of its flash and the rest blank.
    /// `rate` is the number of ticks per second of the caller's grid. Returns
    /// `None` when the image does not fit.
    #[must_use]
    pub fn new(image: &[u8], rate: u64, flash: MemId, ram: MemId) -> Option<Self> {
        let mut contents: Box<[u8]> = vec![0xff; FLASH_LEN].into();
        contents.get_mut(..image.len())?.copy_from_slice(image);
        Some(Self {
            state: State::POWER_ON,
            rate,
            flash: MemBlock::media_backed(flash, contents),
            ram: MemBlock::new(ram, MemClass::Volatile, RAM_LEN),
            files: None,
            text: HostText::default(),
        })
    }

    /// Attach a deterministic virtual host file store and typed-input queue
    /// (implies [`Self::attach_host`]).
    pub fn attach_host_files(&mut self, id: MemId, initial: &HostFileImage) {
        self.attach_host();
        let (store, state) = HostFiles::new(id, initial);
        self.files = Some(store);
        self.state.files = state;
        self.state.open_slot = console::NO_FILE;
        self.state.open_write = false;
        self.state.open_pos = 0;
        self.state.input_head = 0;
        self.state.input_count = 0;
    }

    /// Number of lines the host can still queue before the program reads one.
    #[must_use]
    pub fn input_space(&self) -> Option<usize> {
        self.files.as_ref()?;
        Some(MAX_INPUT_LINES - usize::from(self.state.input_count))
    }

    /// Queue a typed input line for the next [`console::Block::ReadLine`].
    ///
    /// # Errors
    /// Rejects lines with NUL/newlines, lines exceeding `MAX_LINE_LEN`, or
    /// when no host store is attached or the queue is full.
    pub fn queue_input_line(&mut self, line: &[u8]) -> Result<(), HostFileError> {
        console::queue_input_line(self, line)
    }

    /// Export a deterministically sorted snapshot of all files in the virtual
    /// host store, or `None` when no store is attached.
    #[must_use]
    pub fn export_files(&self) -> Option<Vec<(String, Vec<u8>)>> {
        self.files
            .as_ref()
            .map(|store| store.export_files(&self.state.files))
    }

    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Install a state the board has validated with [`State::valid_at`].
    pub fn restore(&mut self, state: State) {
        self.state = state;
        self.text.take();
    }

    /// End of the running flash operation, or the host's next poll.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        [self.state.deadline, self.state.poll]
            .into_iter()
            .flatten()
            .min()
    }

    /// Complete an operation that is due, and let a due host poll.
    pub fn advance(&mut self, at: u64) {
        self.poll_until(at);
        if self.state.deadline.is_none_or(|due| due > at) {
            return;
        }
        let target = self.state.target as usize;
        let changed = if self.state.phase == Phase::Programming {
            let old = self.flash_at(target);
            let new = old & self.state.data;
            let written = self.flash.set16(target, new);
            debug_assert!(written);
            new != old
        } else {
            self.erase(self.state.target)
        };
        self.settle();
        self.state.generation = self.state.generation.wrapping_add(u64::from(changed));
    }

    /// Back to reading the array, with any operation forgotten.
    fn settle(&mut self) {
        self.state.phase = Phase::Idle;
        self.state.deadline = None;
        self.state.target = 0;
        self.state.data = 0;
    }

    fn flash_at(&self, at: usize) -> u16 {
        self.flash
            .bytes()
            .get(at..)
            .and_then(|tail| tail.first_chunk())
            .map_or(UNDRIVEN, |word| u16::from_be_bytes(*word))
    }

    fn erase(&mut self, target: u32) -> bool {
        let bank = target & UPPER;
        let offset = target & OFFSET;
        let (first, count, len) = if bank == 0 && offset & SECTOR_BITS == 0 {
            (offset & SMALL_BITS, 1, SMALL_LEN)
        } else {
            (bank | offset & SECTOR_BITS, 4, BLOCK_LEN)
        };
        let mut changed = false;
        for block in 0..count {
            let start = (first | block << 19) as usize;
            changed |= self.flash.bytes()[start..start + len]
                .iter()
                .any(|&byte| byte != 0xff);
            let filled = self.flash.fill(start, len, 0xff);
            debug_assert!(filled);
        }
        changed
    }

    /// The word a console read of the window returns, without its effects.
    #[must_use]
    pub fn peek(&self, offset: u32) -> u16 {
        let upper = offset & UPPER != 0;
        let address = offset & OFFSET & !1;
        match (self.state.mode, upper) {
            (Mode::Boot, _) => UNDRIVEN,
            (Mode::Hpi, _) | (Mode::Write | Mode::Read, true) => self.hpi_word(),
            // The upper window is half the size of a bank.
            (Mode::Large, _) => self.flash_or_status(offset & (WINDOW_LEN | OFFSET) & !1),
            (Mode::Write | Mode::Read, false) => {
                self.flash_or_status((u32::from(self.state.bank) * UPPER) | address)
            }
        }
    }

    fn hpi_word(&self) -> u16 {
        if self.state.reset {
            return UNDRIVEN;
        }
        self.ram
            .bytes()
            .get(usize::from(self.state.hpi)..)
            .and_then(|tail| tail.first_chunk())
            .map_or(UNDRIVEN, |word| u16::from_be_bytes(*word))
    }

    fn flash_or_status(&self, at: u32) -> u16 {
        match self.state.phase {
            Phase::Programming => !self.state.data & DQ7,
            Phase::Erasing => 0,
            _ => self.flash_at(at as usize),
        }
    }

    /// Whether an access moves the HPI address (note 3).
    fn hpi_selected(&self, upper: bool) -> bool {
        !self.state.reset
            && match self.state.mode {
                Mode::Hpi => true,
                Mode::Write | Mode::Read => upper,
                Mode::Large | Mode::Boot => false,
            }
    }

    /// One word read. `offset` is below [`WINDOW_LEN`].
    pub fn read(&mut self, offset: u32, at: u64) -> u16 {
        self.advance(at);
        let word = self.peek(offset);
        if self.hpi_selected(offset & UPPER != 0) {
            self.step_hpi();
        }
        word
    }

    fn step_hpi(&mut self) {
        // Bit 14 never reaches the controller, so the RAM wraps.
        self.state.hpi = self.state.hpi.wrapping_add(2) & !0x4001;
    }

    /// One word write. A byte write has no known effect (`U-3765`), so the
    /// caller drops it.
    pub fn write(&mut self, offset: u32, value: u16, at: u64) {
        self.advance(at);
        if offset & UPPER != 0 {
            self.control(value);
            return;
        }
        match self.state.mode {
            Mode::Write if !self.state.reset => {
                self.flash_write(
                    (u32::from(self.state.bank) * UPPER) | (offset & !1),
                    value,
                    at,
                );
            }
            Mode::Hpi if !self.state.reset => {
                let index = usize::from(self.state.hpi);
                if index < RAM_LEN {
                    let written = self.ram.set16(index, value);
                    debug_assert!(written);
                }
                self.step_hpi();
            }
            _ => {}
        }
    }

    fn control(&mut self, value: u16) {
        match value {
            0x4000 => self.state.mode = Mode::Write,
            0x4001 => self.state.mode = Mode::Read,
            0x4003 => self.state.mode = Mode::Large,
            0x4004 => self.state.mode = Mode::Hpi,
            0x4006 => self.state.mode = Mode::Boot,
            0x4ba0 => self.state.bank = false,
            0x4ba1 => self.state.bank = true,
            0x7bac => {
                self.settle();
                self.state.reset = true;
                self.state.locked = false;
                self.state.continuous = false;
            }
            0x7bad => self.state.reset = false,
            _ if value & 0x4000 == 0 && !self.state.reset => self.state.hpi = value & !1,
            _ => {}
        }
    }

    fn flash_write(&mut self, target: u32, value: u16, at: u64) {
        if self.state.phase == Phase::Program
            || self.state.phase == Phase::Idle && self.state.continuous
        {
            self.start(Phase::Programming, target, value, at);
            return;
        }
        let cycle = (flash_word(target & OFFSET) & 0xfff, command(value));
        self.state.phase = match self.state.phase {
            busy @ (Phase::Programming | Phase::Erasing) => busy,
            Phase::Idle if cycle == UNLOCK1 => Phase::Unlock,
            Phase::Unlock if cycle == UNLOCK2 => Phase::Command,
            Phase::Command if cycle == (UNLOCK1.0, 0xa0) => Phase::Program,
            Phase::Command if cycle == (UNLOCK1.0, 0x80) => Phase::SecondUnlock1,
            Phase::SecondUnlock1 if cycle == UNLOCK1 => Phase::SecondUnlock2,
            Phase::SecondUnlock2 if cycle == UNLOCK2 => Phase::SecondCommand,
            Phase::SecondCommand => {
                match cycle.1 {
                    0x30 => {
                        self.start(Phase::Erasing, target, 0, at);
                        return;
                    }
                    0x60 if target == 0 => self.state.locked = true,
                    0xa0 if cycle.0 == UNLOCK1.0 => self.state.continuous = true,
                    _ => {}
                }
                Phase::Idle
            }
            _ => Phase::Idle,
        };
    }

    fn start(&mut self, phase: Phase, target: u32, data: u16, at: u64) {
        if self.state.locked && (target as usize) < SMALL_LEN {
            self.state.phase = Phase::Idle;
            return;
        }
        let micros = if phase == Phase::Programming {
            PROGRAM_MICROS
        } else {
            ERASE_MICROS
        };
        self.state.phase = phase;
        self.state.target = target;
        self.state.data = data;
        self.state.deadline = Some(at.saturating_add(ticks(self.rate, micros)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u64 = 1_000_000;
    const HIGH: u32 = UPPER;

    fn board(image: &[u8]) -> Skunkboard {
        let id = |key| MemId {
            path: [6, 0, 0, 0],
            key,
        };
        Skunkboard::new(image, RATE, id(16), id(17)).unwrap()
    }

    /// A board with reset released and flash writes enabled.
    fn ready(image: &[u8]) -> Skunkboard {
        let mut board = board(image);
        board.write(HIGH, 0x7bad, 0);
        board
    }

    fn unlock(board: &mut Skunkboard, at: u64) {
        board.write(0x036a, 0x9098, at);
        board.write(0x1c94, 0xc501, at);
    }

    fn program(board: &mut Skunkboard, target: u32, value: u16, at: u64) {
        unlock(board, at);
        board.write(0x036a, 0x8088, at);
        board.write(target, value, at);
    }

    fn second(board: &mut Skunkboard, address: u32, value: u16, at: u64) {
        unlock(board, at);
        board.write(0x036a, 0x8008, at);
        unlock(board, at);
        board.write(address, value, at);
    }

    #[test]
    fn the_wiring_gives_the_standard_commands() {
        assert_eq!(flash_word(0x036a), 0x555);
        assert_eq!(flash_word(0x1c94), 0xaaa);
        let commands = [0x9098, 0xc501, 0x8088, 0x8008, 0x8480, 0x8180].map(command);
        assert_eq!(commands, [0xaa, 0x55, 0xa0, 0x80, 0x30, 0x60]);
        // Both tables are permutations, and status bits land where stated.
        assert_eq!(
            DATA_BITS.iter().fold(0_u32, |all, bit| all | 1 << bit),
            0xffff
        );
        assert_eq!(
            ADDRESS_BITS.iter().fold(0_u32, |all, bit| all | 1 << bit),
            0x1f_ffff
        );
        assert_eq!([DATA_BITS[3], DATA_BITS[7], DATA_BITS[12]], [7, 5, 3]);
        assert_eq!(flash_word(SECTOR_BITS), 0x1f_8000);
        assert_eq!(flash_word(SMALL_BITS), 0x7000);
    }

    #[test]
    fn modes_choose_what_each_window_reads() {
        let mut image = vec![0xff; FLASH_LEN];
        image[..2].copy_from_slice(&[0x11, 0x11]);
        image[BANK_LEN..BANK_LEN + 2].copy_from_slice(&[0x22, 0x22]);
        let mut board = board(&image);
        // The console boots from flash while the controller is held.
        assert_eq!(board.read(0, 0), 0x1111);
        assert_eq!(board.read(HIGH, 0), UNDRIVEN);
        board.write(HIGH, 0x7bad, 0);
        assert!(board.ram.set16(0x100, 0x3333));

        for (mode, low, high) in [
            (0x4000, 0x1111, 0x3333),
            (0x4001, 0x1111, 0x3333),
            (0x4003, 0x1111, 0x2222),
            (0x4004, 0x3333, 0x3333),
            (0x4006, UNDRIVEN, UNDRIVEN),
        ] {
            board.write(HIGH, mode, 0);
            for (window, expected) in [(0, low), (HIGH, high)] {
                board.write(HIGH, 0x100, 0);
                assert_eq!(board.peek(window), expected, "{mode:04x}");
                assert_eq!(board.read(window, 0), expected, "{mode:04x}");
            }
        }
        board.write(HIGH, 0x4001, 0);
        board.write(HIGH, 0x4ba1, 0);
        assert_eq!(board.read(0, 0), 0x2222);
        // Values near a command do nothing.
        for value in [0x4002, 0x4005, 0x4007, 0x4ba2, 0x7bae, 0x5000] {
            let before = board.state();
            board.write(HIGH, value, 0);
            assert_eq!(board.state(), before);
        }
    }

    #[test]
    fn the_hpi_address_advances_and_never_sees_a_command() {
        let mut board = ready(&[]);
        board.write(HIGH, 0x4004, 0);
        board.write(HIGH, 0x2801, 0);
        for word in 1..=4 {
            board.write(word * 2, u16::try_from(word).unwrap(), 0);
        }
        board.write(HIGH, 0x2800, 0);
        board.write(HIGH, 0x4001, 0);
        for word in 1..=4 {
            assert_eq!(board.read(HIGH, 0), word);
        }
        assert_eq!(board.state().hpi, 0x2808);
        // The last word of the RAM is followed by the first.
        board.write(HIGH, 0x3ffe, 0);
        board.read(HIGH, 0);
        assert_eq!(board.state().hpi, 0);
        // Above the RAM nothing answers.
        board.write(HIGH, 0x8000, 0);
        assert_eq!(board.read(HIGH, 0), UNDRIVEN);
    }

    #[test]
    fn programming_clears_bits_and_reports_busy() {
        let mut board = ready(&[]);
        program(&mut board, 0x4000, 0xf0f0, 0);
        assert_eq!(board.deadline(), Some(PROGRAM_MICROS));
        assert_eq!(board.read(0x4000, PROGRAM_MICROS - 1), DQ7);
        // A write during the operation is lost.
        board.write(0x036a, 0x9098, PROGRAM_MICROS - 1);
        assert_eq!(board.read(0x4000, PROGRAM_MICROS), 0xf0f0);
        assert_eq!(board.state().generation, 1);
        program(&mut board, 0x4000, 0x3c3c, 100);
        assert_eq!(board.read(0x4000, 200), 0x3030);

        // The same data at other addresses, or in mode 1, is no command.
        board.write(0x036c, 0x9098, 200);
        board.write(0x1c94, 0xc501, 200);
        board.write(0x036a, 0x8088, 200);
        board.write(0x5000, 0, 200);
        board.write(HIGH, 0x4001, 200);
        program(&mut board, 0x5000, 0, 200);
        assert_eq!(board.read(0x5000, 300), 0xffff);
        assert_eq!(board.state().generation, 2);
    }

    /// Start of every erased 8 KiB block of the flash.
    fn erased(target: u32) -> alloc::vec::Vec<usize> {
        let mut board = ready(&vec![0; FLASH_LEN]);
        if target & HIGH != 0 {
            board.write(HIGH, 0x4ba1, 0);
        }
        second(&mut board, target & OFFSET, 0x8480, 0);
        assert_eq!(board.read(0, ERASE_MICROS - 1), 0);
        board.advance(ERASE_MICROS);
        assert_eq!(board.deadline(), None);
        (0..FLASH_LEN)
            .step_by(SMALL_LEN)
            .filter(|&start| {
                let block = &board.flash.bytes()[start..start + SMALL_LEN];
                let blank = block.iter().all(|&byte| byte == 0xff);
                assert!(blank || block.iter().all(|&byte| byte == 0));
                blank
            })
            .collect()
    }

    #[test]
    fn a_sector_is_four_blocks_and_the_first_one_is_split() {
        for small in [0, 0x2000, 0x8_0000, 0x8_2000, 0x10_0000, 0x18_2000] {
            assert_eq!(erased(small + 0x1ffe), [small as usize]);
        }
        let four = |first: usize| -> alloc::vec::Vec<usize> {
            (0..4)
                .flat_map(|block| {
                    let start = first + block * 0x8_0000;
                    [start, start + SMALL_LEN]
                })
                .collect()
        };
        assert_eq!(erased(0x4000), four(0x4000));
        assert_eq!(erased(0x3f_fffe), four(0x27_c000));
        // Bank 1 has no small sectors.
        assert_eq!(erased(0x40_0000), four(0x40_0000));
        assert_eq!(erased(0x58_2000), four(0x40_0000));
    }

    #[test]
    fn the_lock_and_continuous_programming_last_until_a_flash_reset() {
        let mut board = ready(&[0; 4]);
        second(&mut board, 0, 0x8180, 0);
        assert!(board.state().locked);
        second(&mut board, 0, 0x8480, 0);
        program(&mut board, 0x1000, 0, 0);
        assert_eq!(board.deadline(), None);
        assert_eq!(board.read(0x1000, 0), 0xffff);
        assert_eq!(board.read(0, 0), 0);

        second(&mut board, 0x036a, 0x8088, 0);
        for word in 0..3 {
            let at = u64::from(word) * 10;
            board.write(0x2000 + word * 2, 0x1234, at);
            assert_eq!(board.read(0x2000 + word * 2, at + PROGRAM_MICROS), 0x1234);
        }
        board.write(HIGH, 0x4001, 100);
        board.write(HIGH, 0x4000, 100);
        assert!(board.state().locked && board.state().continuous);

        board.write(HIGH, 0x7bac, 100);
        // Held in reset, the flash takes no command.
        program(&mut board, 0x3000, 0, 100);
        assert_eq!(board.deadline(), None);
        board.write(HIGH, 0x7bad, 100);
        board.write(0x3000, 0, 100);
        assert_eq!(board.deadline(), None);
        second(&mut board, 0, 0x8480, 100);
        assert_eq!(board.read(0, 100 + ERASE_MICROS), 0xffff);
    }

    #[test]
    fn a_reset_abandons_an_erase() {
        let mut board = ready(&[0; 4]);
        second(&mut board, 0, 0x8480, 0);
        board.write(HIGH, 0x7bac, 10);
        assert_eq!(board.read(0, ERASE_MICROS * 2), 0);
        assert_eq!(board.state().generation, 0);
    }

    #[test]
    fn every_operation_resumes_from_its_saved_state() {
        let start: [fn(&mut Skunkboard); 4] = [
            |board| second(board, 0x4000, 0x8480, 0),
            |board| program(board, 0x2000, 0x1234, 0),
            |board| second(board, 0x036a, 0x8088, 0),
            |board| {
                board.write(HIGH, 0x4004, 0);
                board.write(HIGH, 0x1800, 0);
                board.write(0, 0xaaaa, 0);
            },
        ];
        for start in start {
            let mut original = ready(&vec![0x5a; 0x1_0000]);
            start(&mut original);
            let state = original.state();
            assert!(state.valid_at(3, RATE));
            assert!(!state.valid_at(ERASE_MICROS + 1, RATE) || state.deadline.is_none());

            let mut copy = board(&vec![0x5a; 0x1_0000]);
            copy.flash
                .import_media_patch(&original.flash.export_media_patch().unwrap())
                .unwrap();
            assert!(copy.ram.write(0, original.ram.bytes()));
            copy.restore(state);
            for board in [&mut original, &mut copy] {
                board.write(0x6000, 0x0f0f, ERASE_MICROS);
                board.advance(2 * ERASE_MICROS);
            }
            assert_eq!(original.state(), copy.state());
            assert_eq!(original.flash.bytes(), copy.flash.bytes());
            assert_eq!(original.ram.bytes(), copy.ram.bytes());
        }
        assert!(State::POWER_ON.valid_at(0, RATE));
        let mut wrong = State::POWER_ON;
        wrong.locked = true;
        assert!(!wrong.valid_at(0, RATE));
        wrong = State::POWER_ON;
        wrong.phase = Phase::Erasing;
        assert!(!wrong.valid_at(0, RATE));
    }

    #[test]
    fn an_image_larger_than_the_flash_is_refused() {
        let id = MemId {
            path: [6, 0, 0, 0],
            key: 16,
        };
        assert!(Skunkboard::new(&vec![0; FLASH_LEN + 1], RATE, id, id).is_none());
    }
}
