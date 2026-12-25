// SPDX-License-Identifier: MPL-2.0
//! # Sega GD-ROM drive
//!
//! ## Overview
//!
//! The drive is an ATA packet device on the G1 bus of the system chip. The
//! host writes an ATA command to the task file; for the packet command it
//! then writes a 12-byte packet through the data register, and data moves
//! through the data register (PIO) or by G1 DMA into main memory. The
//! packets are Sega's own set, not the MMC set of a PC drive. The drive
//! signals completion on the external interrupt of the system chip.
//! Official \[1] §4.1.1, §8.4.4; \[2].
//!
//! A GD-ROM disc has a single-density area that any CD drive reads and a
//! high-density area that starts at frame address 45,150, which is 10
//! minutes and 2 seconds. Each area has its own table of contents; the host
//! selects the area in the get-TOC packet. Official \[2] §6.1.1, §8.2.
//!
//! [`GdRom`] is the drive. The disc is a [`top_disc::CdMedia`] that stays
//! with the owner. The crate has no clock: [`Wait`] and [`Motion`] say what
//! is going on and the owner decides how long it takes (U-5261).
//!
//! ## Register map
//!
//! Offsets from the drive block of the board (`005F_7000`). Registers are
//! 8 bits wide except the data register. Official \[1] §8.4.4.
//!
//! | Offset | Read | Write |
//! |---|---|---|
//! | `18` | Alternate status | Device control |
//! | `80` | Data (16 bits) | Data (16 bits) |
//! | `84` | Error | Features |
//! | `88` | Interrupt reason | Sector count |
//! | `8C` | Sector number: drive status and disc format | - |
//! | `90` | Byte count low | Byte count low |
//! | `94` | Byte count high | Byte count high |
//! | `98` | Drive select | Drive select |
//! | `9C` | Status | Command |
//!
//! ## Quirks
//!
//! Official \[2] unless a line says otherwise.
//!
//! 1. Reading the status register acknowledges the drive's interrupt;
//!    reading the alternate status does not. Writing a command withdraws it
//!    too (choice, ATA practice). There is no interrupt when the drive asks
//!    for the packet: the host polls.
//! 2. The sector number register does not hold a sector number: its low
//!    four bits are the drive status and its high four bits the disc
//!    format. It changes at any time.
//! 3. The features and byte count registers are looked at after the last
//!    byte of the packet, not when the command is written. Bit 0 of the
//!    features selects DMA, for the two read packets only. The byte count
//!    is then the most the host takes in one block; the drive replaces it
//!    with the size of each block. Zero is no limit (choice). A block never
//!    crosses a sector (choice).
//! 4. A reset leaves status 0, error 1, sector count 1, byte count `EB14`
//!    and drive select 0 in the task file. The document also lists sector
//!    number 1, and says elsewhere that the register shows the drive status
//!    from that moment on; the second is what happens here.
//! 5. The soft reset and no-operation commands are taken while the drive is
//!    busy, other commands are ignored then. A soft reset raises no
//!    interrupt (§3.3.1.2; §4.2 lists it among the commands that do), keeps
//!    the drive select and the transfer modes, and puts the mode block back.
//!    No operation ends the running command and, like an unknown command,
//!    reports an abort.
//! 6. After a reset or a closed lid, the next packet that needs a disc fails
//!    once with a unit attention. The status, mode, error and open tray
//!    packets do not (choice, U-5263).
//! 7. The lid has no motor. After an open tray packet the drive is busy
//!    until the user opens the lid. The packet itself ends at once (choice).
//! 8. After spinning up, the head waits at frame 150 of a CD and at frame
//!    45,150 of a GD-ROM. The home position is frame 150.
//! 9. After the standby time in pause, 180 seconds unless changed, the disc
//!    stops.
//! 10. The table of contents reply always has 102 four-byte entries: 99
//!     tracks, then the first-track, last-track and lead-out descriptors.
//!     The address of an unused track is all ones; its control byte is `FF`
//!     too (choice).
//! 11. In the status reply the control byte is the first byte of subcode Q,
//!     with the control bits in the high half. The table of the document has
//!     the two halves the other way round, its text does not.
//! 12. The error of a packet can be read until the next packet, which clears
//!     it. Reading it is such a packet.
//! 13. Playing stops at the lead-out even if repeats are left. The end
//!     address itself is not played (choice).
//! 14. For set mode the text says that the interrupt reason shows a transfer
//!     to the host, the figure and the table say from it. The figure is
//!     followed.
//! 15. The subcode reply for channel Q is 14 bytes long. The table of
//!     formats says 12, the layout and its length field 14.
//! 16. The document wants reserved packet bytes refused if they are not
//!     zero. They are ignored here (choice).
//!
//! 17. The disc check (`70` then `71`) leaves the drive in pause if the boot
//!     ROM may start the disc, a GD-ROM or a CD-ROM XA, and in standby if not.
//!     Secondary \[4], confidence medium. The `71` reply is 1012 bytes long
//!     and carries variable-length records: byte 0 of a record is skipped,
//!     byte 1 is the record length `L`, and byte `L - 1` is the decoded byte.
//!     The boot ROM's syscall library decodes one byte from record 0 and
//!     requires bit 4 (`0x10`) to be set (observed in boot ROM 1.01d,
//!     confidence high). Here record 0 has length 3 with payload `0x1F` for
//!     GD-ROM and CD-ROM XA discs and `0x00` for other discs; the remaining
//!     bytes are zero (U-5260).
//! 18. The boot ROM reads the system version of the mode block before it
//!     looks at a disc, and gives up unless it is "Rev" or "rev", a space
//!     and a digit. From the digit it learns what the drive can do.
//!     Confidence high (observed in the boot ROM).
//!
//! ## Known unknowns
//!
//! - U-5260: what the two packets of the disc check do, and the meaning of
//!   the data.
//! - U-5261: spin-up, seek and read timing, and the delays between the
//!   phases of a command.
//! - U-5262: the identification texts, and replies the document leaves
//!   open.
//! - U-5263: which packets report a unit attention, and the sense code of
//!   some refused requests.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, §4.1 (G1 bus,
//!    GD-ROM), §8.4.1.3 (G1 DMA), §8.4.4 (task file and ATA commands).
//! 2. Sega, *GD-ROM Protocol SPI (Sega Packet Interface) Specifications*,
//!    version 1.30, 12 January 1999.
//!    <https://segaretro.org/images/7/72/Cdif131e.pdf>
//! 3. Sega, *GD-ROM Format Basic Specifications*, version 2.14, table 4-1,
//!    as cited by the layout module of `top-disc`.
//! 4. Flycast, `core/hw/gdrom/gdromv3.cpp` (`0x70`, `0x71`, the texts of
//!    the mode block) and `gdrom_response.cpp` (the length of the reply).

#![no_std]
#![forbid(unsafe_code)]

mod command;
mod drive;
pub mod modes;
pub mod packet;
pub mod regs;
pub mod reply;
pub mod sector;
pub mod sense;

pub use drive::{DriveState, GdRom, Motion, Wait};
pub use modes::Identity;
pub use packet::{PACKET_LEN, PacketCommand};
pub use regs::{AtaCommand, DiscFormat, DriveStatus, GdRomState, Register};
pub use sense::Sense;
pub use top_disc::{FAD_OFFSET, HIGH_DENSITY_START_FAD};

/// Length in bytes of a table of contents reply (quirk 10).
pub const TOC_REPLY_LEN: usize = 408;
/// Length in bytes of the identify device reply.
pub const IDENTIFY_LEN: usize = 80;
