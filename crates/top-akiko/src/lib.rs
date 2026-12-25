// SPDX-License-Identifier: MPL-2.0
//! Commodore "Akiko" (part 391563-01): the CD32 gate array.
//!
//! # Used in
//!
//! Commodore Amiga CD32 only.
//!
//! # Overview
//!
//! Akiko gives the console what an Amiga 1200 does not have: the host
//! interface of the CD-ROM drive (a command channel, sector data moved
//! into Chip RAM by DMA, subcode), a chunky-to-planar converter, the two
//! I²C lines of the 1 KiB save EEPROM, and board glue. It sits on the
//! processor bus at `$B80000`. (Consensus \[2]\[3].)
//!
//! No manufacturer register specification is public. The converter's
//! software contract is official \[1]. The CD side comes from three
//! emulators at the revisions pinned in `docs/research/cd32/references.md`:
//! `WinUAE` \[5], which binds, MAME \[6] and Minimig-AGA \[7]. None of them
//! names its sources, so their agreement is not independent evidence.
//! The CD driver, save driver and headers of AROS \[8], a free operating
//! system, are the software side of the same interface.
//! Below, "all three" marks agreement and a name a claim of that source
//! alone. Nothing here has been checked on a console (`U-4910`).
//!
//! # Register map
//!
//! Offsets from `$B80000`. The names are in [`cd`]. The last column says who
//! implements the row as written: W is `WinUAE`, G is Minimig-AGA, M is MAME.
//!
//! ```text
//! off  size  acc  reset      meaning                                   by
//! $00  long  R    $C0CACAFE  identification; Kickstart tests $CAFE     W G
//! $04  long  R    $80000000  CD interrupt requests                     W G
//! $08  long  R/W  0          CD interrupt enables, bits 31-24          W G
//! $0C  long  R    -          copy of $08                               W G
//! $10  long  W    0          sector buffer base, bits 23-12            W G
//! $14  long  W    0          command page base, bits 23-10             W G
//! $18  byte  R    $C2        subcode position                          W
//! $18  byte  W    -          any value clears request 31               W G
//! $19  byte  R    0          command ring position                     W G M
//! $1A  byte  R    0          reply ring position                       W G M
//! $1B  byte  R    0          always 0                                  W G M
//! $1D  byte  W    0          command ring end; clears request 27       W G
//! $1F  byte  W    0          reply ring end; clears request 28         W G
//! $20  word  R/W  0          free sector slots; a write clears         W G
//!                            request 26
//! $24  long  R/W  0          control flags, bits 31-23                 W G
//! $28  byte  R/W  0          command and reply bytes without DMA       W G
//! $30  byte  R/W  0          I2C levels: bit 7 clock, bit 6 data       W G
//! $32  byte  R/W  0          I2C directions, a set bit drives          W G
//! $38  long  R/W  -          chunky-to-planar converter, contract      W G M
//!                            official [1]
//! ```
//!
//! Where the other sources differ: Minimig resets `$18` to 0. MAME reads
//! `$0000CAFE` at `$00`, resets `$04` to 0 and lets software write it,
//! stores `$08` and `$24` unmasked, reads `$10` and `$14` back, clears no
//! request on a write to `$20`, has no `$1F` and no `$28`, and keeps the
//! I²C bits of `$30` and `$32` in one long word at the same bit positions.
//!
//! Reads of `$10-$17` and `$1C-$1F` return the four bytes of `$18-$1B`
//! again, so the two base addresses cannot be read back (`WinUAE`, Minimig;
//! MAME returns them). Unlisted offsets read 0. The 64 bytes repeat
//! through `$B80000-$B87FFF`; `$B88000-$B8FFFF` reads 0 and ignores writes
//! (`WinUAE`).
//!
//! Requests and enables use the same bits:
//!
//! ```text
//! bit  request                             cleared by
//! 31   a subcode buffer was filled         write to $18
//! 30   the data port can take a byte       write to $28 while command DMA is off
//! 29   a reply byte waits at the port      the last reply byte leaving, or a
//!                                          read of $28 with none waiting
//! 28   the reply ring reached its end      write to $1F
//! 27   the command ring reached its end    write to $1D
//! 26   a sector slot was filled            write to $20
//! 25   sector data was lost                control bit 26 going from 0 to 1
//! ```
//!
//! Control flags:
//!
//! ```text
//! 31  subcode to Chip RAM
//! 30  commands from the command ring, else from $28
//! 29  replies to the reply ring, else to $28
//! 28  set by software while it reads sectors; effect not known
//! 27  sector slots active; while clear, $20 is held at 0
//! 26  sector data path on; a rising edge clears the sector counter
//! 25  data mode, effect not known; clear in normal use
//! 24  data mode, effect not known
//! 23  rate of the vertical count sent to CIA-A: 0 = 50 Hz, 1 = 60 Hz
//!     (WinUAE). AROS names it a reset, pulses it at start and leaves it 0
//! ```
//!
//! # Buffers in Chip RAM
//!
//! The command page at the base in `$14` (all three; a comment in `WinUAE`
//! swaps the two rings, its code does not):
//!
//! ```text
//! +$000  256 bytes  reply ring, drive to memory
//! +$100  2 x 128    subcode buffers
//! +$200  256 bytes  command ring, memory to drive
//! ```
//!
//! Sector slot `n` (0 to 15) is at the base in `$10` plus `n * $1000`
//! (`WinUAE`, Minimig):
//!
//! ```text
//! +$000  3 bytes     0
//! +$003  1 byte      sector counter, modulo 32
//! +$004  2348 bytes  raw sector from byte 4: rest of the sync, header, data,
//!                    error correction
//! +$C00  146 bytes   written as 0. AROS calls $C00-$FFF the error status of
//!                    the sector; contents on hardware not known
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Converter. Software writes exactly eight long words, 32 chunky
//!    pixels of 8 bits, then reads up to eight long words: bit plane 0
//!    first, each holding one bit of all 32 pixels. The operating system
//!    hands out the register address through `GfxBase->ChunkyToPlanarPtr`
//!    and requires the caller to own the Blitter while using it.
//!    (Official \[1].)
//! 2. Converter bit order. The first byte written is the leftmost pixel
//!    and lands in bit 31 of each plane word. (All three.)
//! 3. Converter misuse. Both positions wrap modulo eight. A write restarts
//!    reading at plane 0, and a read restarts writing at the first long
//!    word. (All three.) Byte and word accesses are `U-4911`.
//! 4. The save memory is a 24C08-class I²C serial EEPROM: 1024 bytes in
//!    four 256-byte blocks selected by two bits of the device address,
//!    with a 16-byte page write buffer. (Official \[4] for the part
//!    class; the fitted part number is secondary.) [`eeprom`] models it.
//! 5. Interrupt line. While a request and its enable are both set, Akiko
//!    asserts the `PORTS` request of Paula, processor level 2, the line of
//!    CIA-A. (All three; `WinUAE` and Minimig treat it as a level.) Software
//!    clears the cause here first and `INTREQ` after it.
//! 6. After reset request 31 is set (`WinUAE`, Minimig).
//! 7. A ring moves bytes while its position differs from its end. When
//!    they become equal it stops, even inside a packet, and raises its
//!    request. Positions are 8 bits wide and wrap. The rest of a reply
//!    waits until software moves the end. (`WinUAE`, Minimig.)
//! 8. The command ring does not move while control bit 26 is set, while a
//!    command is executing, or while a reply is still waiting.
//!    (`WinUAE`; Minimig queues the bytes instead.)
//! 9. After a write to `$1D` or `$1F` the ring waits three video lines.
//!    Then replies move at once and commands at one byte a line.
//!    (`WinUAE`, a choice of its author: `U-4912`.)
//! 10. Free slots. A write to `$20` sets slot bits and cannot clear any.
//!     The highest set bit is filled first; its bit is then cleared and
//!     request 26 raised, once per sector. (`WinUAE`, Minimig. `WinUAE` notes
//!     a title that fails to load with another order. MAME picks the slot
//!     from the sector number and interrupts when all slots are full.)
//! 11. A sector that arrives with no free slot waits; the drive position
//!     does not advance. (`WinUAE`, Minimig. When request 25 rises on
//!     hardware is not known: neither raises it.)
//! 12. Subcode. The two buffers alternate, starting with the one the
//!     position is not in. Each gets the 96 interleaved bytes P to W of
//!     one sector, then `$FF $FF $00 $00`. The position then reads 100 or
//!     228, and request 31 rises. (`WinUAE`, Minimig.)
//! 13. I²C. An input line reads the level on the wire. (Minimig. `WinUAE`
//!     applies a new direction only at the next write to `$30`; MAME reads
//!     the clock as 0 while it is an input.) [`I2cLines`] uses the wire.
//!
//! # Drive protocol
//!
//! Commands and replies are packets. The first byte has the command code
//! in bits 3-0 and a counter chosen by software in bits 7-4; the reply
//! repeats it. One checksum byte follows, and the whole packet adds up to
//! `$FF` modulo 256. (All three.) Lengths leave out the checksum and
//! come from `WinUAE` and Minimig.
//!
//! ```text
//! code  name      bytes  reply
//! 0     none      1      1 byte: the code
//! 1     stop      2      2 bytes: code, 0
//! 2     pause     1      2 bytes: code, status
//! 3     resume    1      2 bytes: code, status
//! 4     position  12     2 bytes: code, result
//! 5     LED       2      byte 1 bit 0 is the LED; if bit 7 is set, 2 bytes:
//!                        code, 1 if lit. Else none
//! 6     sub-Q     1      15 bytes
//! 7     identify  1      20 bytes: code, door, then the 18 characters
//!                        "CHINON  O-658-2 24"
//! 8 9 A not known 4 1 2  none
//! B-F   invalid   -      error packet
//! ```
//!
//! MAME answers code 5 with a table of contents entry and ignores codes 0
//! and 1. AROS uses codes 0 to 7 as in the table, with the same lengths.
//!
//! Status bits: 0 door closed, 3 playing, 7 error. A command with a wrong
//! checksum gets `x5 $88|door` and an invalid code `x5 $80|door`, where `x`
//! is the counter. Without a disc, codes 1 to 3 reply `$F8|door`. The
//! names of further error codes in `WinUAE`: `$90` drawer, `$98` unreadable,
//! `$A0` address, `$A8` data, `$C8` focus, `$D0` spindle, `$D8` tracking,
//! `$E0` sled, `$E8` track jump, `$F0` seek.
//!
//! Position command. Numbers are BCD minute, second, frame, with 00:02:00
//! as the first sector of the program area:
//!
//! ```text
//! 1-3   start
//! 4-6   end
//! 7     bit 7 read data; bit 2 scan forward, bit 3 scan backward. AROS
//!       sends 3 to read the table of contents
//! 8     bit 6 double speed
//! 10    bit 2: no subcode (WinUAE), play instead of seek (MAME), motor on
//!       (AROS, which sets it to read and to play)
//! ```
//!
//! - Bit 7 of byte 7 set: result `$02`. Sectors go to the free slots from
//!   the start position. `WinUAE` does not stop at the end position.
//! - Clear, start at or after 00:02:00: audio. Result `$42`, then a packet
//!   `$04 $0A|door` when sound starts and `$04 door` when it ends, or
//!   `$04 $80|door` if it cannot start.
//! - Clear, start before 00:02:00: the lead-in. Result `$00`, then the
//!   table of contents, one packet per sector time, each entry three times.
//! - No disc: result `$01`.
//!
//! A table of contents packet has 15 bytes: `$06 $0A`, then 0, control and
//! address (control in bits 7-4), 0, point, running time in 3 bytes, 0,
//! position in 3 bytes, 2 bytes of 0. Points `$A0`, `$A1` and `$A2` come
//! first; the others are track numbers in BCD. With no table the second
//! byte is `$80|door`. The sub-Q reply has the same length: code, 0, 0,
//! control and address, track, index, track time in 3 bytes, 0, disc time
//! in 3 bytes, 2 bytes of 0.
//!
//! Packets without a command. At power-on with a disc in the drive, the
//! first packet is `$0A $01`. Nothing else is sent until command 7 has been
//! answered. After that, a change of disc sends `$0A $01` or, for an empty
//! drive, `$0A $00`. (`WinUAE`. AROS expects `$83` with a disc and takes
//! any other value, `$80` in its table, as no disc: `U-4912`.)
//!
//! Times. Sectors arrive 75 times a second, or 150 at double speed. `WinUAE`
//! runs a command in the video line of its last byte. Its seek takes one
//! sector time below 100 sectors of distance, else ten plus one per 1000
//! sectors, 100 at most. Those are choices, not measurements (`U-4912`).
//!
//! # Known unknowns
//!
//! - `U-4903`: the interrupt line, open to a check on a console.
//! - `U-4910`: register details on which the sources differ or are silent.
//! - `U-4911`: byte and word accesses to the converter.
//! - `U-4912`: the drive's times, codes 8 to 10 and the positions above that
//!   the sources read differently.
//! - `U-4963`: which bus slots the DMA takes.
//!
//! # References
//!
//! - \[1] Commodore, *Amiga Developer CD 2.1*,
//!   `CD32/CD32_Support/doc/WriteChunkyPixels.doc`.
//! - \[2] Wikipedia, "Amiga custom chips" (Akiko section) and "Amiga
//!   CD32".
//! - \[3] The Big Book of Amiga Hardware, CD32 entry.
//! - \[4] Atmel, AT24C08 two-wire serial EEPROM datasheet.
//! - \[5] `WinUAE`, `akiko.cpp`.
//! - \[6] MAME, `akiko.cpp`, and `amiga.cpp` for the interrupt line.
//! - \[7] Minimig-AGA for MiSTer, `akiko.v`.
//! - \[8] AROS, `arch/m68k-amiga`: `devs/cd/cd32.c`, `cd32.h`,
//!   `chinon.h` and `nvdisk/akiko.c`.
//!
//! Research provenance: \[5] to \[8] were read for the behaviour above,
//! which is described and implemented in our own words.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

pub mod cd;
pub mod eeprom;

/// Address of the chip on the processor bus.
pub const BASE: u32 = 0x00B8_0000;
/// The value of the identification register.
pub const IDENTIFICATION: u32 = 0xC0CA_CAFE;
/// Offset of the identification register.
pub const OFFSET_IDENTIFICATION: u8 = 0x00;
/// Offset of the chunky-to-planar register.
pub const OFFSET_CHUNKY_TO_PLANAR: u8 = 0x38;

/// Bytes of the save EEPROM (quirk 4).
pub const EEPROM_BYTES: usize = 1024;
/// Bytes of the EEPROM page write buffer.
pub const EEPROM_PAGE_BYTES: usize = 16;
/// The four fixed high bits of the EEPROM device address byte.
pub const EEPROM_DEVICE_TYPE: u8 = 0b1010;

/// Chunky pixels per conversion.
pub const CHUNKY_PIXELS: usize = 32;

/// The chunky-to-planar converter (quirks 1 to 3).
///
/// A write stores four pixels at the write position, advances it modulo
/// eight long words and restarts reading at plane 0. A read returns the
/// current plane, advances modulo eight and restarts writing at the first
/// long word. Pixels never written read as zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkyToPlanar {
    /// The 32 chunky pixels, leftmost first.
    pub chunky: [u8; CHUNKY_PIXELS],
    /// Next long word to be written, 0 to 7.
    pub write_index: u8,
    /// Next bit plane to be read, 0 to 7.
    pub read_index: u8,
}

pod_struct!(ChunkyToPlanar {
    1 => chunky: [u8; CHUNKY_PIXELS],
    2 => write_index: u8 => 0..8,
    3 => read_index: u8 => 0..8,
});

impl ChunkyToPlanar {
    /// An empty converter.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            chunky: [0; CHUNKY_PIXELS],
            write_index: 0,
            read_index: 0,
        }
    }

    /// A long-word write of four chunky pixels.
    pub fn write(&mut self, value: u32) {
        let start = usize::from(self.write_index & 7) * 4;
        self.chunky[start..start + 4].copy_from_slice(&value.to_be_bytes());
        self.write_index = (self.write_index + 1) & 7;
        self.read_index = 0;
    }

    /// A long-word read of the next bit plane.
    pub fn read(&mut self) -> u32 {
        let plane = self.read_index & 7;
        self.read_index = (plane + 1) & 7;
        self.write_index = 0;
        self.plane(plane)
    }

    /// Bit plane `plane` (0 to 7) of the stored pixels: pixel 0 in bit
    /// 31.
    #[must_use]
    pub fn plane(&self, plane: u8) -> u32 {
        self.chunky.iter().fold(0, |word, &pixel| {
            (word << 1) | u32::from((pixel >> (plane & 7)) & 1)
        })
    }
}

impl Default for ChunkyToPlanar {
    fn default() -> Self {
        Self::new()
    }
}

/// Bit of the clock line in the two I²C registers.
pub const I2C_CLOCK: u8 = 0x80;
/// Bit of the data line in the two I²C registers.
pub const I2C_DATA: u8 = 0x40;

/// The two I²C lines Akiko drives toward the EEPROM. A line is an
/// open-drain output: it reads low when either side pulls it low.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct I2cLines {
    /// Levels Akiko drives on the lines it has set as outputs.
    pub output: u8,
    /// A set bit makes Akiko drive that line.
    pub direction: u8,
}

pod_struct!(I2cLines {
    1 => output: u8,
    2 => direction: u8,
});

impl I2cLines {
    /// Both lines released, as after reset.
    #[must_use]
    pub const fn released() -> Self {
        Self {
            output: 0,
            direction: 0,
        }
    }

    /// The level on the clock line, with the pull-up.
    #[must_use]
    pub const fn clock_level(&self) -> bool {
        self.direction & I2C_CLOCK == 0 || self.output & I2C_CLOCK != 0
    }

    /// The level on the data line, given whether the EEPROM is pulling it
    /// low.
    #[must_use]
    pub const fn data_level(&self, device_pulls_low: bool) -> bool {
        (self.direction & I2C_DATA == 0 || self.output & I2C_DATA != 0) && !device_pulls_low
    }
}

#[cfg(test)]
mod tests;
