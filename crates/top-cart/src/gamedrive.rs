// SPDX-License-Identifier: MPL-2.0
//! Jaguar GameDrive — Atari Jaguar flash cartridge with a memory card.
//!
//! # Used in
//!
//! The Jaguar cartridge slot. Programs written for it reach files on the card,
//! banked cartridge memory and a text channel to a host computer.
//!
//! # Overview
//!
//! A cartridge with 16 MiB of SDRAM, a memory card, a USB port, a
//! microcontroller and an ASIC. A program sees the memory in six pages of
//! 1 MiB, and a serial link to the microcontroller through two registers.
//!
//! A program does not talk to the hardware directly, except for two requests
//! on the link. It asks the cartridge for a block of 68000 code, the GDBIOS,
//! stores it in 4 KiB of its own DRAM and calls that code for everything else.
//! The block comes from the cartridge's firmware and is not published, so
//! what it writes to the hardware is unknown (`U-3772`). This module is the
//! board: the link, the page map and the memory. The block is an input.
//! [`gdbios`] has one written for TopEmu, with the service port it uses.
//!
//! # Register / port map
//!
//! Both registers are in Jerry's second general-purpose I/O range \[1\].
//!
//! ```text
//! Address  Bit   Read                       Write
//! $F16002  0     -                          Selects the microcontroller
//!          3     Handshake line             -
//!          4     -                          Packet request
//!          5     A received byte waits      -
//!          15    An exchange is in progress -
//! $F16004  7-0   Received byte              Byte to send; starts the exchange
//!
//! Page 0 to 5: $800000, $900000, $A00000, $B00000, $C00000, $D00000, 1 MiB each
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Pages.** Each page shows one of 16 banks of 1 MiB, and several pages
//!    can show the same bank. `official` \[1\]. The map after reset is not
//!    published. An image of up to 6 MiB can only start if page 0 shows its
//!    first bank, so page N starts on bank N. `inference`, `U-3772`.
//! 2. **Writes** to the cartridge area are ignored until they are enabled.
//!    `official` \[1\]. One enable for all pages is provisional, `U-3772`.
//! 3. **Exchange.** Every exchange sends one byte and receives one. The
//!    program writes `$F16004`, waits until bit 15 of `$F16002` is 0 and reads
//!    `$F16005`. A word takes two exchanges and is received high byte first.
//!    `official` \[1\]. The published code writes the whole word, then the word
//!    with its upper half replaced by the received byte. The ASIC taking the
//!    low byte of each write is an `inference`; a word is then sent low byte
//!    first (`U-3773`).
//! 4. **Handshake.** Wait until bit 3 is 0, write `$0011` to `$F16002`, wait
//!    until bit 3 is 1. `official` \[1\]. Here the line rises a fixed time after
//!    both bits 0 and 4 are set, and falls at once when either is cleared.
//! 5. **Packet** \[1\].
//!
//!    ```text
//!    write $0010              ask for a packet
//!    handshake                command word, then a word with the size of the
//!                             parameters
//!    write $0010              the request is complete
//!    handshake                read the response
//!    write $0000              end of packet
//!    ```
//!
//!    The program has no timeout. Without a GameDrive the second half of the
//!    first handshake never completes and the program hangs. `official`.
//! 6. **Commands** \[1\]. 12 returns a longword: firmware version in the high
//!    word, ASIC version in the low word, both BCD. `$80` returns a word with
//!    the size of the GDBIOS block. `$0010` ends that part, and the block
//!    follows in parts of at most 512 bytes, each after a handshake and ended
//!    with `$0010`. Neither has parameters. The program first discards a byte
//!    left in the receive latch. It accepts firmware 1.11 or later. No other
//!    command is published; one returns zeros here (`U-3774`).
//! 7. **Out of order.** A byte exchanged while the line is 0 is lost and
//!    receives 0. A request that ends before its command word is complete
//!    counts as an unknown command. The response is one stream of bytes, so a
//!    program can end a part anywhere; past its end it reads zeros.
//!    `provisional`, `U-3774`.
//! 8. **Times** are not published. An exchange takes 2 µs here and the
//!    handshake 10 µs. `provisional`, `U-3774`.
//! 9. **Other bits** read 0, and only the two documented words answer
//!    (`U-3773`).
//! 10. **Save memory.** A loaded game sees an ordinary cartridge EEPROM of 128,
//!     256/512 or 1024/2048 bytes. How the board serves it is not published
//!     (`U-3777`), and it is not part of this module.
//!
//! # GDBIOS block
//!
//! ```text
//! +0        Version, BCD, at least $0100
//! +2        Highest function number
//! +4 * N    Entry of function N, starting at 1
//! ```
//!
//! A caller compares the function number with +2, puts the block address in A6
//! and calls the address of the entry itself: an entry is code, not a pointer.
//! A 16-bit argument leaves the other half of D0 undefined. D0, D1, A0 and A1
//! can change; other registers are preserved. A result is in D0. `official` \[1\]\[2\].
//!
//! ```text
//!  N     Function                 Input                            Result
//!  1     Initialise, once after   -                                -
//!        the block is loaded
//!  2     Install the GPU read     A0: 224-byte block in GPU RAM;   -
//!        handler                  D0: 0 keeps registers, 1 fast
//!  3     GDBIOS version           -                                BCD word
//!  4     Enable cartridge writes  D0 word: 0 or 1                     -
//!  5     Set one page             D0: page high word, bank low     -
//!  6     Set all pages            D0: a bank per nibble, page 0    -
//!                                 lowest; bits above ignored
//!  7, 8  Serial number of the     A0: 16-byte buffer               0 if good
//!        cartridge or the card
//!  9     Card present             -                                0 or 1
//! 10     Open a file              A0: name; D0: mode               handle, <0
//! 11     Close                    D0: handle                       0, <0
//! 12     Seek                     D0: origin (0 start, 1 current,  0, <0
//!                                 2 end) high, handle low; D1:
//!                                 offset
//! 13     Read                     D0: method (0 CPU, 1 GPU, 2 GPU  0, <0
//!                                 in the background) high, handle
//!                                 low; A0: buffer; D1: size
//! 14     Write                    D0: handle; A0: buffer; D1: size 0, <0
//! 15,16  Position; size           D0: handle                       value, -1
//! 17     Background position      -                                position
//! 18     Wait for the background  -                                -
//! 19     Background read active   -                                values unknown
//! 20     File information         A0: name; A1: buffer; D0: 1 adds >=0 if good
//!                                 the long name
//! 21-23  Open, read and close a   A0: name, then D0: handle; for   as for files
//!        directory                the read A0: buffer and D0 high
//!                                 word 1 adds the long name
//! 24     Reset the console        D0: 0 normal, 1 menu, 2 stub     word, unknown
//! 25     Set the LED              D0: state                        word, unknown
//! 26     Text to the USB serial   A0: string                       -
//! ```
//!
//! 11. **Open modes** \[2\]. 1 read and 2 write, combined with 0 (must exist),
//!     4 (must be new), 8 (always create), `$10` (create if missing) or `$30`
//!     (append).
//! 12. **File information** \[2\]. 22 bytes: size (long), date (word), time
//!     (word), attributes (byte) and a 13-byte short name. The long form adds
//!     256 bytes of long name. The published comments on date and time do not
//!     match the field names (`U-3775`).
//! 13. **GPU read handler** \[3\]. It uses the interrupt that Jerry forwards
//!     for its external input and stores 32 bytes each time, so it can write
//!     past the requested size up to a multiple of 32. `official`.
//!
//! # Host tool
//!
//! 14. The host sends commands over USB to the cartridge \[4\]\[5\]: reset the
//!     console to the menu, the debug stub or the ROM; copy a file to the card;
//!     and through the debug stub, load data to `$2000-$1FFFFF` or to cartridge
//!     memory, call an address or restart, and select an EEPROM file. The stub
//!     is console code from the cartridge and not published (`U-3776`). The
//!     development sideload already places the same files in DRAM.
//! 15. For reference, the device is `03EB:800E`, commands go in vendor control
//!     requests to interface 0 and data on bulk endpoint 2. `single-source`
//!     \[5\]\[6\].
//!
//! # Known unknowns
//!
//! - `U-3772` — page and write-enable registers, map after reset.
//! - `U-3773` — other register bits, byte writes, mirrors.
//! - `U-3774` — other commands and response times.
//! - `U-3775` — file errors and formats.
//! - `U-3776` — debug stub.
//! - `U-3777` — EEPROM.
//!
//! # References
//!
//! \[1\] `RetroHQ/JagGD@8b00d9e219f926b55b8e8f09adebefe82c47e594`, `gdbios_bindings.s:6-208`,
//! `:271-596`.
//!
//! \[2\] Same commit, `gdbios.h:6-70`.
//!
//! \[3\] Same commit, `README.md:1-23`.
//!
//! \[4\] `RetroHQ/JagGDCmd@73c677e5570f7ef8644b9737d287ba5789660da9`, `README.md:6-49`.
//!
//! \[5\] Same commit as \[4\], `JagGDUSBDevice.cpp:10-100`, `:255-356`.
//!
//! \[6\] `cubanismo/open_jaggd@4640cd297d6622c3c332bdb9d4f1dc6e93de91b1`, `jaggd.c:36-41`.
//!
//! \[7\] Virtual Jaguar, `libretro/virtualjaguar-libretro@128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//! `src/core/jaggd.c` and `docs/jgd-interface-notes.md:197-234`, `:296-345`. `single-source` for
//! page N on bank N and one write enable. Its private register at `$F16006` is its own invention.

pub mod gdbios;

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use top_state::{MemBlock, MemId, Pod};

use crate::{
    host_files::{DATA_LEN, HostFileImage, HostFiles, HostFilesState, MAX_FILES, MAX_NAME_LEN},
    host_text::HostText,
};

const PAGE_LEN: usize = 0x10_0000;
/// The board's SDRAM.
pub const MEMORY_LEN: usize = 16 * PAGE_LEN;
/// Link registers.
pub const CONTROL: u32 = 0xf1_6002;
pub const DATA: u32 = 0xf1_6004;

const SELECT: u16 = 1;
const LINE: u16 = 1 << 3;
const REQUEST: u16 = 1 << 4;
const FULL: u16 = 1 << 5;
const BUSY: u16 = 1 << 15;

const VERSION_COMMAND: u16 = 12;
const BLOCK_COMMAND: u16 = 0x80;

const EXCHANGE_MICROS: u64 = 2;
const HANDSHAKE_MICROS: u64 = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    /// No packet.
    #[default]
    Idle = 0,
    /// The program sends the command and its size.
    Command = 1,
    /// The program reads the response.
    Response = 2,
}

/// Everything but the memory. Times are absolute edges on the caller's
/// emulated grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct State {
    /// The bank each page shows.
    #[id(1)]
    pages: [u8; 6],
    #[id(2)]
    writable: bool,
    /// Bits 0 and 4 of the last write to `$F16002`.
    #[id(3)]
    control: u16,
    #[id(4)]
    phase: Phase,
    /// The edge at which the handshake line rises.
    #[id(5)]
    line_at: Option<u64>,
    /// The handshake line is 1.
    #[id(6)]
    line: bool,
    #[id(7)]
    command: u16,
    /// Bytes of the current request or response so far.
    #[id(8)]
    count: u32,
    /// The byte the running exchange receives.
    #[id(9)]
    incoming: u8,
    #[id(10)]
    exchange_until: Option<u64>,
    #[id(11)]
    latch: u8,
    #[id(12)]
    full: bool,
    /// Argument and result of [`gdbios`].
    #[id(13)]
    service: u32,
    /// Secondary argument / byte count of [`gdbios`].
    #[id(14)]
    service_arg1: u32,
    /// Virtual card file store metadata (detached by default).
    #[id(15)]
    files: HostFilesState,
    /// Staged path length in aux buffer (`0..=MAX_NAME_LEN`, `u8::MAX` = overflowed).
    #[id(16)]
    name_len: u8,
    /// Open file and directory handles.
    #[id(17)]
    handles: [gdbios::Handle; gdbios::MAX_HANDLES],
    /// Active byte-stream transfer kind (0=none, 1=file read, 2=file write, 3=info read).
    #[id(18)]
    xfer_kind: u8,
    /// Handle index for active file transfer.
    #[id(19)]
    xfer_handle: u8,
    /// Remaining bytes in active transfer.
    #[id(20)]
    xfer_rem: u32,
    /// Current read offset in the staged info buffer.
    #[id(21)]
    info_pos: u16,
    /// Total valid bytes in the staged info buffer.
    #[id(22)]
    info_len: u16,
}

impl Default for State {
    fn default() -> Self {
        Self::RESET
    }
}

impl State {
    /// State at power-on.
    pub const RESET: Self = Self {
        pages: [0, 1, 2, 3, 4, 5],
        writable: false,
        control: 0,
        phase: Phase::Idle,
        line_at: None,
        line: false,
        command: 0,
        count: 0,
        incoming: 0,
        exchange_until: None,
        latch: 0,
        full: false,
        service: 0,
        service_arg1: 0,
        files: HostFilesState::DETACHED,
        name_len: 0,
        handles: [gdbios::Handle::FREE; gdbios::MAX_HANDLES],
        xfer_kind: 0,
        xfer_handle: 0,
        xfer_rem: 0,
        info_pos: 0,
        info_len: 0,
    };

    /// Whether a virtual memory card / host file store is attached.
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
        let pending = |due: Option<u64>, micros| {
            due.is_none_or(|due| {
                due.checked_sub(at)
                    .is_some_and(|left| left <= ticks(rate, micros))
            })
        };
        let files_ok = self.files.valid()
            && self.xfer_kind <= gdbios::XFER_INFO_READ
            && usize::from(self.xfer_handle) < gdbios::MAX_HANDLES
            && self.info_pos <= self.info_len
            && usize::from(self.info_len) <= gdbios::LONG_INFO_LEN
            && (usize::from(self.name_len) <= MAX_NAME_LEN || self.name_len == u8::MAX)
            && if !self.files.attached {
                self.name_len == 0
                    && self.xfer_kind == 0
                    && self.xfer_handle == 0
                    && self.xfer_rem == 0
                    && self.info_pos == 0
                    && self.info_len == 0
                    && self
                        .handles
                        .iter()
                        .all(|h| h.kind == 0 && h.slot == 0 && h.mode == 0 && h.pos == 0)
            } else {
                self.handles.iter().all(|h| match h.kind {
                    0 => h.slot == 0 && h.mode == 0 && h.pos == 0,
                    1 => h.slot < self.files.file_count && (h.pos as usize) <= DATA_LEN,
                    2 => usize::from(h.slot) <= MAX_NAME_LEN && (h.pos as usize) <= MAX_FILES,
                    _ => false,
                })
            };
        self.pages.iter().all(|&bank| bank < 16)
            && self.control & !(SELECT | REQUEST) == 0
            && (self.control == SELECT | REQUEST) == (self.line || self.line_at.is_some())
            && !(self.line && self.line_at.is_some())
            && pending(self.line_at, HANDSHAKE_MICROS)
            && pending(self.exchange_until, EXCHANGE_MICROS)
            && (self.phase != Phase::Idle || self.command == 0 && self.count == 0)
            && (self.incoming == 0 || self.exchange_until.is_some())
            && files_ok
    }
}

fn ticks(rate: u64, micros: u64) -> u64 {
    u64::try_from((u128::from(rate) * u128::from(micros)).div_ceil(1_000_000)).unwrap_or(u64::MAX)
}

/// The board as the console sees it.
pub struct GameDrive {
    state: State,
    rate: u64,
    versions: [u8; 4],
    gdbios: Box<[u8]>,
    /// SDRAM, in console byte order. The image is its base.
    pub memory: MemBlock,
    /// Optional deterministic virtual card file store.
    pub files: Option<HostFiles>,
    /// Text for the connected computer. No part of the saved state.
    text: HostText,
}

impl GameDrive {
    /// Fit a board with `image` at the start of its memory and zeros behind
    /// it. `firmware` and `asic` are BCD versions, and `gdbios` is the block
    /// command `$80` returns. `rate` is the number of ticks per second of the
    /// caller's grid. Returns `None` when the image or the block does not fit.
    #[must_use]
    pub fn new(
        image: &[u8],
        gdbios: &[u8],
        [firmware, asic]: [u16; 2],
        rate: u64,
        memory: MemId,
    ) -> Option<Self> {
        if gdbios.len() > usize::from(u16::MAX) {
            return None;
        }
        let mut contents: Box<[u8]> = vec![0; MEMORY_LEN].into();
        contents.get_mut(..image.len())?.copy_from_slice(image);
        let ([a, b], [c, d]) = (firmware.to_be_bytes(), asic.to_be_bytes());
        Some(Self {
            state: State::RESET,
            rate,
            versions: [a, b, c, d],
            gdbios: gdbios.into(),
            memory: MemBlock::media_backed(memory, contents),
            files: None,
            text: HostText::default(),
        })
    }

    /// Attach a deterministic virtual card file store.
    pub fn attach_host_files(&mut self, id: MemId, initial: &HostFileImage) {
        let (store, state) = HostFiles::new(id, initial);
        self.files = Some(store);
        self.state.files = state;
        self.state.name_len = 0;
        self.state.handles = [gdbios::Handle::FREE; gdbios::MAX_HANDLES];
        self.state.xfer_kind = 0;
        self.state.xfer_handle = 0;
        self.state.xfer_rem = 0;
        self.state.info_pos = 0;
        self.state.info_len = 0;
    }

    /// Export a deterministically sorted snapshot of all files in the virtual
    /// card store, or `None` when no store is attached.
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

    /// Text since the last call, each byte with its edge.
    pub fn take_text(&mut self) -> alloc::vec::Vec<(u64, u8)> {
        self.text.take()
    }

    /// Install a state the board has validated with [`State::valid_at`].
    pub fn restore(&mut self, state: State) {
        self.state = state;
        self.text.take();
    }

    /// Show `bank` in `page`. The bank wraps at 16 and a page above 5 is
    /// ignored.
    pub fn set_page(&mut self, page: u16, bank: u16) {
        if let Some(entry) = self.state.pages.get_mut(usize::from(page)) {
            *entry = bank.to_le_bytes()[0] & 15;
        }
    }

    pub fn enable_writes(&mut self, on: bool) {
        self.state.writable = on;
    }

    /// Offset into the memory of `offset` bytes from `$800000`.
    fn locate(&self, offset: u32) -> Option<usize> {
        let offset = offset as usize;
        let bank = *self.state.pages.as_slice().get(offset / PAGE_LEN)?;
        Some(usize::from(bank) * PAGE_LEN + offset % PAGE_LEN)
    }

    /// One byte of the cartridge window, from `$800000`.
    #[must_use]
    pub fn read(&self, offset: u32) -> u8 {
        self.locate(offset)
            .and_then(|at| self.memory.get(at))
            .unwrap_or(0xff)
    }

    pub fn write(&mut self, offset: u32, value: u8) {
        if self.state.writable
            && let Some(at) = self.locate(offset)
        {
            let written = self.memory.set(at, value);
            debug_assert!(written);
        }
    }

    /// The next edge at which a register changes by itself.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        [self.state.line_at, self.state.exchange_until]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn advance(&mut self, at: u64) {
        let state = &mut self.state;
        if state.line_at.take_if(|due| *due <= at).is_some() {
            state.line = true;
        }
        if state.exchange_until.take_if(|due| *due <= at).is_some() {
            state.latch = core::mem::take(&mut state.incoming);
            state.full = true;
        }
    }

    /// The word at a link register, without the effects of a read, or `None`
    /// where the board does not answer.
    #[must_use]
    pub fn peek_register(&self, address: u32) -> Option<u16> {
        let state = &self.state;
        match address {
            CONTROL => Some(
                (u16::from(state.line) * LINE)
                    | (u16::from(state.full) * FULL)
                    | (u16::from(state.exchange_until.is_some()) * BUSY),
            ),
            DATA => Some(u16::from(state.latch)),
            gdbios::ARGUMENT_HIGH => u16::try_from(state.service >> 16).ok(),
            gdbios::ARGUMENT_LOW => u16::try_from(state.service & 0xffff).ok(),
            gdbios::ARG1_HIGH => u16::try_from(state.service_arg1 >> 16).ok(),
            gdbios::ARG1_LOW => u16::try_from(state.service_arg1 & 0xffff).ok(),
            gdbios::DATA_BYTE => Some(u16::from(self.peek_data_byte())),
            _ => None,
        }
    }

    /// One word read of the general-purpose I/O range.
    pub fn read_register(&mut self, address: u32, at: u64) -> Option<u16> {
        self.advance(at);
        if address == gdbios::DATA_BYTE {
            return Some(u16::from(self.read_data_byte()));
        }
        let word = self.peek_register(address);
        if address == DATA {
            self.state.full = false;
        }
        word
    }

    /// One word write of the general-purpose I/O range.
    pub fn write_register(&mut self, address: u32, value: u16, at: u64) {
        self.advance(at);
        match address {
            CONTROL => self.control(value & (SELECT | REQUEST), at),
            DATA if self.state.exchange_until.is_none() => {
                let [_, sent] = value.to_be_bytes();
                self.state.incoming = if self.state.line {
                    self.exchange(sent)
                } else {
                    0
                };
                self.state.exchange_until =
                    Some(at.saturating_add(ticks(self.rate, EXCHANGE_MICROS)));
            }
            gdbios::ARGUMENT_HIGH => {
                self.state.service = self.state.service & 0xffff | u32::from(value) << 16;
            }
            gdbios::ARGUMENT_LOW => {
                self.state.service = self.state.service & !0xffff | u32::from(value);
            }
            gdbios::ARG1_HIGH => {
                self.state.service_arg1 = self.state.service_arg1 & 0xffff | u32::from(value) << 16;
            }
            gdbios::ARG1_LOW => {
                self.state.service_arg1 = self.state.service_arg1 & !0xffff | u32::from(value);
            }
            gdbios::CALL => self.call(value),
            gdbios::TEXT => self.text.extend(at, &value.to_be_bytes()[1..]),
            gdbios::NAME_BYTE => self.push_name_byte(value.to_be_bytes()[1]),
            gdbios::DATA_BYTE => self.write_data_byte(value.to_be_bytes()[1]),
            _ => {}
        }
    }

    fn control(&mut self, value: u16, at: u64) {
        let old = core::mem::replace(&mut self.state.control, value);
        if value == old {
            return;
        }
        if value == SELECT | REQUEST {
            self.state.line_at = Some(at.saturating_add(ticks(self.rate, HANDSHAKE_MICROS)));
        } else {
            self.state.line_at = None;
            // The first request ends with the select that carried it.
            if self.state.line && self.state.phase == Phase::Command {
                self.state.phase = Phase::Response;
                if self.state.count < 2 {
                    self.state.command = 0;
                }
                self.state.count = 0;
            }
            self.state.line = false;
        }
        if value & REQUEST == 0 {
            self.state.phase = Phase::Idle;
            self.state.command = 0;
            self.state.count = 0;
        } else if self.state.phase == Phase::Idle {
            self.state.phase = Phase::Command;
        }
    }

    /// The microcontroller's side of one exchange.
    fn exchange(&mut self, sent: u8) -> u8 {
        let index = self.state.count;
        self.state.count = index.saturating_add(1);
        match self.state.phase {
            Phase::Idle => 0,
            Phase::Command => {
                // Low byte first (note 3). The size has no use here.
                match index {
                    0 => self.state.command = u16::from(sent),
                    1 => self.state.command |= u16::from(sent) << 8,
                    _ => {}
                }
                0
            }
            Phase::Response => self.response(index as usize).unwrap_or(0),
        }
    }

    fn response(&self, index: usize) -> Option<u8> {
        match self.state.command {
            VERSION_COMMAND => self.versions.as_slice().get(index).copied(),
            BLOCK_COMMAND => match index.checked_sub(2) {
                None => {
                    let len = u16::try_from(self.gdbios.len()).ok()?;
                    len.to_be_bytes().as_slice().get(index).copied()
                }
                Some(at) => self.gdbios.get(at).copied(),
            },
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const RATE: u64 = 1_000_000;

    fn board(image: &[u8], gdbios: &[u8]) -> GameDrive {
        let id = MemId {
            path: [6, 0, 0, 0],
            key: 16,
        };
        GameDrive::new(image, gdbios, [0x0112, 0x0103], RATE, id).unwrap()
    }

    /// The program's side of the link, on a clock of one tick per poll.
    struct Program {
        board: GameDrive,
        at: u64,
    }

    impl Program {
        fn new(gdbios: &[u8]) -> Self {
            Self {
                board: board(&[], gdbios),
                at: 0,
            }
        }

        fn wait(&mut self, bit: u16, set: bool) {
            for _ in 0..100 {
                self.at += 1;
                let word = self.board.read_register(CONTROL, self.at).unwrap();
                if (word & bit != 0) == set {
                    return;
                }
            }
            panic!("bit {bit:04x} never became {set}");
        }

        fn control(&mut self, value: u16) {
            self.board.write_register(CONTROL, value, self.at);
        }

        fn handshake(&mut self) {
            self.wait(LINE, false);
            self.control(SELECT | REQUEST);
            self.wait(LINE, true);
        }

        fn byte(&mut self, value: u16) -> u8 {
            self.board.write_register(DATA, value, self.at);
            self.wait(BUSY, false);
            self.wait(FULL, true);
            let [_, byte] = self
                .board
                .read_register(DATA, self.at)
                .unwrap()
                .to_be_bytes();
            byte
        }

        fn word(&mut self, value: u16) -> u16 {
            let high = self.byte(value);
            let low = self.byte(value >> 8);
            u16::from_be_bytes([high, low])
        }

        fn request(&mut self, command: u16) {
            self.control(REQUEST);
            self.handshake();
            self.word(command);
            self.word(0);
            self.control(REQUEST);
            self.handshake();
        }
    }

    #[test]
    fn a_version_request_returns_both_versions() {
        let mut program = Program::new(&[]);
        for _ in 0..2 {
            program.request(VERSION_COMMAND);
            assert_eq!([program.word(0), program.word(0)], [0x0112, 0x0103]);
            // Nothing follows the response.
            assert_eq!(program.word(0), 0);
            program.control(0);
        }
        assert_eq!(program.board.state(), State::RESET);
        program.request(0x0c0c);
        assert_eq!(program.word(0), 0);
    }

    #[test]
    fn a_block_arrives_in_parts() {
        let block: Vec<u8> = (0..1301_u32).map(|i| (i * 7).to_le_bytes()[0]).collect();
        let mut program = Program::new(&block);
        program.request(BLOCK_COMMAND);
        let len = usize::from(program.word(0));
        assert_eq!(len, block.len());
        program.control(REQUEST);
        let mut loaded = Vec::new();
        while loaded.len() < len {
            program.handshake();
            for _ in 0..512.min(len - loaded.len()) {
                loaded.push(program.byte(0));
            }
            program.control(REQUEST);
        }
        program.control(0);
        assert_eq!(loaded, block);
        assert_eq!(program.board.state().phase, Phase::Idle);
    }

    #[test]
    fn steps_out_of_order_leave_the_line_low() {
        let mut program = Program::new(&[1; 8]);
        // A byte without a packet is lost and reads 0.
        assert_eq!(program.byte(0x55), 0);
        // Selecting without a request does not raise the line.
        program.control(SELECT);
        program.at += 1000;
        assert_eq!(
            program.board.read_register(CONTROL, program.at),
            Some(0),
            "no request"
        );
        // A request cut short is an unknown command.
        program.control(0);
        program.control(REQUEST);
        program.handshake();
        program.byte(BLOCK_COMMAND);
        program.control(REQUEST);
        program.handshake();
        assert_eq!(program.word(0), 0);
        program.control(0);
        // The next packet is not affected.
        program.request(BLOCK_COMMAND);
        assert_eq!(program.word(0), 8);
        // A second write during an exchange is ignored.
        program.board.write_register(DATA, 0, program.at);
        program.board.write_register(DATA, 0, program.at);
        program.wait(BUSY, false);
        assert_eq!(program.board.state().count, 3);
        // Nothing else answers in between.
        assert_eq!(program.board.read_register(0xf1_6000, program.at), None);
        assert_eq!(program.board.read_register(0xf1_6006, program.at), None);
    }

    #[test]
    fn six_pages_show_any_of_sixteen_banks() {
        let mut image = vec![0; MEMORY_LEN];
        for bank in 0..16 {
            image[bank * PAGE_LEN] = 0x10 + u8::try_from(bank).unwrap();
            image[bank * PAGE_LEN + PAGE_LEN - 1] = 0x20 + u8::try_from(bank).unwrap();
        }
        let mut board = board(&image, &[]);
        for page in 0..6 {
            assert_eq!(board.read(page * 0x10_0000), 0x10 + page.to_le_bytes()[0]);
        }
        for (page, bank) in (0..6_u16).zip([15, 0, 7, 7, 8, 0x12]) {
            board.set_page(page, bank);
            let start = u32::from(page) * 0x10_0000;
            let bank = bank.to_le_bytes()[0] & 15;
            assert_eq!(board.read(start), 0x10 + bank);
            assert_eq!(board.read(start + 0x0f_ffff), 0x20 + bank);
        }
        let before = board.state();
        board.set_page(6, 1);
        assert_eq!(board.state(), before);
        assert_eq!(board.read(0x60_0000), 0xff);

        // Pages 2 and 3 show the same bank.
        board.write(0x20_0010, 0x99);
        assert_eq!(board.read(0x20_0010), 0);
        board.enable_writes(true);
        board.write(0x20_0010, 0x99);
        assert_eq!(board.read(0x30_0010), 0x99);
        assert_eq!(board.memory.bytes()[7 * PAGE_LEN + 0x10], 0x99);
    }

    #[test]
    fn the_service_port_runs_the_functions_of_the_block() {
        let mut board = board(&[], &[]);
        let mut call = |function, argument: u32| {
            let [a, b, c, d] = argument.to_be_bytes();
            board.write_register(gdbios::ARGUMENT_HIGH, u16::from_be_bytes([a, b]), 0);
            board.write_register(gdbios::ARGUMENT_LOW, u16::from_be_bytes([c, d]), 0);
            board.write_register(gdbios::CALL, function, 0);
            let high = board.read_register(gdbios::ARGUMENT_HIGH, 0).unwrap();
            let low = board.read_register(gdbios::ARGUMENT_LOW, 0).unwrap();
            let result = u32::from(high) << 16 | u32::from(low);
            (result, board.state().pages, board.state().writable)
        };
        let start = [0, 1, 2, 3, 4, 5];
        assert_eq!(call(3, 7), (0x0100, start, false));
        assert_eq!(call(5, 0x0002_000e), (0, [0, 1, 14, 3, 4, 5], false));
        let pages = [6, 5, 4, 3, 2, 1];
        assert_eq!(call(6, 0xff12_3456), (0, pages, false));
        assert_eq!(call(4, 1), (0, pages, true));
        // The caller sets only the low word.
        assert_eq!(call(4, 0xdead_0000), (0, pages, false));
        assert_eq!(call(9, 1).0, 0);
        assert_eq!(call(10, 1).0, u32::MAX);
        // Text leaves the state alone.
        let state = board.state();
        board.write_register(gdbios::TEXT, 0xff41, 7);
        assert_eq!(board.take_text(), [(7, b'A')]);
        assert_eq!((board.take_text(), board.state()), (vec![], state));
    }

    #[test]
    fn a_packet_resumes_from_its_saved_state() {
        let block = [0xa1, 0xb2, 0xc3, 0xd4];
        let mut program = Program::new(&block);
        program.request(BLOCK_COMMAND);
        program.word(0);
        program.board.set_page(1, 9);
        // In the middle of an exchange.
        program.board.write_register(DATA, 0, program.at);
        let state = program.board.state();
        assert!(state.valid_at(program.at, RATE));
        assert!(!state.valid_at(program.at + EXCHANGE_MICROS + 1, RATE));

        let mut copy = Program::new(&block);
        copy.board.restore(state);
        copy.at = program.at;
        for program in [&mut program, &mut copy] {
            program.wait(FULL, true);
            assert_eq!(program.board.read_register(DATA, program.at), Some(0xa1));
            assert_eq!(program.word(0), 0xb2c3);
        }
        assert_eq!(program.board.state(), copy.board.state());

        assert!(State::RESET.valid_at(0, RATE));
        let mut wrong = State::RESET;
        wrong.pages[3] = 16;
        assert!(!wrong.valid_at(0, RATE));
        wrong = State::RESET;
        wrong.line = true;
        assert!(!wrong.valid_at(0, RATE));
    }

    #[test]
    fn oversized_parts_are_refused() {
        let id = MemId {
            path: [6, 0, 0, 0],
            key: 16,
        };
        let new = |image: &[u8], block: &[u8]| GameDrive::new(image, block, [0; 2], RATE, id);
        assert!(new(&vec![0; MEMORY_LEN + 1], &[]).is_none());
        assert!(new(&[], &vec![0; 0x1_0000]).is_none());
    }

    #[test]
    fn state_layout_is_locked() {
        top_state::file::assert_locked_layout(*b"JGDV", 2, top_state::file::layout::<State>());
    }
}
