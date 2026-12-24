// SPDX-License-Identifier: MPL-2.0
//! CD-ROM controller of the first `PlayStation`: the four register
//! addresses, the sub-CPU with its commands, and the drive.
//!
//! # Used in
//!
//! - The first Sony `PlayStation`, every console model.
//!
//! # Overview
//!
//! The CD-ROM subsystem is a decoder chip and a small sub-CPU that runs
//! the drive. The main CPU sees four byte-wide addresses. The low two
//! bits of the first address select one of four register banks for the
//! other three. Software writes parameter bytes, then a command number,
//! and waits for an interrupt; the response bytes are then read from the
//! result queue. Sector data is read through a separate data register or
//! by DMA \[1].
//!
//! [`Cdc`] is the register side: the banks, the status byte,
//! both queues, the interrupt flags and mask, the request register and
//! the four volume registers. It hands a written command to its owner
//! ([`Cdc::take_command`]) and accepts a response ([`Cdc::respond`]).
//! [`Controller`] is the sub-CPU with the drive: it runs the commands, moves
//! the head and handles each sector that passes under it. [`SectorMemory`]
//! holds the sectors on their way to the host. The disc belongs to the
//! owner, who hands over each frame when the head gets to it.
//!
//! Evidence labels: `doc (psx-spx)` is the community hardware
//! specification \[1]. Every statement below carries that label unless it
//! says `open`, `choice` or `single-source (Mednafen)`, which is the
//! reference emulator \[2].
//!
//! # Register / port map
//!
//! Addresses `0x1f80_1800` to `0x1f80_1803`. "Bank" is the value of bits
//! 1..0 of the first address.
//!
//! | Address | Read, banks 0 and 2 | Read, banks 1 and 3 |
//! |---|---|---|
//! | +0 | HSTS, status | HSTS |
//! | +1 | RESULT, result queue | RESULT |
//! | +2 | RDDATA, sector data | RDDATA |
//! | +3 | HINTMSK, interrupt mask | HINTSTS, interrupt flags |
//!
//! | Address | Write, bank 0 | Write, bank 1 | Write, bank 2 | Write, bank 3 |
//! |---|---|---|---|---|
//! | +0 | ADDRESS, bank | ADDRESS | ADDRESS | ADDRESS |
//! | +1 | COMMAND | WRDATA | CI | ATV2, right to right |
//! | +2 | PARAMETER | HINTMSK | ATV0, left to left | ATV3, right to left |
//! | +3 | HCHPCTL, request | HCLRCTL, clear | ATV1, left to right | ADPCTL |
//!
//! Status (`doc (psx-spx)`):
//!
//! | Bits | Name | Meaning |
//! |---|---|---|
//! | 1..0 | RA | Register bank, readable and writable |
//! | 2 | ADPBUSY | Compressed audio is playing |
//! | 3 | PRMEMPT | Parameter queue empty |
//! | 4 | PRMWRDY | Parameter queue not full |
//! | 5 | RSLRRDY | Result queue not empty |
//! | 6 | DRQSTS | Sector data transfer pending |
//! | 7 | BUSYSTS | The sub-CPU is taking a command |
//!
//! Request, HCHPCTL (`doc (psx-spx)`): bit 5 SMEN, bit 6 BFWR, bit 7
//! BFRD; bits 4..0 are written as zero.
//!
//! Interrupt flags, mask and clear: bits 2..0 hold the
//! response type, bit 3 BFEMPT, bit 4 BFWRDY. The upper three bits of the
//! flags read as ones. In the clear register a one clears the matching
//! flag; bit 5 is SMADPCLR, bit 6 CLRPRM empties the parameter queue and
//! bit 7 is CHPRST.
//!
//! ADPCTL: bit 0 mutes compressed audio, bit 5 applies
//! the four volume registers.
//!
//! # Behaviour and quirks
//!
//! 1. **Parameter queue.** 16 bytes. When it is full PRMWRDY clears. The
//!    longest command takes 13 parameter bytes. A further write is dropped
//!    (`choice`).
//! 2. **Response types.** 1 data ready, 2 complete, 3 acknowledge, 4 data
//!    end, 5 error. The three bits are one number, not three flags; BFEMPT
//!    and BFWRDY combine with it. Most commands answer with type 3 and a
//!    status byte; some then answer again with type 2. Responses are
//!    delivered one at a time: the next waits until the program clears the
//!    current one, and 2,000 clocks more (`single-source (Mednafen)`).
//! 3. **Result queue.** 16 bytes. RSLRRDY clears after the last response
//!    byte is read. Further reads return zero up to the sixteenth byte and
//!    then start again at the first one. Clearing the response type drains
//!    the queue (U-4543).
//! 4. **Volumes.** Writes to ATV0..ATV3 take effect only when ADPCTL bit
//!    5 is written. `0x80` is the normal level.
//! 5. **Early commands.** The controller takes a command only while no
//!    response is pending. A command written earlier stays in the register,
//!    BUSYSTS stays set, and a later write replaces it (U-4544).
//! 6. **Error codes** in the second byte of a type 5 response. With status
//!    bit 0: `0x10` bad sub-function or parameter, `0x20` wrong parameter
//!    count, `0x40` unknown command, `0x80` not ready. With status bit 2:
//!    `0x04` seek failed, `0x08` lid opened. The last one arrives without a
//!    command.
//! 7. **Not modelled.** SMADPCLR, CHPRST and the sound map registers WRDATA
//!    and CI. Software can see a flag change half way when it polls the
//!    flags on older boards; the flags change at once here.
//!
//!
//! ## Commands
//!
//! 8. **First response.** It comes `0x5cf4` clocks after the command with
//!    the motor off and `0xc4e1` with it on, and `0x13cce` after an
//!    initialisation or a table of contents command. These are the measured
//!    averages; the real time varies (U-4545).
//! 9. **Second response**, counted from the first. Identification `0x4a00`;
//!    stop `0xd38aca`, or `0x18a6076` at double speed, and `0x1d7b` with the
//!    motor off; pause `0x21181c`, `0x10bd93`, and `0x1df2` if already
//!    paused. From one source each (`single-source (Mednafen)`):
//!    initialisation 4,100,000, or 70,000 without a disc; motor on 3,386,880;
//!    table of contents 30,000,000 and the seek, or 26,000 without a disc.
//!    A command that seeks also waits for the end of the seek. Every second
//!    response waits while another response is pending.
//! 10. **Checks**, in this order: unknown command, parameter count, then the
//!     command itself. An error replaces the first response and there is no
//!     second one.
//! 11. **A command between two responses** cancels the second one
//!     (`single-source (Mednafen)`; the document calls it unpredictable).
//! 12. An initialisation command is dropped without a response while the
//!     second response of another one is due. The document gives no time for
//!     this. Here the dropped command takes as long as an accepted one, and a
//!     response that fell due meanwhile follows at once (`choice`).
//! 13. **No disc.** The commands that need one fail with error `0x80`, also
//!     while the disc spins up. The document counts setloc, mute, demute and
//!     setfilter among them; the reference emulator accepts these, and so
//!     does this crate (U-4546). Identification fails at once if the lid is
//!     open. With an empty drive its second response is type 5 with `08 40`
//!     and six zeros.
//! 14. **Lid.** Opening it stops the drive and sends a type 5 response with
//!     status bits 0 and 4 and error `0x08`. Status bit 4 stays set after the
//!     lid closes until the no-operation command has returned it.
//! 15. **Test command.** `04` and `05` clear and return the counters of the
//!     licence characters; the count is at most one reading of the lead-in
//!     (`choice`). `20` to `22` return the version, two switches and the
//!     region, `23` to `25` the names of three chips. Version `0xc0` lacks
//!     `22` to `25`. Which version has which names is `inferred` from the
//!     boards; Mednafen agrees for the first version `0xc2`. `03` stops the
//!     motor. The others of `00` to `03` and `10` to `1a`, and `50`, move
//!     single parts of the drive: they answer and do nothing here, and
//!     `50` without a value is refused. All other functions, and the video CD
//!     command, answer as unsupported.
//! 16. **Reset** answers and then puts the settings back. The document asks
//!     programs to wait one eighth of a second after it; a command sent
//!     earlier is taken here (`choice`). It leaves status bit 4 set, as an
//!     opened and closed lid does.
//!
//! ## The drive
//!
//! 17. **Sector memory.** The decoder chip has 32 KiB. How the controller
//!     divides them is `open`; here two slots hold raw sectors as they come
//!     from the disc, two hold what the host reads, and one holds the playing
//!     audio (`choice`).
//! 18. **Spin-up.** A disc takes one second from the closing of the lid, or
//!     from power on, until commands can use it (`single-source (Mednafen)`,
//!     U-4542). The head then rests at the first program frame.
//! 19. **Positions.** The set position command only stores a position. Play
//!     and the two read commands go there if it is newer than their last use;
//!     else reading goes on at the place where the head was told to rest, and
//!     playing where it is. A read command for a place the head is already
//!     moving to changes nothing (`single-source (Mednafen)`). The forward and
//!     backward commands need a playing drive. The motor command fails with
//!     error `0x20` if the motor is on.
//! 20. **Seek time** (`single-source (Mednafen)`, U-4540). One second for each
//!     324,000 frames, at least 20,000 clocks; a second more with the motor
//!     off; 300 ms more from 2,250 frames on; below that 1,237,952 clocks at
//!     double speed and twice that at single speed when the drive was paused,
//!     else four sectors for 3 to 11 frames. A read command adds one sector.
//!     The reference adds a random time of up to 25,000 clocks here, up to
//!     100,000 to a pause and up to 3,250,000 to an initialisation; this
//!     crate adds none.
//! 21. **Sectors on their way.** Two sectors are in work between the head and
//!     the host, so a sector is delivered when the second one after it passes
//!     (`single-source (Mednafen)`). A seek for data ends when the header of
//!     the wanted sector comes by. After 128 others it fails with `04`. The
//!     head reads up to 300 frames into the lead-out, or to minute 75 if that
//!     is later; then the motor stops with the same error.
//! 22. **Resting.** A paused head goes on reading: at the place it was told to
//!     rest, or two frames after it if a header had confirmed that, it falls
//!     back nine frames. A pause first goes back by the sectors read since the
//!     seek, up to four. A head that rests because the track or the disc ended
//!     stands still (`single-source (Mednafen)`).
//! 23. **Reading** delivers each data sector with a type 1 response: 2,048
//!     bytes from offset 24, or 2,340 from offset 12 with mode bit 5. Mode bit
//!     4 selects 2,328 bytes from offset 24 (`single-source (Mednafen)`; the
//!     document gives no use). A Form 1 sector that fails its check code is
//!     corrected first. A sector the program does not take is lost to the
//!     next. Audio sectors are heard, not delivered, if mode bit 0 is set, and passed over if not.
//!     The commands are refused with error `0x40` for a disc without the
//!     licence of the console unless mode bit 0 is set.
//! 24. **Playing.** With mode bit 2, reports of eight bytes come when the
//!     tens digit of the absolute frame changes: the absolute time for even
//!     digits, the time in the track for odd ones, then the peak of one
//!     channel. None comes in the first 24,000,000 clocks after a seek
//!     (`single-source (Mednafen)`). With mode bit 1 the drive pauses at the
//!     end of the track with a type 4 response, and it always does at the end
//!     of the disc. A search skips twelve frames at a time.
//! 25. **What the lead-in says.** The importer supplies the disc type and the
//!     four licence characters as `top_disc::LeadIn`. A disc is accepted if
//!     the characters are those of the console's region. Identification then
//!     answers `status 0 type 0` and the characters; else it is a type 5
//!     response with flag bit 7, and bit 4 if the disc has an audio track. An
//!     unknown disc type reads `0x20` for an accepted disc and zero for others
//!     (`choice`). The table of contents entries that GetQ returns are built
//!     from the track list. An entry that is not there fails after six
//!     seconds. The console then plays track 1; this crate does not (U-4547). GetQ and the table
//!     of contents command do not exist in controller version `0xc0`.
//! 26. **Sector data.** Setting BFRD makes the newest sector readable from its
//!     first byte. Clearing it ends the reading; setting it again without a
//!     newer sector starts the same one over. Reads past the end repeat the
//!     byte eight before the end of a 2,048-byte sector, or four before that
//!     of a longer one. DRQSTS, and the DMA request with it, holds while bytes
//!     are left.
//! 27. **Sessions.** The session command moves to the first track of a session
//!     and makes its tracks the ones the track commands know. The one after
//!     the last is the end of the last session. Others fail with error `0x40`
//!     on a disc with one session and `0x20` otherwise, and the motor stops.
//!     The document has the error arrive twice on a disc with one session;
//!     here it comes once (U-4547).
//!
//! ## Compressed audio
//!
//! The coding itself is in `top_xa_adpcm`.
//!
//! 28. **Which sectors.** With mode bit 6, a Mode 2 sector whose submode has
//!     the audio and the real-time bits goes to the decoder and gives no
//!     response. With mode bit 3 as well, the decoder takes only the file and
//!     channel of the filter command, and the other such sectors are lost.
//!     The document also withholds them from the program when bit 3 is set
//!     alone; both reference emulators deliver them then, and so does this
//!     crate (`consensus`). Without the filter every such sector is played.
//!     DuckStation keeps to the file and channel it met first \[4]; Mednafen
//!     gave that up because it silences some programs, and is followed here.
//! 29. **Decoding.** A sector is decoded when it leaves the pipe of note 21,
//!     and dropped if the one before it still plays. At the right spacing on
//!     the disc the one before ends at the same moment. Of the coding byte
//!     only bits 0, 2 and 4 count: stereo, half rate and eight bits
//!     (`single-source (Mednafen)`). Emphasis has no effect (U-4548). The
//!     decoder starts from silence after a seek, a stop or an initialisation.
//! 30. **Rate.** The chip brings 37.8 kHz to 44.1 kHz with a filter over 25
//!     samples that rings at edges and lowers the level by a tenth \[3]. The
//!     document prints its seven tables. Three pairs of them are mirror
//!     images, but for one step in two small values of one pair; those are
//!     taken as equal here, as Mednafen does. The same tables at half the step serve 18.9 kHz
//!     (`single-source (Mednafen)`, U-4548). The volumes apply after it. The
//!     shared `top_xa_adpcm::resample` is an ideal filter for another console
//!     and is not used.
//! 31. **Muting.** The mute command silences all disc audio and ADPCTL bit 0
//!     only compressed audio. The decoder goes on in both cases, and status
//!     bit 2 is set while a compressed sector plays.
//!
//! ## Unlocking
//!
//! 32. Commands `0x50` to `0x56` in order, with the words the document lists
//!     as parameters, let the read commands accept a disc without the licence
//!     of the console. `0x50` starts over at any time (`choice`, U-4549). Any
//!     other command of the group out of order, or with other words, locks the
//!     drive again, and so do `0x57` and the reset command; the lid does not.
//!     They always answer with error `0x40`. Identification and the counters
//!     of test `05` do not change. Japanese controllers and version `0xc0`
//!     ignore the sequence. A console starts locked.
//!
//! # Known unknowns
//!
//! - U-4543: what the result queue returns after an acknowledge drained it.
//! - U-4544: a command written while the controller is busy.
//! - U-4545: the spread of the response times.
//! - U-4546: which commands fail without a disc.
//! - U-4547: what follows a failed GetQ or session command.
//! - U-4548: emphasis, and the filter at 18.9 kHz.
//! - U-4549: edges of the unlock sequence.
//! - U-4540, U-4542: seek and spin-up times. U-4541: sub-CPU versions.
//!
//! # References
//!
//! 1. psx-spx, "CDROM Drive",
//!    <https://psx-spx.consoledev.net/cdromdrive/>. Community hardware
//!    specification, read in full for this crate. Confidence: high.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/cdc.c:699-1100,1123-2965`.
//!    Read for behaviour.
//! 3. psx-spx, "CDROM File Formats", section "25-point Zigzag Interpolation",
//!    <https://psx-spx.consoledev.net/cdromformat/>. Confidence: high at
//!    37.8 kHz.
//! 4. DuckStation:
//!    `ref: duckstation@abd559435e2cedd56b5b3e19bedab70222207afd:src/core/cdrom.cpp:3719-3727,3817-4010`.
//!    Read for behaviour.

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "register fields are explicit fixed-width bit patterns"
)]
#![allow(
    clippy::doc_markdown,
    reason = "command and signal names in prose keep the spelling of the hardware documentation"
)]

mod cdc;
mod command;
mod controller;
mod drive;
mod sectors;
mod sound;

pub use cdc::{Cdc, Request, Snapshot};
pub use command::{Command, Interrupt};
pub use controller::{Area, Controller, ControllerState, Identity};
pub use drive::{DriveState, Loaded, Motion, Search};
pub use sectors::{SECTOR_MEMORY_LEN, SectorMemory};

/// Bus address of the first of the four registers.
pub const BASE_ADDRESS: u32 = 0x1f80_1800;
/// Bytes the parameter queue holds.
pub const PARAMETER_SIZE: usize = 16;
/// Bytes the result queue holds in this model.
pub const RESULT_SIZE: usize = 16;
/// Revision of the behaviour this crate implements. A stored state with
/// another revision is refused.
pub const BEHAVIOUR_REV: u16 = 3;

/// Bits of the status byte most responses start with.
pub mod stat {
    /// A command failed.
    pub const ERROR: u8 = 1;
    /// The spindle motor is on.
    pub const MOTOR_ON: u8 = 1 << 1;
    /// A seek failed.
    pub const SEEK_ERROR: u8 = 1 << 2;
    /// The disc identity check failed.
    pub const ID_ERROR: u8 = 1 << 3;
    /// The lid is or was open.
    pub const SHELL_OPEN: u8 = 1 << 4;
    /// Reading data sectors.
    pub const READ: u8 = 1 << 5;
    /// Seeking.
    pub const SEEK: u8 = 1 << 6;
    /// Playing audio.
    pub const PLAY: u8 = 1 << 7;
}

/// Bits of the mode byte the Setmode command writes.
pub mod mode {
    /// Audio tracks may be played.
    pub const CDDA: u8 = 1;
    /// Pause at the end of an audio track.
    pub const AUTO_PAUSE: u8 = 1 << 1;
    /// Send position reports while playing audio.
    pub const REPORT: u8 = 1 << 2;
    /// Deliver only the compressed audio sectors the filter selects.
    pub const XA_FILTER: u8 = 1 << 3;
    /// Documented as the "ignore" bit.
    pub const IGNORE: u8 = 1 << 4;
    /// Deliver whole sectors (`0x924` bytes) instead of user data (`0x800`).
    pub const WHOLE_SECTOR: u8 = 1 << 5;
    /// Send compressed audio sectors to the sound unit.
    pub const XA_ADPCM: u8 = 1 << 6;
    /// Double speed.
    pub const DOUBLE_SPEED: u8 = 1 << 7;
}

/// Second byte of an error response.
pub mod error {
    /// Bad sub-function or parameter value.
    pub const BAD_PARAMETER: u8 = 0x10;
    /// Wrong number of parameter bytes.
    pub const WRONG_COUNT: u8 = 0x20;
    /// Unknown command number.
    pub const BAD_COMMAND: u8 = 0x40;
    /// The controller cannot answer yet.
    pub const NOT_READY: u8 = 0x80;
    /// The seek failed; sent as a second response.
    pub const SEEK_FAILED: u8 = 0x04;
    /// The lid was opened; sent without a command.
    pub const LID_OPENED: u8 = 0x08;
}
