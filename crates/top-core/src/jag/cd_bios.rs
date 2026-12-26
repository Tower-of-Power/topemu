// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar CD BIOS calls, as the debugger traces them.
//!
//! ## Used in
//!
//! Titles that run from the Jaguar CD unit. The BIOS is 68000 code in main DRAM. This module only
//! watches calls: TopEmu runs the BIOS the user supplies and replaces none of it.
//!
//! ## Overview
//!
//! The CD BIOS is 68000 code in main DRAM. The boot sequence installs it at `$3000`, reads the disc's
//! table of contents to `$2C00`, loads the title's boot code and enters it (claims 1 and 2). A title
//! calls the BIOS with a `jsr` to a fixed address in a jump table and passes arguments in registers.
//! Any call can use up to 64 bytes of the caller's stack (claim 3).
//!
//! ## Register map
//!
//! | Address | Content | Claim |
//! |---|---|---|
//! | `$2C00–$2FFF` | Table of contents, 128 records of 8 bytes | 2, 12 |
//! | `$3000–$3071` | Jump table, 19 slots of 6 bytes | 4 |
//! | `$3004` | BIOS version, inside the last two bytes of slot 0 | 5 |
//! | `$3072` onwards | BIOS code and private data; its end depends on the revision | 6 |
//! | `$3E00` | `err_flag`, the global error result | 7 |
//!
//! Because the version sits inside slot 0, that slot has only four bytes of code. A tool must
//! not assume that every slot has the same encoding.
//!
//! ### Jump table
//!
//! "Uses" is the manual's *Register Usage* box: the registers the call changes (p. 5). "Waits" says whether
//! the call returns before the drive has finished. Page numbers refer to \[1\].
//!
//! | Entry | Name | Input | Uses | Result | Waits |
//! |---|---|---|---|---|---|
//! | `$3000` | `CD_init` | A0.L: long-aligned block of 224 bytes in GPU RAM | A1, D0 | none | not stated (p. 9) |
//! | `$3006` | `CD_mode` | D0.W: bit 0 speed (0 single, 1 double), bit 1 type (0 audio, 1 data) | D1, D2 | `err_flag` | inferred yes (U-3762) (p. 10) |
//! | `$300C` | `CD_ack` | none | D1 | `err_flag` | yes: waits for the pending command (p. 8) |
//! | `$3012` | `CD_jeri` | D0.W: 0 stops CD data to Jerry's I²S input, any other value sends it | D1 | none | not stated (p. 10) |
//! | `$3018` | `CD_spin` | D0.W: wait flag. D1.W: session | none | `err_flag` | D0 selects (p. 13) |
//! | `$301E` | `CD_stop` | D0.W: wait flag | D1 | `err_flag` | D0 selects (p. 13) |
//! | `$3024` | `CD_mute` | D0.W: wait flag. Audio mode only | D1 | `err_flag` | D0 selects (p. 10) |
//! | `$302A` | `CD_umute` | D0.W: wait flag. Audio mode only | D1 | `err_flag` | D0 selects (pp. 13–14) |
//! | `$3030` | `CD_paus` | D0.W: wait flag | D1 | `err_flag` | D0 selects (p. 11) |
//! | `$3036` | `CD_upaus` | D0.W: wait flag | D1 | `err_flag` | D0 selects (p. 14) |
//! | `$303C` | `CD_read` | See "Read calls" | A2, D1 | `err_flag` | never (p. 12) |
//! | `$3042` | `CD_uread` | none | D0 | `err_flag` | not stated (p. 14) |
//! | `$3048` | `CD_setup` | none | none | none | not stated (p. 13) |
//! | `$304E` | `CD_ptr` | none | none | A0: last longword written. A1: approximate address of the latest read error | not stated (p. 11) |
//! | `$3054` | `CD_osamp` | D0.W: 0 to 3, oversampling by 2 to that power, audio mode | none | `err_flag` | inferred yes (U-3762) (p. 11) |
//! | `$305A` | `CD_getoc` | A0.L: 1024-byte DRAM buffer | none | table of contents in the buffer | not stated (pp. 8–9) |
//! | `$3060` | `CD_initm` | A0.L: long-aligned block of 336 bytes in GPU RAM | A1, D0 | none | not stated (p. 10) |
//! | `$3066` | `CD_initf` | A0.L: long-aligned block of 216 bytes in GPU RAM | A1, D0 | none | not stated (p. 9) |
//! | `$306C` | `CD_switch` | none | D0, D1, A0 | new table of contents at `$2C00` | yes: until the lid opened and closed on a disc (p. 13) |
//!
//! The wait flag is 0 to return at once and 1 to wait. The manual defines no other value.
//!
//! `CD_getoc` appears with release 1.01 of the include file, `CD_initm` and `CD_initf` with release 3
//! of the BIOS, and `CD_switch` with release 4 (claim 8). What the last three slots hold in revision 2
//! is not documented (U-3761).
//!
//! ## Behaviour and quirks
//!
//! ### Registers
//!
//! The manual lists, for each call, "what registers are changed by the call" (p. 5). By implication a call
//! preserves every register that is neither in that box nor a result, inputs included. The manual never
//! states the converse, and says nothing about the condition codes (U-3762). A trace shows the
//! documented registers and never reports a "violation".
//!
//! ### Waiting and acknowledge
//!
//! - A command started with "return at once" stays pending. The program must call `CD_ack` before any
//!   other BIOS call (p. 8).
//! - A call that waits does so through the same path as `CD_ack`, so it also sets `err_flag` (p. 8). The
//!   table applies this rule to `CD_mode` and `CD_osamp`: they report through `err_flag` and offer no
//!   wait flag. That is an inference, not a statement about those two calls (claim 9).
//! - `CD_read` always returns at once. Only a read with "Just Seek" set leaves an acknowledge pending
//!   (pp. 8, 12).
//! - `CD_switch` never returns on development units that have no lid (claim 10).
//!
//! `err_flag` is valid only after a call documented to set it; any other call may change it (p. 5). The
//! manual says 0 means no error and any other value an error (pp. 5, 8). It also tells programs to add their
//! own timeout, because a call can wait for ever after an unhandled error (p. 5).
//!
//! The installed code writes the word at `$3E00` when a call waits for the drive \[10\]. Revision 2.0
//! writes 1 for an error reply and 0 otherwise, as the manual says. Revision 4.05, the retail one,
//! writes **0 when the high byte of the reply is `$04` and 1 for any other reply**. That is the
//! changed sense in the release notes \[4\]. A pause whose good reply is `$0400` therefore leaves 0 too. The
//! trace shows the raw value, because the sense depends on the revision (U-3760).
//!
//! ### Order of calls
//!
//! `CD_setup` comes before every other call (p. 13). One of the three init calls comes before the
//! first data read through the GPU, and after the title has loaded its own GPU program, since it
//! installs interrupt code (pp. 7, 9, 10). A title that reads through the DSP needs no init call: it installs its own I²S
//! handler, calls `CD_jeri` and sets SMODE to `$14` (pp. 7, 12).
//!
//! The three init calls differ as follows (pp. 9, 10, 12):
//!
//! | | `CD_init` | `CD_initf` | `CD_initm` |
//! |---|---|---|---|
//! | GPU RAM | 224 bytes | 216 bytes | 336 bytes |
//! | GPU registers, bank 0 | R28–R31 | R18–R31 | R28–R31 |
//! | Interrupt stack | 16 longs | 16 longs | 16 longs |
//! | Finds the data marker | no | no | yes |
//! | Circular buffer | no | no | yes |
//!
//! The interrupt code runs only while a GPU main program is running, and that program sets the stack in R31.
//!
//! `CD_osamp` sends `$7001`, `$7002` or `$7003` for 0, 1 and 2, and `$7003` for anything above \[10\].
//!
//! ### Read calls
//!
//! `CD_read` input (p. 12):
//!
//! | Register | Content |
//! |---|---|
//! | A0.L | Start of the destination buffer |
//! | A1.L | End of the buffer. Up to 64 bytes can be written past it |
//! | D0.L | Bit 31: Just Seek. The rest is the time code: minutes, seconds, frames |
//! | D1.L | `CD_initm` only: the marker longword to search for |
//! | D2.L | `CD_initm` only: N for a circular buffer of 2^N bytes aligned to 2^(N+1), minimum 3; 0 for none |
//!
//! Minutes are in bits 23–16, seconds in 15–8 and frames in 7–0. (claim 11).
//!
//! - With Just Seek the disc advances and no data is stored. This is how a title starts CD audio (pp. 8, 12).
//! - After `CD_init` or `CD_initf`, the program starts 6 frames early and looks for the marker itself in
//!   the first 31 frames (p. 12).
//! - After `CD_initm`, data is stored from the first longword after the marker. If the marker never
//!   comes, the search never ends (p. 12). The marker is a run of 16 equal longwords (claim 13).
//! - A circular read continues until `CD_uread`, or until the pointer passes A1 (p. 12).
//! - `CD_uread` stops storing. It does not stop the disc (p. 14).
//! - `CD_ptr` returns one longword before the buffer when nothing has arrived. The pointer moves in
//!   steps whose size depends on the revision (p. 11). A1 is 0 when there was no error (claim 14).
//! - Recovery from a read error is single speed, double speed, then the read again (p. 8).
//! - The time code is binary: the sample \[8\] passes `$010737` for 01:07:55.
//!
//! ### The data path in revision 4.05
//!
//! Read in the installed code \[10\], except where a sample or the manual is cited. The BIOS sets up
//! the whole interrupt path. The title supplies a running GPU program and an interrupt stack in R31, and must load that program **before** the init call, which would otherwise lose its vector \[8\].
//!
//! 1. **Init call.** It stores A0 at `$3074`, writes a jump into the block at the GPU's vector for
//!    interrupt 1 (`$F03010`), copies the code to A0, and sets that interrupt's enable (bit 5) in `G_FLAGS`
//!    without changing the other bits. The byte at `$3072` records the variant: 0, 1 for `CD_initf`,
//!    `$FF` for `CD_initm`.
//! 2. **Data read.** `CD_read` turns off Butch's interrupts and FIFO feed, writes `$0101` to `JINTCTRL`
//!    (external interrupt on, its latch cleared, every other source off), fills in the block, empties the
//!    FIFO, then enables Butch's master and reply interrupts (bits 0 and 5) and sends the seek.
//! 3. **Found reply.** The interrupt code takes the reply. If bit 10 is set, an error, it stops
//!    there and no data follows. Otherwise it replaces the reply interrupt with the FIFO
//!    half-full one (bit 1) and turns the FIFO feed on.
//! 4. **Data.** Each FIFO interrupt moves 32 bytes, reading `$DFFF24` and `$DFFF28` in turn, and
//!    advances the write position first. It ends by writing `$0101` to `JINTCTRL` again.
//! 5. **Read error.** When `BUTCH` bit 14 is set, the current position goes to the block's
//!    error field and the transfer continues.
//! 6. **End.** When the position has passed the end address, the code clears Butch's master enable and still
//!    moves that last batch. This is why data can land past A1. No reply or
//!    flag reports the end: a title polls `CD_ptr` \[8\]. `CD_uread` only turns the FIFO feed off.
//!
//! The block starts with data, and code follows. `CD_ptr` returns the first and the third long.
//!
//! | Offset | Content |
//! |---|---|
//! | +0 | Address of the last long written, at first one long before the buffer |
//! | +4 | End address, from A1 |
//! | +8 | Position at the last read error, or 0 |
//! | +12 | `CD_initm`: marker longs still to match, 16 at first, 0 once found |
//! | +16 | `CD_initm`: the marker, from D1 |
//!
//! ### Table of contents
//!
//! `CD_getoc` and the boot sequence write 8-byte records (pp. 8–9). The first describes the disc and one
//! follows for each track, in time order.
//!
//! | Offset | First record | Track record |
//! |---|---|---|
//! | +0 | 0 | Track number, not 0 |
//! | +1 | 0 | Start, absolute minutes |
//! | +2 | First track number | Start, absolute seconds |
//! | +3 | Last track number | Start, absolute frames |
//! | +4 | Number of sessions | Session number |
//! | +5 | Last lead-out, absolute minutes | Duration, minutes |
//! | +6 | Last lead-out, absolute seconds | Duration, seconds |
//! | +7 | Last lead-out, absolute frames | Duration, frames |
//!
//! The manual prohibits `CD_getoc` in a bootable title: the boot sequence has already filled `$2C00`
//! (pp. 7, 8). From release 4.04, a negative first word after `CD_switch` means the directory of the new
//! disc could not be read (claim 10).
//!
//! ### VLM and audio player
//!
//! The CD unit's own player and Virtual Light Machine are part of its boot ROM. No published document
//! found describes a call interface or a state layout for them (U-3764).
//!
//! 1. The player uses the drive's Q subchannel for track and position. Butch
//!    presents one byte at a time through `SUBDATA` when `SBCNTRL` is armed
//!    (single-source, \[11\], U-2862). The trace distinguishes the raw latch
//!    from the complete Q block of the sector already staged by the drive.
//!    It reports a position only for a CRC-valid ADR 1 program frame with
//!    legal BCD fields (official format, \[12\]).
//! 2. At a table entry and at the current debugger cut, show the mechanism,
//!    serial route and running DSP/GPU program counters. These observations
//!    also work before the first call. They do not identify a VLM effect or
//!    imply that the ROM is running. No extra sector fetch or MMIO read is
//!    needed.
//!
//! ### What the trace records
//!
//! These are rules of the debugger, not of the hardware.
//!
//! - A call starts when the 68000 starts an instruction at one of the 19 entries and a CD unit is
//!   fitted. The registers are read before that instruction runs. The return address is the longword
//!   at the stack pointer.
//! - A call ends when an instruction starts at its return address with the stack pointer above its
//!   entry value. Interrupts between the two change nothing. A call made through the table inside
//!   another call is separate, and a jump past the table is not seen.
//! - A cartridge program on a machine with a CD unit can own `$3000`, so the raw version word is kept
//!   with each call (U-3761).
//! - `err_flag` is kept as the raw longword at `$3E00`. The flag is its high word (U-3760).
//!
//! ### Claims, citations and confidence
//!
//! | # | Claim | Citation | Confidence |
//! |---|-------|----------|------------|
//! | 1 | The boot sequence installs the BIOS at `$3000`, reads the TOC and enters the boot code | \[3\] lines 14–16 | `official (vendor source)` |
//! | 2 | The TOC of a booting disc is at `$2C00` | \[1\] p. 7, \[2\] line 40 | `official` |
//! | 3 | Calls use registers for arguments and up to 64 bytes of stack | \[1\] p. 5 | `official` |
//! | 4 | Slot addresses and order | \[2\] lines 18–36 | `official (vendor source)` |
//! | 5 | The version is at `$3004` | \[2\] line 42 | `official (vendor source)` |
//! | 6 | Revision 2.0 occupies `$3000–$35B7` and revision 4.05 `$3000–$39EF`; both have data at `$3E00–$3E07` | \[5\], \[6\] | `official (vendor source)` |
//! | 7 | `err_flag` is at `$3E00` | \[2\] line 38 | `official (vendor source)` |
//! | 8 | Release that introduced each later call | \[2\] lines 10–13, \[4\] lines 3–50 | `official (vendor source)` |
//! | 9 | `CD_mode` and `CD_osamp` wait | inferred from \[1\] pp. 8, 10, 11 | `unknown` (U-3762) |
//! | 10 | `CD_switch` waits for the lid, hangs without one, and reports an unreadable directory from 4.04 | \[4\] lines 45–69, \[1\] p. 13 | `official` |
//! | 11 | Byte positions of the time code | \[1\] p. 12 for the order, \[9\] for the bytes | `official (vendor source)` |
//! | 12 | TOC record layout and 1024-byte buffer | \[1\] pp. 8–9 | `official` |
//! | 13 | The marker is 16 long-aligned longwords, each equal to D1 | \[4\] lines 20–28, \[1\] p. 12 | `official (vendor source)` |
//! | 14 | `CD_ptr` returns A1 = 0 without an error | \[8\] lines 155–156 | `official (vendor source)` |
//! | 15 | Arguments, register use and results in the call table | \[1\] §2.7, pages in the table | `official` |
//! | 16 | *Register Usage* lists the registers a call changes | \[1\] p. 5 | `official` |
//!
//! ### Divergences
//!
//! - The web transcription of the manual \[1\] reads track record +4 as a minute. The scan reads "Session #". The scan wins.
//! - The transcription gives two literal values for `CD_jeri`. The scan reads "0" and "not 0". The scan wins.
//! - The transcription gives `CD_initm` an interrupt stack of 18 longs. The scan reads 16. The scan wins.
//! - Page 8 says `CD_ack` *must* follow a seek; page 12 says it *may* follow only a seek. Both agree
//!   that a data read is not acknowledged.
//! - The meaning of `err_flag`: manual against release 4.05 (U-3760).
//! - Virtual Jaguar's high-level replacement keeps the mode byte at `$3072` and a data pointer at
//!   `$3074` \[7\]. Atari publishes nothing between the table and `$3E00`, so a trace must not read them.
//!   `single-source`.
//!
//! ## Known unknowns
//!
//! - U-3760 — Meaning of `err_flag` in the revisions between 2.0 and 4.05.
//! - U-3761 — Version format, late slots in revision 2, and how to tell that the BIOS is resident.
//! - U-3762 — Preserved registers and undocumented waits.
//! - U-3763 — Retail BIOS against the developer revisions.
//! - U-3764 — VLM and audio player state.
//! - U-3898 — Details of the GPU transfer that no source states.
//!
//! ## References
//!
//! Provenance: the author of this specification read \[1\] to \[9\], which include original vendor
//! source and one emulator's high-level replacement. The author of the code in this module added the
//! data path from \[8\] and \[10\] after writing the code.
//!
//! \[1\] Atari, *Jaguar CD-ROM*, 15 June 1995, scan in
//! [`asterick/jag-docs`](https://github.com/asterick/jag-docs/tree/6feed689e189c7462edf57c77671183f2add5eb9)
//! `docs/sources/CD-ROM.pdf`, pp. 5–14. Transcription: `docs/cdrom/bios-api.md`, same commit.
//!
//! \[2\] Atari CD include file, `ref: cubanismo/jaguar-sdk@b806b6fb8c8f18f3a0e7ce1eef841a0a212bf480:jaguar/include/cd.inc`.
//!
//! \[3\] Atari CD boot notes, 10 August 1995, same commit, `jaguar/cdboot/cdboot.txt`.
//!
//! \[4\] Atari CD BIOS release notes, same commit, `jaguar/cdrom/readme.txt`.
//!
//! \[5\] Load script of revision 4.05, same commit, `jaguar/cdrom/cdbios45.db`.
//!
//! \[6\] Load script of revision 2.0, same commit, `jaguar/cdrom/cd_bios.20/CDBIOS20.DB`.
//!
//! \[7\] `ref: libretro/virtualjaguar-libretro@128e158ea460cdf0ff76b1341b7ff12f1bc6c78e:src/cd/jagcd_hle.c:878,1774,1860-1864`.
//!
//! \[8\] Atari CD read sample, same commit as \[2\], `jaguar/cdrom/cd_samp.s`.
//!
//! \[9\] Controlled boot script, same commit as \[2\], `jaguar/cdboot/cdgo.db` (comment on the time code in D0).
//!
//! \[10\] Installed code of revisions 4.05 and 2.0, same commit as \[2\], disassembled: `jaguar/cdrom/cdbios45.tx`
//! (`$3078`, `$3310`, `$3506`, `$3544`, `$35BE`–`$3740`, interrupt code from `$30EA` and `$3382`) and
//! `jaguar/cdrom/cd_bios.20/CDBIOS20.TX` (`$3218`).
//!
//! \[11\] Butch, note 12 and its sources,
//! `ref: topemu@ceccd05b734f1a2aec6645d6e11cb12e920cf563:crates/top-butch/src/lib.rs:381-395`.
//!
//! \[12\] ECMA-130, clause 22, Q format and check code, as documented in
//! `crates/top-disc/src/subchannel.rs:12-32`.

use alloc::vec::Vec;

use top_bus::observe::RegisterSample;
use top_disc::subchannel::{QContent, SubQ, bcd_frames};

pub use super::drive::Transport;
use super::{Jag, JagMachine, debug::DebugEvent, machine::CPU};
use crate::System;

const ADDRESS: u32 = 0x00ff_ffff;
/// First entry of the jump table.
const TABLE: u32 = 0x3000;
const SLOT_LEN: u32 = 6;
/// Entries in the jump table.
pub const SLOTS: u8 = 19;
const VERSION: u32 = 0x3004;
const ERR_FLAG: u32 = 0x3e00;

/// The jump table slot entered at `pc`.
#[must_use]
pub fn slot(pc: u32) -> Option<u8> {
    let offset = pc.checked_sub(TABLE)?;
    if offset % SLOT_LEN != 0 {
        return None;
    }
    u8::try_from(offset / SLOT_LEN)
        .ok()
        .filter(|&slot| slot < SLOTS)
}

/// Validated program position from the drive's current Q block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    pub track: u8,
    pub index: u8,
    pub data: bool,
    pub relative: u32,
    pub absolute: u32,
}

fn position(bytes: [u8; 12]) -> Option<Position> {
    let q = SubQ(bytes);
    let QContent::Position {
        track,
        relative,
        absolute,
        ..
    } = q.decode()
    else {
        return None;
    };
    // Excludes the lead-out ($AA). Track zero was decoded as a TOC entry.
    if track >> 4 > 9 || track & 15 > 9 || bytes[6] != 0 || !q.is_valid() {
        return None;
    }
    Some(Position {
        track: (track >> 4) * 10 + (track & 15),
        index: top_disc::q_position_index(&bytes)?,
        data: q.control() & 4 != 0,
        relative: bcd_frames(relative)?,
        absolute: bcd_frames(absolute)?,
    })
}

/// Hardware used by the CD player and VLM. No boot ROM addresses are assumed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Player {
    pub transport: Transport,
    pub volume: u8,
    pub to_jerry: bool,
    pub sub_control: u32,
    pub sub_data: u16,
    pub position: Option<Position>,
    pub dsp_pc: Option<u32>,
    pub gpu_pc: Option<u32>,
}

impl System<Jag> {
    /// Sample the fitted unit even when the ROM bypasses the jump table.
    #[must_use]
    pub fn jag_debug_cd_player(&self) -> Option<Player> {
        self.machine.sys.cd_player()
    }
}

/// A 68000 instruction about to start at a table entry or at the return
/// address of a call. Memory is `None` where a passive read has no answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction {
    pub pc: u32,
    /// The active stack pointer.
    pub sp: u32,
    /// D0 to D2.
    pub data: [u32; 3],
    /// A0 and A1.
    pub address: [u32; 2],
    /// The longword at the stack pointer, a call's return address at entry.
    pub stack: Option<u32>,
    pub version: Option<u16>,
    pub err_flag: Option<u32>,
    /// Slot and player hardware at entry. Absent for a plain return.
    pub entry: Option<(u8, Player)>,
}

/// The program counters one debug pass wants, and the registers sampled at
/// the instruction start of the current phase.
pub(super) struct Watch {
    returns: Vec<u32>,
    sample: Option<RegisterSample>,
}

impl Watch {
    pub fn new(returns: Vec<u32>) -> Self {
        Self {
            returns,
            sample: None,
        }
    }

    pub fn wants(&self, pc: u32) -> bool {
        slot(pc).is_some() || self.returns.contains(&pc)
    }

    pub fn sample(&mut self, sample: RegisterSample) {
        self.sample = Some(sample);
    }
}

impl JagMachine {
    fn cd_player(&self) -> Option<Player> {
        let cd = self.board.cd.as_ref()?;
        let held = cd.chip.mechanism_reset();
        let (transport, volume, q) = cd.drive.state.debug_playback(held);
        let (sub_control, sub_data) = cd.chip.subcode_view();
        let dsp = &self.board.jerry.dsp;
        let gpu = &self.board.gpu;
        Some(Player {
            transport,
            volume,
            to_jerry: cd.chip.route_serial() && !held,
            sub_control,
            sub_data,
            position: q.and_then(position),
            dsp_pc: dsp.running().then(|| dsp.pc()),
            gpu_pc: gpu.running().then(|| gpu.pc()),
        })
    }

    /// Complete the sampled instruction start with passive memory reads.
    /// The CPU cannot have written since: its next transfer needs a grant.
    pub(super) fn observe_cd_bios(&self, watch: &mut Watch) -> Option<DebugEvent> {
        let RegisterSample::M68k {
            data: [d0, d1, d2, ..],
            address: [a0, a1, .., sp],
            pc: Some(pc),
            ..
        } = watch.sample.take()?
        else {
            return None;
        };
        let read = |address: u32, len: u32| {
            (0..len).try_fold(0_u32, |value, offset| {
                let address = address.wrapping_add(offset) & ADDRESS;
                let byte = self
                    .board
                    .debug_byte(address, CPU, self.bus.state.memcon1)?;
                Some(value << 8 | u32::from(byte))
            })
        };
        let stack = read(sp, 4);
        let entry = slot(pc).and_then(|slot| self.cd_player().map(|player| (slot, player)));
        if entry.is_some()
            && let Some(target) = stack.map(|target| target & ADDRESS)
            && !watch.returns.contains(&target)
        {
            watch.returns.push(target);
        }
        Some(DebugEvent::CdBios(Instruction {
            pc,
            sp: sp & ADDRESS,
            data: [d0, d1, d2],
            address: [a0, a1],
            stack,
            version: read(VERSION, 2).and_then(|word| u16::try_from(word).ok()),
            err_flag: read(ERR_FLAG, 4),
            entry,
        }))
    }
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::num::NonZeroU64;

    use top_time::Time;

    use super::super::{Firmware, debug::Debugger};
    use super::*;
    use crate::{CdMedia, CdSector, CdTrack};

    #[test]
    fn player_position_requires_a_valid_program_q_block() {
        let content = [0x41, 0x12, 0x03, 0, 0x15, 0x74, 0, 1, 0x20, 0x35];
        let mut bytes = SubQ::sealed(content).0;
        assert_eq!(
            position(bytes),
            Some(Position {
                track: 12,
                index: 3,
                data: true,
                relative: 15 * 75 + 74,
                absolute: 80 * 75 + 35,
            })
        );
        bytes[11] ^= 1;
        assert_eq!(position(bytes), None);
        for (index, value) in [
            (0, 0x42), // Not ADR 1.
            (1, 0),    // TOC.
            (1, 0xaa), // Lead-out.
            (1, 0x1a),
            (2, 0xb0),
            (3, 0x0a),
            (4, 0x60),
            (6, 1),
            (9, 0x75),
        ] {
            let mut invalid = content;
            invalid[index] = value;
            assert_eq!(position(SubQ::sealed(invalid).0), None);
        }
    }

    #[test]
    fn player_observes_staged_audio_and_the_independent_butch_latch() {
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        };
        let mut sectors = alloc::vec![CdSector { raw: [0; 2352], subcode: [0; 96] }; 151];
        SubQ::sealed([1, 1, 1, 0, 0, 0, 0, 0, 2, 0]).pack(&mut sectors[150].subcode);
        let disc = CdMedia::new(alloc::vec![track].into_boxed_slice(), 151)
            .unwrap()
            .with_sectors(sectors.into_boxed_slice())
            .unwrap();
        let mut sys = System::<Jag>::jag_power_on_with_discs(
            Firmware::synthetic_cd(&[], &[]),
            None,
            Arc::from([disc]),
            0,
            NonZeroU64::MIN,
        )
        .unwrap();
        let period = sys.jag_timebase().sector_period(false);
        let player = |sys: &System<Jag>| sys.jag_debug_cd_player().unwrap();
        assert_eq!(player(&sys).transport, Transport::SpinUp);
        let board = &mut sys.machine.sys.board;
        assert!(board.gpu.write_local(0xf0_2110, 0xf0_3000));
        assert!(board.gpu.write_local(0xf0_2114, 1));
        assert!(board.jerry.dsp.write_local(0xf1_a110, 0xf1_b000));
        assert!(board.jerry.dsp.write_local(0xf1_a114, 1));
        let cd = board.cd.as_mut().unwrap();
        let turn = cd.drive.turn();
        cd.chip.write(0x10, 7, u32::MAX, 0, turn);
        cd.chip.write(0x14, 0xf2, u32::MAX, 0, turn);
        cd.drive.sample(period, &mut cd.chip, false, &mut ());
        cd.drive.command(0x0101, period, &mut cd.chip);
        assert_eq!(player(&sys).transport, Transport::Seeking);
        let cd = sys.machine.sys.board.cd.as_mut().unwrap();
        cd.drive.sample(2 * period, &mut cd.chip, false, &mut ());
        let first = cd.drive.deadline(2 * period, false).unwrap();
        assert_eq!(player(&sys).position, None);
        let cd = sys.machine.sys.board.cd.as_mut().unwrap();
        cd.drive.sample(first, &mut cd.chip, false, &mut ());
        let before = (cd.drive.state, cd.chip);
        let playing = player(&sys);
        assert_eq!(playing.transport, Transport::Playing);
        assert_eq!(playing.dsp_pc, Some(0xf1_b000));
        assert_eq!(playing.gpu_pc, Some(0xf0_3000));
        assert!(playing.to_jerry);
        assert_eq!((playing.sub_control, playing.sub_data), (0xf2, 0x0110));
        let q = playing.position.unwrap();
        assert_eq!((q.track, q.index, q.data, q.absolute), (1, 1, false, 150));
        let cd = sys.machine.sys.board.cd.as_mut().unwrap();
        assert_eq!((cd.drive.state, cd.chip), before);
        cd.drive.command(0x0400, first, &mut cd.chip);
        assert_eq!(player(&sys).transport, Transport::Paused);
        assert_eq!(player(&sys).position, Some(q));
        let cd = sys.machine.sys.board.cd.as_mut().unwrap();
        cd.drive.command(0x0200, first, &mut cd.chip);
        let stopped = player(&sys);
        assert_eq!(stopped.transport, Transport::Stopped);
        assert_eq!(stopped.position, None);
        assert_eq!(stopped.sub_data, playing.sub_data);
        assert!(sys.jag_set_cd_tray(true, Some(0)));
        assert_eq!(player(&sys).transport, Transport::TrayOpen);
    }

    #[test]
    fn only_the_nineteen_entries_are_slots() {
        assert_eq!(slot(0x3000), Some(0));
        assert_eq!(slot(0x306c), Some(18));
        for pc in [0x2ffa, 0x3002, 0x3004, 0x3072] {
            assert_eq!(slot(pc), None);
        }
    }

    #[derive(Default)]
    struct Calls(Vec<Instruction>);

    impl Debugger for Calls {
        fn cd_bios_returns(&self) -> Option<Vec<u32>> {
            Some(Vec::new())
        }

        fn check(&mut self, _: u64, _: &[DebugEvent]) -> Option<u64> {
            None
        }

        fn retain(&mut self, _: u64, events: &[DebugEvent]) {
            self.0.extend(events.iter().filter_map(|event| match event {
                DebugEvent::CdBios(instruction) => Some(*instruction),
                _ => None,
            }));
        }
    }

    #[test]
    fn calls_are_seen_at_entry_and_return_only_with_a_cd_unit() {
        // MOVE.W #$19,MEMCON1; JSR $3006; BRA.S to itself.
        let console = [
            0x00, 0x20, 0x00, 0x00, 0x00, 0xe0, 0x00, 0x08, // SSP, PC
            0x33, 0xfc, 0x00, 0x19, 0x00, 0xf0, 0x00, 0x00, //
            0x4e, 0xb9, 0x00, 0x00, 0x30, 0x06, 0x60, 0xfe,
        ];
        let run = |firmware: Firmware| {
            let mut sys = System::<Jag>::jag_power_on(firmware, None, 0, NonZeroU64::MIN).unwrap();
            // MOVE.L D0,-(SP); ADDQ.L #4,SP; RTS.
            let stub = [0x2f, 0x00, 0x58, 0x8f, 0x4e, 0x75];
            assert!(sys.machine.sys.board.dram.write(0x3006, &stub));
            let mut calls = Calls::default();
            let mut slot = sys.slot();
            let end = Time::jag(4096 * sys.jag_timebase().system_period().get());
            sys.jag_run_debug_until_av(end, &mut slot, &mut calls, &mut (), &mut ())
                .unwrap();
            calls.0
        };
        assert!(run(Firmware::synthetic(&console)).is_empty());

        let samples = run(Firmware::synthetic_cd(&console, &[]));
        let (entry, returns) = samples.split_first().unwrap();
        let (slot, player) = entry.entry.unwrap();
        assert_eq!((slot, player.transport), (1, Transport::NoDisc));
        assert_eq!(entry.pc, 0x3006);
        assert_eq!(entry.sp, 0x1f_fffc);
        assert_eq!(entry.stack, Some(0xe0_0016));
        // BRA.S loops at the return PC, which stays watched for this pass.
        // Only the first instruction at the table has an entry snapshot.
        assert!(!returns.is_empty());
        for sample in returns {
            assert!(sample.entry.is_none());
            assert_eq!(sample.pc, 0xe0_0016);
            assert_eq!(sample.sp, 0x20_0000);
        }
    }
}
