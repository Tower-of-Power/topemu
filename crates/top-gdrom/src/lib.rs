// SPDX-License-Identifier: MPL-2.0
//! # Sega GD-ROM drive
//!
//! **Used in** Sega Dreamcast, on the G1 interface of Holly. \[1]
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
//! with the owner. The drive holds no internal clock; [`Wait`] and [`Motion`]
//! describe active electronics and mechanical phases, and [`timing`] provides
//! the deterministic GD-ROM timing model (spin-up, distance and
//! density-crossing seek curve, CAV/CLV read cadence, and G1 DMA mode
//! pacing) in nanoseconds (U-5261).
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
//! The ATA opcodes and bit assignments are in [`regs`]. The [`packet`] table
//! covers all 14 commands in \[2] p. 39 and separates the two undocumented
//! opcodes. Codes and register offsets are hexadecimal. Byte positions and
//! lengths are decimal, starting at byte zero.
//!
//! ## Behaviour and quirks
//!
//! **Packet phases** (official \[2] §§3.2–3.4, 5 and 7, pp. 8–19, 23–25,
//! 31–38). With BSY and DRQ clear, set up the task file and write `A0`.
//! BSY must assert within 400 ns. That bound says nothing about when the
//! packet can be written. While BSY is set, wait. At each handoff the
//! drive publishes the reason (IO in bit 1, `CoD` in bit 0) and DRQ before
//! or as it releases BSY.
//!
//! | Handoff with BSY clear | Reason | DRQ | Host action |
//! |---|---|---|---|
//! | Packet request | `01` | 1 | Poll, then write six words, low byte first |
//! | PIO input | `02` | 1 | Acknowledge interrupt, read Byte Count bytes |
//! | PIO output (set mode) | `00` | 1 | Acknowledge interrupt, write Byte Count bytes |
//! | Completion | `03` | 0 | Acknowledge interrupt, check DRDY and CHECK |
//!
//! After word six the drive drops DRQ and takes BSY. For PIO it publishes
//! each block's byte count before signalling. At block end DRQ falls and
//! the drive can take BSY again for another block. A non-data command or
//! zero transfer length skips the payload. On completion the drive sets
//! DRDY and the final reason before INTRQ. On CHECK, read Error and issue
//! `13` immediately for the detail. See quirks 12 and 14.
//!
//! **DMA reads** (official \[1] §§2.6.3, 8.4.1.3 and \[2] §7.3). The packet
//! still travels by PIO. DMARQ and DMACK carry the handshake for the data
//! phase, with no PIO block interrupts. A zero sector count skips even
//! that handshake. The direction is drive to RAM despite the introductory
//! sentence of §7.3. On Holly program the destination, byte length,
//! direction 1, enable and start. Count 32-byte units towards the G1
//! transfer. Its end (normal interrupt bit 14) and packet completion
//! (external bit 0) are independent. In Flycast a short DMA can finish
//! while sectors remain for a later DMA. When both end together it signals
//! DMA first (`single-source` \[4], board mapping \[8], bus timing U-5244).
//!
//! The following rules are official \[2] unless marked otherwise.
//!
//! 1. Reading Status or writing Command clears the held drive interrupt.
//!    Alternate Status leaves it pending. nIEN masks the output. Poll for
//!    packet readiness without waiting for an interrupt (§§3.2, 7).
//! 2. Sector Number combines format (high nibble) and mechanism state
//!    (low nibble). BUSY here means motion or transition, distinct from
//!    task-file BSY. Sample outside command execution and confirm with a
//!    second read or request status (§3.4, pp. 17–19).
//! 3. The drive samples Features and Byte Count after the packet. Features
//!    bit 0 selects DMA only for `30` and `31`. DMA ignores Byte Count.
//!    For PIO this model limits each block to the host count rounded down
//!    to even, treats a resulting zero as unlimited and ends a block at
//!    each sector boundary (choices, U-5264). This is separate from the
//!    packet's allocation length (§8.1).
//! 4. A reset leaves status 0, error 1, sector count 1, byte count `EB14`
//!    and drive select 0 in the task file. The document also lists sector
//!    number 1, and says elsewhere that the register shows the drive status
//!    from that moment on; the second is what happens here.
//! 5. Soft reset and NOP can interrupt a busy command (§5). Reset
//!    restores mode defaults and preserves DRV. Follow the BSY-only
//!    indication in §3.3.1.2 despite the interrupt in §4.2. This model
//!    retains transfer modes and ignores NOP during reset (choices).
//!    Unknown ATA commands raise INTRQ with ABRT and CHECK (§5).
//!    NOP reports those bits too (`single-source`, Flycast \[4]).
//! 6. After a reset or a closed lid, the next packet that needs a disc fails
//!    once with a unit attention. The status, mode, error and open tray
//!    packets do not (choice, U-5263).
//! 7. The lid has no motor. After an open tray packet the drive is busy
//!    until the user opens the lid. The packet itself ends at once (choice).
//! 8. After spinning up, the head waits at frame 150 of a CD and at frame
//!    45,150 of a GD-ROM. The home position is frame 150 (§6.1.1).
//! 9. After the standby time in pause, 180 seconds unless changed, the disc
//!    stops.
//! 10. Get TOC (`14`, pp. 53–56) returns up to 408 bytes for one area.
//!     At offset four times (track number minus one), return control in
//!     the high nibble, ADR in the low nibble, then the 24-bit start FAD.
//!     Keep the original track numbers. On GD, area 0 has tracks 1 and 2.
//!     Area 1 starts with track 3 at offset 8 (`consensus` \[5]\[7]).
//!     An unused slot has FAD `FFFFFF` and control/ADR `FF` (the latter
//!     by `consensus` \[5]\[6]\[7]). Offsets 396
//!     and 400 give the first and last track's control/ADR, number and
//!     two zeros. Offset 404 gives control/ADR and the area's lead-out FAD.
//!     Flycast uses the disc lead-out control even for the low area. Here
//!     the last track in the area supplies it (choice, \[5]\[8], U-5262).
//! 11. In the status reply the control byte is the first byte of subcode Q,
//!     with the control bits in the high half. The table of the document has
//!     the two halves the other way round. Follow the prose on p. 44 and
//!     the Q layout on p. 73, also used by Flycast \[4].
//! 12. The error of a packet can be read until the next packet, which clears
//!     it. Reading it is such a packet.
//! 13. Playing stops at the lead-out even if repeats are left. The end
//!     address itself is not played (choice).
//! 14. For set mode the text says that the interrupt reason shows a transfer
//!     to the host, the figure and the table say from it. The figure is
//!     followed (p. 17 and fig. 5.2 on p. 36). Flycast reports IO set for
//!     both PIO directions (\[4], divergence).
//! 15. The subcode reply for channel Q is 14 bytes long. The table of
//!     formats says 12, the layout and its length field 14.
//! 16. The document wants reserved packet bytes refused if they are not
//!     zero (appendix I, key/ASC/ASCQ `5/24/00`). They are ignored here
//!     (choice, U-5263).
//!
//! 17. **Disc check.** The opcode list omits `70` and `71`, though appendix I
//!     allows `2/04/01` while a check runs. Boot ROM 1.01d sends `70` with
//!     parameter `1F` or `9F` (no payload), then `71` with `1F` (PIO input).
//!     It reads up to 1024 bytes. In the first record, byte 1 is the length
//!     L. The ROM tests bit 4 of the byte at offset `L - 1`.
//!     A zero-filled record has no valid length and can fail on a later
//!     `GDCC_INIT` (`single-source`, observed ROM behaviour \[8]). Reading
//!     the high-density TOC alone establishes no such result.
//!
//!     Flycast returns a fixed 1012 bytes and selects pause for GD-ROM
//!     or CD-ROM XA, standby otherwise (`single-source` \[4]). MAME's notes
//!     suggest variable lengths, a forced recheck with bit 7 and different
//!     GD and MIL-CD results, but its handler also uses a fixed block
//!     (`single-source` \[6]). Here the first record is three bytes long,
//!     with result `1F` for GD or XA and zero otherwise. The remaining
//!     bytes are zero. The model preserves the current state on success
//!     and stops on rejection (\[8]). This synthetic reply describes the
//!     ROM-facing interface only (U-5260).
//! 18. The ROM checks for `Rev` or `rev`, a space and a digit in the mode
//!     version before inspecting the disc (`single-source` \[8]). Flycast's
//!     `SE`, `Rev 6.43`, `990408` are the selected texts. MAME uses
//!     `Rev 6.42`, `990316` (\[4]\[6], each `single-source`, U-5262).
//! 19. Request session (`15`, pp. 57–58) returns state, zero, a number
//!     and a 24-bit FAD. Session zero gives session count and final
//!     lead-out. A positive session gives first track and start FAD.
//!     For GD, use two sessions beginning at tracks 1 and 3 as in Flycast
//!     (`single-source` \[5]). MAME and `WashingtonDC` report one \[6]\[7].
//!     Density selection for `14` is independent of this count (U-5262).
//!
//! ### Drive timing
//!
//! **Official** \[2] §§2.1, 6.1, 8.2 (pp. 5–6, 26–30, 44–49, 64, 72).
//! Loading passes through busy to pause with media or no-disc without it.
//! While seeking, status reports the old FAD. Stop returns home, pause
//! holds position. Mode bytes 4–5 count idle seconds in pause, zero
//! disables standby. One CD-DA frame lasts 1/75 s, consistent with the
//! roughly 13.3 ms subcode update. At the optional 12× setting, 900
//! sectors/s is a nominal rate. The manual gives no radial speed curve.
//!
//! **Reference for GD-08** (`single-source`, Flycast \[4], plan D1/D12).
//! In strict mode a positioned seek completes the packet with DSC clear
//! and the mechanism seeking. After 20 ms it pauses and sets DSC. Stop
//! goes through busy to standby on the same delay. Without strict mode
//! those transitions are immediate. There is no separate spin-up timer
//! in the disc selection path or timed PIO sector delivery. With fast
//! loading off, DMA schedules up to 10,240 bytes per event. Above that
//! much remaining it budgets 1,800,000 bytes/s, then 25,000,000 bytes/s
//! for the final chunk. A short first delay can execute immediately.
//! These rates describe the emulator scheduler. `WashingtonDC` delays
//! PIO reads by 1/1024 s and limits blocks to 32 KiB (`single-source` \[7]).
//!
//! **Current model (GD-08)** \[8]. [`timing`] supplies deterministic integer
//! durations used by [`GdRom::wait_duration_ns`], [`GdRom::motion_duration_ns`]
//! and `top-machine-dc`:
//!
//! - Electronics waits: 1 ms for reset, 10 µs for command, PIO inter-block and
//!   final status handoffs, and 100 µs for packet decode.
//! - Spin-up: 1,000 ms for a cold disc load (tray close / reset with TOC read)
//!   and 800 ms to restart the spindle from standby.
//! - Seek curve: zero seek cost for consecutive sector streaming (`from == to`
//!   in [`Wait::Sector`]); 100 µs for an explicit zero-distance seek command;
//!   for non-zero seeks, 80 ms head settle and rotational latency plus a
//!   square-root sled curve up to 220 ms over full stroke (`549,150` frames,
//!   ~207 ms at one-third stroke, within Sega's 250 ms official bound \[1]
//!   §4.1.1), plus 150 ms when crossing the GD-ROM single-/high-density
//!   boundary (`45,150` FAD).
//! - Read rate: 4× (300 sectors/s) in single-density areas (all CD media and
//!   below `45,150` FAD on GD-ROM), and 6×–12× CAV (450–900 sectors/s, growing
//!   with spiral radius) across the GD-ROM high-density area (`45,150`..=
//!   `549,300` FAD), capped by the `SetMode` (`0x12`) speed setting when set.
//! - G1 DMA pacing: 32-byte burst durations from 15.36 µs (SWDMA mode 0,
//!   2.1 MB/s) down to 1.92 µs (MWDMA mode 2, 16.6 MB/s default) per the
//!   `SetFeatures` (`0xEF`) transfer mode.
//! - Cancellation: opening the lid clears any active [`Motion`] and shortens
//!   an invalidated in-flight [`Wait::Sector`] to 10 µs so `Sense::NO_DISC` is
//!   reported promptly; ATA soft reset and `NOP` abort active waits.
//!
//! Hardware measurements for the seek curve, spin-up, density switch and
//! phase handoff delays remain `unknown` (U-5261).
//!
//! A useful trace distinguishes the two completions. Request two
//! 2048-byte sectors by DMA and fetch them in two 2048-byte transfers.
//! Expect a G1 end after each and drive completion only after both.
//! Compare with a PIO read of the same sectors, recording each announced
//! count and reason through final `03` (derived from \[2]\[4]).
//!
//! ## Known unknowns
//!
//! - U-5260: hardware reply length, contents and disc-check flags.
//! - U-5261: spin-up, seek and read timing, and the delays between the
//!   phases of a command.
//! - U-5262: drive identities, GD sessions, lead-out and reply edge cases.
//! - U-5263: which packets report a unit attention, and the sense code of
//!   some refused requests.
//! - U-5264: PIO block boundaries and Byte Count during a block.
//! - U-5265: padding of Mode 2 reads with expected type 3.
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
//! 4. [Flycast](https://github.com/flyinghead/flycast/tree/b515623c6a88a10b76417891119cbe5c02faee23/core/hw/gdrom/),
//!    `gdromv3.cpp:190-305,324-359,420-474,686-709,737-909,966-1012,1049-1090,1215-1336,1369-1378`
//!    (phases, disc changes, packets, timing and mode), `gdrom_response.cpp:19-51`
//!    (size only, 506 words).
//! 5. [Flycast disc layout](https://github.com/flyinghead/flycast/tree/b515623c6a88a10b76417891119cbe5c02faee23/core/imgread/),
//!    `common.cpp:192-207,219-259`, `common.h:130-151,173-197` (TOC and sessions).
//! 6. [MAME](https://github.com/mamedev/mame/blob/d9c2ae35527f15aa2ed5a93edc0d92a0a6871ace/src/devices/bus/ata/gdrom.cpp),
//!    `gdrom.cpp:46-74,456-466,737-742` (check notes and behaviour),
//!    `gdrom.cpp:161-170,191-255,546-633,792-837` (mode, TOC, session, identity).
//! 7. [WashingtonDC](https://github.com/washingtondc-emu/washingtondc/tree/3ec558bef53215c4bf346fff4b564b7f75e0618e/src/libwashdc/),
//!    `hw/gdrom/gdrom.c:110,162-192,692-703,1022-1062,1349-1366`,
//!    `mount.c:159-180`, `gdi.c:348-409,503-515`, `chd.c:321-387` (PIO, TOC, sessions).
//! 8. [TopEmu observations and model](https://github.com/Tower-of-Power/topemu/tree/4abcb504e3c5947b8471f7bdd821aad1915a5374),
//!    `docs/unknowns/U-5260-dc-gdrom-disc-check-packets.md:15`,
//!    `crates/top-dc/src/firmware.rs:37-41` (1.01d identity),
//!    `crates/top-gdrom/src/lib.rs:105-108`, `crates/top-gdrom/src/command.rs:142-159`,
//!    `crates/top-gdrom/src/reply.rs:94-137`, `crates/top-gdrom/src/sector.rs:22-25,65-74`,
//!    `crates/top-gdrom/src/drive.rs:314-325,392-435,575-631,757-769`,
//!    `crates/top-gdrom/src/timing.rs` (GD-08 timing model),
//!    `crates/top-gdrom/tests/drive.rs:669-688`,
//!    `crates/top-holly/src/sb.rs:156,181`, `crates/top-machine-dc/src/schedule.rs`,
//!    `crates/top-time/src/dc.rs:37,114`.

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
pub mod timing;

pub use drive::{DriveState, GdRom, Motion, Submission, Wait};
pub use modes::Identity;
pub use packet::{PACKET_LEN, PacketCommand};
pub use regs::{AtaCommand, DiscFormat, DriveStatus, GdRomState, Register};
pub use sense::Sense;
pub use top_disc::{FAD_OFFSET, HIGH_DENSITY_START_FAD};

/// Length in bytes of a table of contents reply (quirk 10).
pub const TOC_REPLY_LEN: usize = 408;
/// Length in bytes of the identify device reply.
pub const IDENTIFY_LEN: usize = 80;
