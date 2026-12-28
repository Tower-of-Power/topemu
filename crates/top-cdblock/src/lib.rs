// SPDX-License-Identifier: MPL-2.0
//! # Sega Saturn CD block, host interface
//!
//! ## Used in
//!
//! Sega Saturn, all console models.
//!
//! ## Overview
//!
//! The CD block is a subsystem with its own processor (an SH-1 with mask
//! ROM firmware), a double-speed drive, an interface chip towards the
//! A-bus and buffer RAM for 200 sectors. The main processors never see the
//! drive: they write commands into four 16-bit registers, read the answer
//! from the same registers and move sector data through a transfer
//! register. Official \[1] pp. 22 and 23.
//!
//! This crate models the host interface and the drive commands used to
//! boot a CD-ROM (plan decision D7). It contains no firmware and does
//! not execute any. A low-level block can replace it behind the same
//! registers.
//!
//! ## Register / port map
//!
//! Offsets from `0589_0000h` (inside A-bus CS2); 16-bit registers. Official
//! \[1] pp. 27 to 29 for the registers and bits and pp. 59 and 60 for the
//! response; it does not print the addresses or name the command registers,
//! which are a reading of \[6].
//!
//! ```text
//! 00 DATATRNS  data transfer
//! 08 HIRQ      interrupt factors; a bit is cleared by writing 0 to it
//! 0C HIRQMASK  interrupt factor mask
//! 18 CR1       command / response word 1 (command code in the high byte)
//! 1C CR2       command / response word 2
//! 20 CR3       command / response word 3
//! 24 CR4       command / response word 4
//! 28 MPEGRGB   MPEG picture data (Video CD card only)
//!
//! HIRQ  0001 CMOK  ready for a command     0002 DRDY  data transfer ready
//!       0004 CSCT  one sector read         0008 BFUL  buffer full
//!       0010 PEND  play ended              0020 DCHG  disc changed
//!       0040 ESEL  selector settings done  0080 EHST  host I/O done
//!       0100 ECPY  copy or move done       0200 EFLS  file system done
//!       0400 SCDQ  subcode Q updated       0800 MPED  MPEG ended
//!       1000 MPCM  MPEG command done       2000 MPST  MPEG status
//!
//! Standard response (and the periodic report):
//! CR1  high byte status, low byte flags (high nibble) and repeat count
//! CR2  high byte control / ADR, low byte track number
//! CR3  high byte index, low byte frame address bits 23..16
//! CR4  frame address bits 15..0
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Command handshake.** Software waits for CMOK, clears it, writes CR1
//!    to CR4 and waits for CMOK again; the answer is then in CR1 to CR4. The
//!    command starts when the last register is written. Official \[1]
//!    pp. 28 and 29 for the handshake; that the write of CR4 is the trigger is community
//!    level \[3], and that it must be a word write a reading of \[6].
//! 2. **Periodic report.** Without a command the block writes its standard
//!    status into the registers at intervals, with the "periodic" flag set,
//!    and raises SCDQ. The interval is 13.3 ms while a disc plays at standard
//!    speed, 6.7 ms at double speed and at most 16.7 ms otherwise. Nothing is
//!    written from the moment a command is given until its answer has been
//!    read. Official \[5]. A read of CR4 counts as the read of the answer.
//!    Reading of \[6].
//! 3. **Frame address.** Positions are frame addresses: the logical block
//!    number plus 150. Official \[1] p. 24.
//! 4. **Selector.** 24 filters and 24 buffer partitions. The drive output is
//!    connected to one filter; each filter tests a sector (frame address
//!    range, and for form sectors the file number, channel, submode and
//!    coding information) and passes it to its partition or to the filter
//!    connected to its false output. The pool holds 200 sectors in total.
//!    Official \[1] pp. 23 and 42 to 44.
//! 5. **Reset contents.** After reset CR1 to CR4 hold the characters of
//!    "CDBLOCK", one zero byte first. Community level \[3]. With that
//!    signature the host sees HIRQ = `0BE1h` and HIRQMASK = 0. This includes
//!    the end factors a host checks before the first operation of each
//!    group (official \[1] p. 30, table 3.2). The reset values agree in
//!    two independent references \[6]\[7]. They describe the ready block,
//!    without modelling the startup delay (U-4860).
//! 6. **Timing.** Seek time, the delay before the first sector and the
//!    command durations are not in \[1]. For the commands below use
//!    84 ticks of an 11,289,600 Hz model clock after the worker is free
//!    (single source, \[6]). This is not the SH-1 clock. We dispatch on the
//!    CR4 word write and sample all four words together. Further writes
//!    update the host registers but cannot replace the dispatched command
//!    or queue a second one. The dispatch point is a choice under U-4860.
//! 7. **Authentication.** A disc is accepted as a Saturn disc after the
//!    authentication command has verified a physical feature of the disc
//!    that an image does not carry; the command model answers from the
//!    disc's system area instead. Community level \[2]; plan ticket CDB-11.
//!
//! 8. **Interrupt factors.** Every answer raises CMOK, also a refusal. No
//!    command clears a factor; only the host does, by writing 0. The mask
//!    changes the line to the SCU and not the factors. Official \[1] p. 28
//!    for the registers; the rest is a reading of \[6].
//!
//! 9. **Read-only queries.** Get Status (00h) gives the standard response
//!    without the periodic flag. Get Hardware Info (01h) gives the drive
//!    status in CR1 high, zero in CR1 low, then 0002h, 0000h and 0600h.
//!    Both raise only CMOK. Official \[1] pp. 28–32, 59–60 and 73–76 for
//!    the handshake and status format. Codes and hardware words are
//!    single-source \[6], including the choice before initialization (U-4864).
//!
//! 10. **Abort File (75h).** This answers with the standard report. It
//!     stops file access and requests pause without resetting the selector
//!     or releasing buffered sectors. EFLS follows even for an idle worker.
//!     Official \[1] pp. 30, 53 and §8.6 for the effects. Single-source
//!     \[6] for the code, answer, idle case and worker timing. The worker
//!     latches EFLS 60 model ticks after the answer and occupies the next
//!     60 ticks before processing another request (U-4860). An empty drive stays empty.
//! 11. **Invalid position.** OPEN, NODISC and ERROR report all ones in
//!     every byte after the status byte, including flags and repeat count.
//!     This applies to standard responses and periodic reports, without
//!     erasing the retained position. Official \[1] pp. 60–61.
//!
//! 12. **Idle End Data Transfer (06h).** Without an active transfer the
//!     word count reports an error (official \[1] p. 81). The count is
//!     `FFFFFFh` after the status byte, CR3 and CR4 are zero and there is
//!     no EHST (single-source \[6]).
//!
//! 13. **Get Copy Error (67h).** The initial result is success (official
//!     \[1] p. 98). Before any copy or move, only the status byte is
//!     nonzero on an empty drive (single-source \[6]). Copy and move
//!     operations remain for CDB-08.
//!
//! 14. **Reset Selector (48h).** The low byte of CR1 selects the parts
//!     to reset. Zero clears one partition (CR3 high, 0 to 23) by the
//!     answer. Other values ignore CR3. Bits 2 through 7 select all
//!     partition data, partition outputs, filter conditions, filter inputs,
//!     true outputs and false outputs respectively. No partition output
//!     device is connected yet. Resetting inputs disconnects both drive
//!     and false-output feeds. Resetting true outputs restores one-to-one
//!     routing. Official \[1] pp. 30, 88, 91 for the groups and defaults,
//!     consensus \[6]\[7] for the register fields and routes.
//!     The standard answer precedes ESEL by 150 model ticks for a single
//!     partition, 400 for any of bits 2, 3, 5 or 7, otherwise 300. Apply
//!     grouped changes at ESEL. An invalid single partition gets REJECT
//!     without ESEL. Single-source (Mednafen) \[6]. Ymir \[7] raises ESEL
//!     with the answer even on rejection. See U-4860 for overlaps.
//!
//! 15. **Set Sector Length (60h).** CR1 low selects the get length and
//!     CR2 high the put length. Codes 0 to 3 select user data (default),
//!     2336, 2340 and 2352 bytes. User data is 2048 bytes except for
//!     2324-byte Mode 2 Form 2 reads. `FFh` leaves a direction untouched.
//!     The standard answer and ESEL arrive together. Official \[1] pp. 30,
//!     95 for the settings, consensus \[6]\[7] for the encoding and timing
//!     relative to CMOK. Other codes reject the entire command without
//!     ESEL (single-source \[6], whereas \[7] ignores each invalid byte).
//!
//! 16. **Mounted CD-ROM.** In the ready state a mounted disc is paused
//!     at track 1, index 1. Session 0 reports the session count and lead-out,
//!     session 1 the first track at relative zero. The TOC has 99 control/ADR
//!     and absolute frame entries (unused slots all ones), followed by A0,
//!     A1 and A2. A0 includes the disc type. Read its 204 big-endian words
//!     after DRDY, 128 clocks after the answer. End Transfer reports a word
//!     count without EHST for the TOC. Single-source \[6], U-4860.
//! 17. **Disc type.** E0 uses the selected filter to read FAD 150 internally.
//!     The drive reports busy with invalid position during the check. E1
//!     reports 0 before it, 1 for audio, 2 for other data and 4 for the
//!     Saturn hardware ID. The BIOS independently checks the boot code.
//!     Single-source \[6], U-4863. This models images without a physical ring.
//! 18. **FAD play.** At double speed allow 256000 clocks for startup,
//!     12 sector periods to acquire Q and two for staging and delivery.
//!     Add 26 clocks per forward frame or 28 per backward frame and one
//!     period for a backward seek or at least 150 frames forward. After
//!     delivery advance FAD, latch CSCT even on discard, and pause with
//!     PEND at the exclusive end. Only a data track feeds the selector.
//!     The next report follows delivery by 17,712 clocks (U-4861).
//!     Official \[1] pp. 28, 38 and \[5] for
//!     visibility, single-source \[6] for timing (U-4860, U-4862).
//! 19. **Host read.** CR3 high selects a partition. CR2 and CR4 specify
//!     offset and count, with FFFF selecting the last sector and all
//!     remaining sectors respectively. Get and Delete unlinks on acceptance
//!     and releases space on End Transfer. DRDY follows Get by 460 clocks,
//!     EHST follows End by 130 or Delete by 485. Device connection changes
//!     signal ESEL after 96. Official \[1] pp. 87–96 and single-source \[6]
//!     for encodings and delays. Immutable sectors need only their
//!     FAD in the buffer until the block can also accept host writes.
//!     Count the five prefetched words in a short sector transfer, limited
//!     by the remaining data. Mode 2 user data starts after both copies
//!     of the subheader. Its first copy selects the form. Single-source \[6].
//!
//! 20. **Root directory.** Change Directory with file ID `FFFFFFh`
//!     borrows the CR3 filter to scan volume descriptors from FAD 166.
//!     The primary descriptor's record at byte 156 gives the root extent.
//!     The model scans the extent on the disc, sets the
//!     filter range, clears the partition and notifies the host by EFLS.
//!     Scope counts entries after self and parent.
//!     Official \[1] pp. 51–53, 98–100, ECMA-119 §§8.4, 9.1. Register
//!     fields and use of the selector are single-source \[6].
//!
//! 21. **Initialize.** Plain initialization cancels play, answers BUSY
//!     and raises no extra completion factor. Software reset additionally
//!     resets the selector and transfer state and raises the end factors
//!     8192 clocks after the answer. Single-source \[6], U-4860.
//!
//! 22. **FAD filter.** Mode bit 6 requires a sector at or after the
//!     start and before start plus range. Mode bit 7 resets conditions,
//!     keeping the connections. A failed test uses the false output,
//!     bounded to 24 visits. Set Range and Set Mode complete with ESEL
//!     after 96 clocks. Official \[1] pp. 42–44 and single-source \[6].
//!
//! 23. **Directory records.** Get File Info and Read File operate on
//!     root records in directory order. The cursor identifies immutable
//!     records, so a save needs only the requested range and word offset.
//!     See the file command specification in `files`. A file read uses
//!     the pickup and selector, with EFLS at the end of its extent.
//!
//! ## Known unknowns
//!
//! - U-4860: seek and command timing.
//! - U-4861: the exact period of the report outside play, and at which point
//!   of a sector it comes during play.
//! - U-4862: buffer visibility and restart.
//! - U-4863: authentication result and duration.
//! - U-4864: hardware information before initialization.
//!
//! ## References
//!
//! 1. Sega, *System Library User's Guide*, document ST-162-062094, part 3,
//!    *CD Communication Interface User's Manual*: registers, status, selector
//!    and functions.
//! 2. J. Laird-Wah, public talk and write-ups on the Saturn CD block and
//!    its disc authentication.
//! 3. Community hardware notes on the CD block registers (the "CDBLOCK"
//!    reset text, the trigger register); to be pinned to a URL in R-01.
//! 4. Tower of Power, `docs/research/saturn/README.md` §8.
//! 5. Sega, *Saturn Technical Bulletins*, CD Communication Interface Update of
//!    June 2, 1995, correction to page 31, "Periodic response".
//! 6. Mednafen 1.32.1, libretro-mirrors/mednafen-git at
//!    `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`, `src/ss/cdb.cpp:1680–1695`
//!    (status), `src/ss/cdb.cpp:1070–1078,1238–1253,2568–2575,3910–3916`
//!    (file abort and completion), `src/ss/cdb.cpp:1861–1885` (answer),
//!    `src/ss/cdb.cpp:3673–3677` (copy result), `src/ss/cdb.cpp:2584–2619`
//!    (dispatch and queries), `src/ss/cdb.cpp:4149–4158,4213–4223` (register
//!    access), `src/ss/cdb.cpp:2733–2782` (transfer end),
//!    `src/ss/cdb.cpp:3195–3243,3925–3975` (selector reset),
//!    `src/ss/cdb.cpp:154–161,1438–1439,3443–3465` (sector lengths),
//!    `src/ss/cdb.cpp:1633–1634,4054–4059` (reset factors and mask),
//!    `src/ss/cdb.cpp:1781–1844,2622–2688` (TOC, sessions),
//!    `src/ss/cdb.cpp:1085–1116,2935–3010` (authentication and routing),
//!    `src/ss/cdb.cpp:1887–2012,2185–2468,2785–2859` (drive),
//!    `src/ss/cdb.cpp:1330–1425,3248–3273,3467–3555,4106–4123` (data),
//!    `src/ss/cdb.cpp:1033–1059,1119–1253,3681–3803` (directory),
//!    `src/ss/cdb.cpp:1436–1467,2692–2721,3977–3992` (initialize),
//!    `src/ss/cdb.cpp:1697–1778,3012–3032,3103–3123` (filters),
//!    `src/ss/smpc.cpp:700–702` (time unit).
//! 7. Ymir, ymir-emu/Ymir at `e12c8689a1fb8d85d679315abc815a6add9fd310`,
//!    `libs/ymir-core/src/ymir/hw/cdblock/cdblock.cpp:130–134` (hard reset),
//!    `libs/ymir-core/src/ymir/hw/cdblock/cdblock.cpp:2597–2668` (selector),
//!    `libs/ymir-core/src/ymir/hw/cdblock/cdblock.cpp:2886–2917` (lengths).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod drive;
mod files;
mod media;
pub mod report;
pub mod selector;

use top_state::{MemBlock, StateError, Stateful, file, pod_struct};

/// Number of filters.
pub const FILTERS: usize = 24;
/// Number of buffer partitions.
pub const PARTITIONS: usize = 24;
/// Sectors in the buffer pool.
pub const BLOCKS: usize = 200;
/// Bytes of a raw sector.
pub const SECTOR_BYTES: usize = 2352;
/// Frame address of logical block 0.
pub const FAD_OFFSET: u32 = 150;
/// "No connection" value of the connection fields.
pub const DISCONNECTED: u8 = 0xFF;

/// Register offsets from `0589_0000h`.
pub mod reg {
    pub const DATATRNS: u32 = 0x00;
    pub const HIRQ: u32 = 0x08;
    pub const HIRQMASK: u32 = 0x0C;
    pub const CR1: u32 = 0x18;
    pub const CR2: u32 = 0x1C;
    pub const CR3: u32 = 0x20;
    pub const CR4: u32 = 0x24;
    pub const MPEGRGB: u32 = 0x28;
}

/// HIRQ bits.
pub mod hirq {
    pub const CMOK: u16 = 0x0001;
    pub const DRDY: u16 = 0x0002;
    pub const CSCT: u16 = 0x0004;
    pub const BFUL: u16 = 0x0008;
    pub const PEND: u16 = 0x0010;
    pub const DCHG: u16 = 0x0020;
    pub const ESEL: u16 = 0x0040;
    pub const EHST: u16 = 0x0080;
    pub const ECPY: u16 = 0x0100;
    pub const EFLS: u16 = 0x0200;
    pub const SCDQ: u16 = 0x0400;
    pub const MPED: u16 = 0x0800;
    pub const MPCM: u16 = 0x1000;
    pub const MPST: u16 = 0x2000;
    /// Latched with the reset signature, before host acknowledgement.
    pub const RESET: u16 = CMOK | DCHG | ESEL | EHST | ECPY | EFLS | MPED;
    /// Every bit that exists.
    pub const ALL: u16 = 0x3FFF;
}

/// Drive status codes, the high byte of CR1 in a standard response.
/// Official \[1] p. 59.
pub mod status {
    pub const BUSY: u8 = 0x00;
    pub const PAUSE: u8 = 0x01;
    pub const STANDBY: u8 = 0x02;
    pub const PLAY: u8 = 0x03;
    pub const SEEK: u8 = 0x04;
    pub const SCAN: u8 = 0x05;
    pub const OPEN: u8 = 0x06;
    pub const NO_DISC: u8 = 0x07;
    pub const RETRY: u8 = 0x08;
    pub const ERROR: u8 = 0x09;
    pub const FATAL: u8 = 0x0A;
    /// Flag: this is a periodic report, not a command response.
    pub const PERIODIC: u8 = 0x20;
    /// Flag: a data transfer is requested.
    pub const TRANSFER: u8 = 0x40;
    /// Flag: waiting.
    pub const WAIT: u8 = 0x80;
    /// The command was rejected.
    pub const REJECT: u8 = 0xFF;
}

/// Command codes, the high byte of CR1. The functions are official, \[1]
/// pp. 74 and 75, except the two for authentication; the codes are a reading
/// of \[6].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Command {
    GetStatus = 0x00,
    GetHardwareInfo = 0x01,
    GetToc = 0x02,
    GetSessionInfo = 0x03,
    InitializeSystem = 0x04,
    OpenTray = 0x05,
    EndDataTransfer = 0x06,
    Play = 0x10,
    Seek = 0x11,
    Scan = 0x12,
    GetSubcode = 0x20,
    SetDeviceConnection = 0x30,
    GetDeviceConnection = 0x31,
    GetLastBufferDestination = 0x32,
    SetFilterRange = 0x40,
    GetFilterRange = 0x41,
    SetFilterSubheader = 0x42,
    GetFilterSubheader = 0x43,
    SetFilterMode = 0x44,
    GetFilterMode = 0x45,
    SetFilterConnection = 0x46,
    GetFilterConnection = 0x47,
    ResetSelector = 0x48,
    GetBufferSize = 0x50,
    GetSectorNumber = 0x51,
    CalculateActualSize = 0x52,
    GetActualSize = 0x53,
    GetSectorInfo = 0x54,
    ExecuteFadSearch = 0x55,
    GetFadSearchResults = 0x56,
    SetSectorLength = 0x60,
    GetSectorData = 0x61,
    DeleteSectorData = 0x62,
    GetThenDeleteSectorData = 0x63,
    PutSectorData = 0x64,
    CopySectorData = 0x65,
    MoveSectorData = 0x66,
    GetCopyError = 0x67,
    ChangeDirectory = 0x70,
    ReadDirectory = 0x71,
    GetFileSystemScope = 0x72,
    GetFileInfo = 0x73,
    ReadFile = 0x74,
    AbortFile = 0x75,
    Authenticate = 0xE0,
    IsAuthenticated = 0xE1,
}

impl Command {
    /// Every command of the base block, in code order. The MPEG commands
    /// (`90h` to `AFh`) belong to the Video CD card and are out of scope.
    pub const ALL: [Self; 46] = [
        Self::GetStatus,
        Self::GetHardwareInfo,
        Self::GetToc,
        Self::GetSessionInfo,
        Self::InitializeSystem,
        Self::OpenTray,
        Self::EndDataTransfer,
        Self::Play,
        Self::Seek,
        Self::Scan,
        Self::GetSubcode,
        Self::SetDeviceConnection,
        Self::GetDeviceConnection,
        Self::GetLastBufferDestination,
        Self::SetFilterRange,
        Self::GetFilterRange,
        Self::SetFilterSubheader,
        Self::GetFilterSubheader,
        Self::SetFilterMode,
        Self::GetFilterMode,
        Self::SetFilterConnection,
        Self::GetFilterConnection,
        Self::ResetSelector,
        Self::GetBufferSize,
        Self::GetSectorNumber,
        Self::CalculateActualSize,
        Self::GetActualSize,
        Self::GetSectorInfo,
        Self::ExecuteFadSearch,
        Self::GetFadSearchResults,
        Self::SetSectorLength,
        Self::GetSectorData,
        Self::DeleteSectorData,
        Self::GetThenDeleteSectorData,
        Self::PutSectorData,
        Self::CopySectorData,
        Self::MoveSectorData,
        Self::GetCopyError,
        Self::ChangeDirectory,
        Self::ReadDirectory,
        Self::GetFileSystemScope,
        Self::GetFileInfo,
        Self::ReadFile,
        Self::AbortFile,
        Self::Authenticate,
        Self::IsAuthenticated,
    ];

    /// The command with this code, or `None` for a code this model does not
    /// know.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|command| *command as u8 == code)
    }
}

/// One selector filter. Official \[1] p. 43 for the fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Filter {
    /// First frame address accepted.
    pub fad_start: u32,
    /// Number of frame addresses accepted.
    pub fad_range: u32,
    /// Which tests are active (the filter mode byte).
    pub mode: u8,
    pub file: u8,
    pub channel: u8,
    pub submode_mask: u8,
    pub coding_mask: u8,
    pub submode_value: u8,
    pub coding_value: u8,
    /// Buffer partition that receives accepted sectors.
    pub true_connection: u8,
    /// Filter that receives rejected sectors.
    pub false_connection: u8,
}

pod_struct!(Filter {
    1 => fad_start: u32,
    2 => fad_range: u32,
    3 => mode: u8,
    4 => file: u8,
    5 => channel: u8,
    6 => submode_mask: u8,
    7 => coding_mask: u8,
    8 => submode_value: u8,
    9 => coding_value: u8,
    10 => true_connection: u8,
    11 => false_connection: u8,
});

impl Filter {
    /// Filter `number` after a selector reset: no test, connected to the
    /// partition of the same number. Official \[1] p. 43.
    #[must_use]
    pub const fn reset(number: u8) -> Self {
        Self {
            fad_start: 0,
            fad_range: 0,
            mode: 0,
            file: 0,
            channel: 0,
            submode_mask: 0,
            coding_mask: 0,
            submode_value: 0,
            coding_value: 0,
            true_connection: number,
            false_connection: DISCONNECTED,
        }
    }
}

/// Host-visible registers and the selector and drive position.
#[allow(clippy::struct_excessive_bools, reason = "independent flags")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdBlockState {
    pub hirq: u16,
    pub hirq_mask: u16,
    /// CR1 to CR4 as the host reads them (the response).
    pub response: [u16; 4],
    /// CR1 to CR4 as the host wrote them (the command).
    pub command: [u16; 4],
    /// Drive status code, see [`status`].
    pub status: u8,
    /// Status flags (the high nibble of the low byte of CR1) and repeat
    /// count (the low nibble).
    pub flags_repeat: u8,
    pub control_adr: u8,
    pub track: u8,
    pub index: u8,
    /// Current frame address, 24 bits.
    pub fad: u32,
    /// Filter the drive output is connected to.
    pub device_connection: u8,
    pub filters: [Filter; FILTERS],
    /// Partition that holds each block of the pool, or [`DISCONNECTED`]
    /// when the block is free.
    pub block_partition: [u8; BLOCKS],
    /// Frame address of the sector in each block.
    pub block_fad: [u32; BLOCKS],
    /// The disc passed authentication.
    pub authenticated: bool,
    /// The host has written a command that has no answer yet.
    pub command_waits: bool,
    /// The host has read the last answer.
    pub response_read: bool,
    /// The drive plays at double speed.
    pub double_speed: bool,
    /// Clocks to the next periodic report, see [`report`].
    pub report_clock: u32,
    /// Snapshot at dispatch, independent of subsequent host writes.
    pub dispatch: report::Dispatch,
    /// File worker clocks remaining, including recovery after EFLS.
    pub abort_clock: u32,
    /// Acknowledged reset waiting for ESEL.
    pub selector_reset: selector::Reset,
    /// Get and put sector length codes, in that order (quirk 15).
    pub sector_lengths: [u8; 2],
    /// Transfer, pickup and directory state of the command model.
    pub drive: drive::Drive,
    /// First ID and number of records in a file information transfer.
    pub file_info: [u16; 2],
}

macro_rules! cd_versions {
    ($($id:literal => $name:ident: $ty:ty,)+) => {
        #[allow(clippy::struct_excessive_bools, reason = "independent flags")]
        #[derive(Clone, Copy)]
        struct CdBlockV2 {
            $($name: $ty,)+
        }
        pod_struct!(CdBlockV2 {
            $($id => $name: $ty,)+
        });
        #[allow(clippy::struct_excessive_bools, reason = "independent flags")]
        #[derive(Clone, Copy)]
        struct CdBlockV3 {
            $($name: $ty,)+
            dispatch: report::Dispatch,
        }
        pod_struct!(CdBlockV3 {
            $($id => $name: $ty,)+
            20 => dispatch: report::Dispatch; since(3),
        });
        #[allow(clippy::struct_excessive_bools, reason = "independent flags")]
        #[derive(Clone, Copy)]
        struct CdBlockV4 {
            $($name: $ty,)+
            dispatch: report::Dispatch,
            abort_clock: u32,
        }
        pod_struct!(CdBlockV4 {
            $($id => $name: $ty,)+
            20 => dispatch: report::Dispatch; since(3),
            21 => abort_clock: u32; since(4),
        });
        #[allow(clippy::struct_excessive_bools, reason = "independent flags")]
        #[derive(Clone, Copy)]
        struct CdBlockV5 {
            $($name: $ty,)+
            dispatch: report::Dispatch,
            abort_clock: u32,
            selector_reset: selector::Reset,
            sector_lengths: [u8; 2],
        }
        pod_struct!(CdBlockV5 {
            $($id => $name: $ty,)+
            20 => dispatch: report::Dispatch; since(3),
            21 => abort_clock: u32; since(4),
            22 => selector_reset: selector::Reset; since(5),
            23 => sector_lengths: [u8; 2]; since(5),
        });

        #[allow(clippy::struct_excessive_bools, reason = "independent flags")]
        #[derive(Clone, Copy)]
        struct CdBlockV6 {
            $($name: $ty,)+
            dispatch: report::Dispatch,
            abort_clock: u32,
            selector_reset: selector::Reset,
            sector_lengths: [u8; 2],
            drive: drive::Drive,
        }
        pod_struct!(CdBlockV6 {
            $($id => $name: $ty,)+
            20 => dispatch: report::Dispatch; since(3),
            21 => abort_clock: u32; since(4),
            22 => selector_reset: selector::Reset; since(5),
            23 => sector_lengths: [u8; 2]; since(5),
            24 => drive: drive::Drive; since(6),
        });

        pod_struct!(CdBlockState {
            $($id => $name: $ty,)+
            20 => dispatch: report::Dispatch; since(3),
            21 => abort_clock: u32; since(4),
            22 => selector_reset: selector::Reset; since(5),
            23 => sector_lengths: [u8; 2]; since(5),
            24 => drive: drive::Drive; since(6),
            25 => file_info: [u16; 2]; since(7),
        });

        fn migrate_v2(prior: file::Prior<'_>, out: &mut CdBlockV3) -> Result<(), file::Error> {
            let mut old = CdBlockV2 { $($name: out.$name,)+ };
            prior.decode(&file::Schema {
                tag: CdBlock::CHUNK, version: 2, previous: None,
            }, &mut old)?;
            // v2 saved the host words but had no clock for pending commands.
            *out = CdBlockV3 {
                $($name: old.$name,)+
                dispatch: if old.command_waits {
                    report::Dispatch::start(old.command)
                } else {
                    report::Dispatch::IDLE
                },
            };
            Ok(())
        }

        fn migrate_v3(prior: file::Prior<'_>, out: &mut CdBlockV4) -> Result<(), file::Error> {
            let mut old = CdBlockV3 { $($name: out.$name,)+ dispatch: out.dispatch };
            prior.decode(&file::Schema {
                tag: CdBlock::CHUNK, version: 3, previous: Some(migrate_v2),
            }, &mut old)?;
            *out = CdBlockV4 {
                $($name: old.$name,)+
                dispatch: old.dispatch.upgrade_v3(old.command_waits),
                abort_clock: 0,
            };
            Ok(())
        }

        fn migrate_v4(prior: file::Prior<'_>, out: &mut CdBlockV5) -> Result<(), file::Error> {
            let mut old = CdBlockV4 {
                $($name: out.$name,)+ dispatch: out.dispatch, abort_clock: out.abort_clock,
            };
            prior.decode(&file::Schema {
                tag: CdBlock::CHUNK, version: 4, previous: Some(migrate_v3),
            }, &mut old)?;
            // HIRQ may already have been acknowledged. Never synthesize reset
            // factors on restore, even if a host is waiting for one.
            *out = CdBlockV5 {
                $($name: old.$name,)+
                dispatch: old.dispatch.upgrade_v4(old.command_waits),
                abort_clock: old.abort_clock,
                selector_reset: selector::Reset::IDLE,
                sector_lengths: [0; 2],
            };
            Ok(())
        }
        fn migrate_v5(prior: file::Prior<'_>, out: &mut CdBlockV6) -> Result<(), file::Error> {
            let mut old = CdBlockV5 {
                $($name: out.$name,)+ dispatch: out.dispatch, abort_clock: out.abort_clock,
                selector_reset: out.selector_reset, sector_lengths: out.sector_lengths,
            };
            prior.decode(&file::Schema {
                tag: CdBlock::CHUNK, version: 5, previous: Some(migrate_v4),
            }, &mut old)?;
            *out = CdBlockV6 {
                $($name: old.$name,)+
                dispatch: old.dispatch.upgrade_pending(old.command_waits),
                abort_clock: old.abort_clock,
                selector_reset: old.selector_reset,
                sector_lengths: old.sector_lengths,
                drive: drive::Drive::IDLE,
            };
            Ok(())
        }
        fn migrate_v6(prior: file::Prior<'_>, out: &mut CdBlockState) -> Result<(), file::Error> {
            let mut old = CdBlockV6 {
                $($name: out.$name,)+ dispatch: out.dispatch, abort_clock: out.abort_clock,
                selector_reset: out.selector_reset, sector_lengths: out.sector_lengths,
                drive: out.drive,
            };
            prior.decode(&file::Schema {
                tag: CdBlock::CHUNK, version: 6, previous: Some(migrate_v5),
            }, &mut old)?;
            *out = CdBlockState {
                $($name: old.$name,)+
                dispatch: old.dispatch.upgrade_pending(old.command_waits),
                abort_clock: old.abort_clock,
                selector_reset: old.selector_reset,
                sector_lengths: old.sector_lengths,
                drive: old.drive,
                file_info: [0; 2],
            };
            Ok(())
        }
    };
}

cd_versions! {
    1 => hirq: u16,
    2 => hirq_mask: u16,
    3 => response: [u16; 4],
    4 => command: [u16; 4],
    5 => status: u8,
    6 => flags_repeat: u8,
    7 => control_adr: u8,
    8 => track: u8,
    9 => index: u8,
    10 => fad: u32,
    11 => device_connection: u8,
    12 => filters: [Filter; FILTERS],
    13 => block_partition: [u8; BLOCKS],
    14 => block_fad: [u32; BLOCKS],
    15 => authenticated: bool,
    16 => command_waits: bool,
    17 => response_read: bool,
    18 => double_speed: bool,
    19 => report_clock: u32,
}

/// CR1 to CR4 after reset: a zero byte, then "CDBLOCK" (quirk 5).
pub const RESET_RESPONSE: [u16; 4] = [0x0043, 0x4442, 0x4C4F, 0x434B];

impl CdBlockState {
    /// State after reset with no disc.
    #[must_use]
    pub const fn power_on() -> Self {
        let mut filters = [Filter::reset(0); FILTERS];
        let mut number: u8 = 0;
        while (number as usize) < FILTERS {
            filters[number as usize] = Filter::reset(number);
            number += 1;
        }
        Self {
            hirq: hirq::RESET,
            hirq_mask: 0,
            response: RESET_RESPONSE,
            command: [0; 4],
            status: status::NO_DISC,
            flags_repeat: 0,
            control_adr: 0,
            track: 0,
            index: 0,
            fad: FAD_OFFSET,
            device_connection: DISCONNECTED,
            filters,
            block_partition: [DISCONNECTED; BLOCKS],
            block_fad: [0; BLOCKS],
            authenticated: false,
            command_waits: false,
            response_read: false,
            double_speed: true,
            report_clock: report::PERIOD_IDLE,
            dispatch: report::Dispatch::IDLE,
            abort_clock: 0,
            selector_reset: selector::Reset::IDLE,
            sector_lengths: [0; 2],
            drive: drive::Drive::IDLE,
            file_info: [0; 2],
        }
    }

    /// The four words of a standard response for the current position.
    /// `extra_flags` adds [`status::PERIODIC`], [`status::TRANSFER`] or
    /// [`status::WAIT`].
    #[must_use]
    pub fn standard_response(&self, extra_flags: u8) -> [u16; 4] {
        if matches!(self.status, status::OPEN | status::NO_DISC | status::ERROR) {
            return [
                u16::from_be_bytes([self.status | extra_flags, 0xFF]),
                0xFFFF,
                0xFFFF,
                0xFFFF,
            ];
        }
        let fad = self.fad.to_be_bytes();
        [
            u16::from_be_bytes([self.status | extra_flags, self.flags_repeat]),
            u16::from_be_bytes([self.control_adr, self.track]),
            u16::from_be_bytes([self.index, fad[1]]),
            u16::from_be_bytes([fad[2], fad[3]]),
        ]
    }

    /// Free blocks in the pool.
    #[must_use]
    pub fn free_blocks(&self) -> usize {
        self.unlinked_blocks().saturating_sub(self.drive.reserved())
    }

    fn unlinked_blocks(&self) -> usize {
        self.block_partition
            .iter()
            .map(|&owner| usize::from(owner == DISCONNECTED))
            .sum()
    }
}

/// What a register write asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    None,
    /// The fourth command word was written. Reports the host code even
    /// if a previous command is still in flight.
    Command(Option<Command>),
    /// The interrupt line towards the SCU may have changed.
    Interrupt,
}

/// Board identity of the fitted CD block. Nothing varies yet; the drive
/// timing table joins it with the drive model (ticket CDB-02).
#[derive(Clone, Copy, Debug)]
pub struct Config;

/// The CD block as the host sees it.
#[derive(Clone)]
pub struct CdBlock {
    media: Option<top_disc::CdMedia>,
    cache: media::Cache,
    fault: Option<top_disc::MediaFault>,
    config: Config,
    state: CdBlockState,
}

impl core::fmt::Debug for CdBlock {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CdBlock")
            .field("config", &self.config)
            .field("state", &self.state)
            .field("disc_present", &self.media.is_some())
            .finish_non_exhaustive()
    }
}

impl CdBlock {
    /// File layout and migration for the host interface.
    pub const SCHEMA: file::Schema<CdBlockState> = file::Schema {
        tag: Self::CHUNK,
        version: Self::VERSION,
        previous: Some(migrate_v6),
    };

    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            media: None,
            cache: media::Cache::new(),
            fault: None,
            state: CdBlockState::power_on(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &CdBlockState {
        &self.state
    }

    /// The interrupt line towards the SCU (an A-bus external interrupt).
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.state.hirq & self.state.hirq_mask != 0
    }

    /// Word read of the register at `offset`. An idle transfer port or
    /// unmapped offset leaves the bus undriven (U-4801). A
    /// read of CR4 lets the periodic report go on.
    pub fn read(&mut self, offset: u32) -> Option<u16> {
        self.state.response_read |= offset == reg::CR4;
        if offset != reg::DATATRNS {
            return self.peek(offset);
        }
        match self.data_word() {
            Ok(Some(word)) => {
                self.state.drive.consume();
                Some(word)
            }
            Ok(None) => None,
            Err(error) => {
                self.fault.get_or_insert(error);
                None
            }
        }
    }

    /// The first failed provider access since the last machine cut.
    pub fn take_media_fault(&mut self) -> Option<top_disc::MediaFault> {
        self.fault.take()
    }

    /// What [`CdBlock::read`] gives, without its effect.
    #[must_use]
    pub fn peek(&self, offset: u32) -> Option<u16> {
        let s = &self.state;
        match offset {
            reg::DATATRNS => self.peek_data_word(0),
            reg::HIRQ => Some(s.hirq),
            reg::HIRQMASK => Some(s.hirq_mask),
            reg::CR1 => Some(s.response[0]),
            reg::CR2 => Some(s.response[1]),
            reg::CR3 => Some(s.response[2]),
            reg::CR4 => Some(s.response[3]),
            _ => None,
        }
    }

    /// Word write of the register at `offset`.
    pub fn write(&mut self, offset: u32, value: u16) -> Effect {
        self.write_lanes(offset, value, 0xFFFF)
    }

    /// Write the bits `lanes` of the register at `offset`: `FFFFh` for a
    /// word, `FF00h` or `00FFh` for the byte at the even or the odd address.
    /// Only a word written to CR4 runs a command.
    pub fn write_lanes(&mut self, offset: u32, value: u16, lanes: u16) -> Effect {
        let s = &mut self.state;
        let merge = |old: u16| old & !lanes | value & lanes;
        let word = match offset {
            reg::HIRQ => {
                // Writing 0 clears a factor; writing 1 keeps it.
                s.hirq &= value | !lanes;
                return Effect::Interrupt;
            }
            reg::HIRQMASK => {
                s.hirq_mask = merge(s.hirq_mask) & hirq::ALL;
                return Effect::Interrupt;
            }
            reg::CR1 => 0,
            reg::CR2 => 1,
            reg::CR3 => 2,
            reg::CR4 => 3,
            _ => return Effect::None,
        };
        s.command[word] = merge(s.command[word]);
        if word != 3 || lanes != 0xFFFF {
            return Effect::None;
        }
        if !s.command_waits {
            s.command_waits = true;
            s.dispatch = report::Dispatch::start(s.command);
        }
        Effect::Command(Command::from_code(s.command[0].to_be_bytes()[0]))
    }
}

impl Stateful for CdBlock {
    type Scalars = CdBlockState;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SACD";
    const VERSION: u16 = 7;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.cache.clear();
        self.fault = None;
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, _: &Self::Config) -> Result<(), StateError> {
        let connection_fits = |connection: u8, limit: usize| {
            connection == DISCONNECTED || usize::from(connection) < limit
        };
        let filters_fit = st.filters.iter().all(|filter| {
            connection_fits(filter.true_connection, PARTITIONS)
                && connection_fits(filter.false_connection, FILTERS)
        });
        let blocks_fit = st
            .block_partition
            .iter()
            .all(|partition| connection_fits(*partition, PARTITIONS));
        if filters_fit
            && blocks_fit
            && connection_fits(st.device_connection, FILTERS)
            && st.hirq & !hirq::ALL == 0
            && st.hirq_mask & !hirq::ALL == 0
            && st.sector_lengths.iter().all(|&code| code <= 3)
            && st.drive.valid(st.authenticated, st.file_info)
            && st.drive.reserved() <= st.unlinked_blocks()
            && st.valid_command()
            && st.fad <= 0x00FF_FFFF
            && (1..=report::PERIOD_IDLE).contains(&st.report_clock)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

#[cfg(test)]
mod tests;
