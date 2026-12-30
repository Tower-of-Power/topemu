// SPDX-License-Identifier: MPL-2.0
//! # Philips CD-i machine assembly (Mono-I)
//!
//! ## Overview
//!
//! Joins the board modules of `top-cdi` with its chips: the devices around
//! the processor on the SCC68070 (`top-scc68070`), the MCD212 video decoder
//! and system controller (`top-mcd212`), the CDIC (`top-cdic`) and the
//! battery RAM (`top-m48t08`). The memory map and the wiring are specified
//! in the header of `top-cdi/src/lib.rs`; time, identity and order in
//! ADR-0054.
//!
//! ## State of this crate
//!
//! [`Board`] owns every unit except the processor, and [`advance`] runs it
//! with any bus master that has the pins of the 68000. [`Machine`] is the
//! board with its own processor, `Cpu<Scc68070>`, and [`Cdi`] runs it on the
//! kernel. That profile has the SCC68070's addresses, frames and printed
//! times. **Not written yet:** the rerun of a refused cycle (note 20) and the
//! cartridge's MPEG stream and playback paths (G3, G5–G10). The cartridge
//! map and audio register interface are in notes 22–24. No system ROM has
//! been run on it.
//! State files work, but none is meant to last while the machine is
//! incomplete.
//!
//! ## Behaviour and quirks
//!
//! 1. **Order at one tick.** MCD212, timers, serial devices, CDIC, SLAVE,
//!    cartridge, calendar, then the effect of the bus cycle that ends, the
//!    interrupt controller, DMA, and last the processor. A processor sample sees a
//!    request that rose on its own tick. This is tie revision 1 of ADR-0054
//!    §4 (`choice`), whose DMA and processor cycles are the ones that start
//!    on the tick: a cycle that ends is a cause, and a cause comes before
//!    the request it raises.
//! 2. **DMA.** The CDIC's DMACTL selects an even byte in its RAM and
//!    requests channel 1 \[1] (single source). The request may precede
//!    channel start. It lasts until count exhaustion, abort, memory bus
//!    error or reset. Each acknowledged byte or word takes one memory
//!    cycle and advances both counters. A new DMACTL write replaces the
//!    device address for the next operand, even when the write itself
//!    came from DMA. These are board choices (U-4642). The reference
//!    moves the block at once, leaving the count and status alone.
//!    Burst takes priority over the processor. Cycle steal offers it a
//!    turn after each operand. Neither splits an indivisible cycle.
//!    Completion requests the programmed interrupt until software clears
//!    the complete bit, independently of CDIC IN4. Channel priority and
//!    termination are `official` \[2] §8.3–8.5.
//! 3. **Bus error.** An address that nobody answers ends after one line if
//!    the MCD212's timer is enabled, and never ends if it is not. `official`
//!    \[3] §3.7.
//! 4. **Length of a bus cycle.** Four processor clocks; one more with the
//!    MMU on, for all but the processor's own registers and the interrupt
//!    acknowledge (`official` \[2] §7). DRAM adds the wait for its slot and
//!    [`board::DRAM_EXTRA_CLOCKS`]; the ROM ends with the programmed
//!    acknowledge, counted from the start of the cycle and at its later
//!    value. The last two follow the reference \[1] (`single-source`,
//!    U-4675).
//! 5. **Undriven bytes** read `$FF`: the even half of the SLAVE, the odd
//!    half of the battery RAM, the ROM range above the image, MCD212
//!    registers without a described read, write-only or unimplemented
//!    cartridge registers, and on-chip addresses without a register
//!    (`choice`; U-4608, U-4624, U-4672, U-4680). The audio decoder
//!    drives its entire window, including zero at offsets `0x1E` and
//!    `0x20` (single source \[1], `top-cdi::dvc` audio register map).
//! 6. **Interrupts.** The wiring is quirk 3 of `top-cdi`. The first device
//!    to assert `IN4` supplies the vector until it releases the line. A
//!    waiting request then takes over without a low pulse. The CDIC wins a
//!    tie from idle (`choice`, U-4605). Acknowledge clears neither source.
//!    The SLAVE is autovectored and on-chip sources answer 56 plus the
//!    level. A request gone by the acknowledge cycle gives the spurious
//!    vector.
//! 7. **Serial port.** The UART's external clock is 4.9152 MHz and its
//!    clear-to-send input is held active, as in the reference \[1] (U-4606).
//!    Its edges come from the tick alone, so no remainder is saved. Nothing
//!    is connected to it or to the I²C bus.
//! 8. **Reset.** The SLAVE's reset message resets every device and holds
//!    the processor for [`board::RESET_CLOCKS`]. DRAM and battery RAM keep
//!    their contents. A granted processor cycle still takes effect and its
//!    result is dropped (ADR-0007 §5). DMA stops immediately. A processor
//!    request waiting for DMA stays posted until the reset sample.
//!    The `RESET` instruction reaches only the devices on
//!    the processor's chip. The length is a `choice`; the reach follows the
//!    reference \[1] except for the DRAM, which it clears (U-4676).
//! 9. **Lazy devices.** The raster, the serial devices and the SLAVE are
//!    taken to a tick only by an event of their own or by an access that can
//!    see them. A cut moves none of them, so cuts leave no trace.
//! 10. **Pointing devices.** Both controller ports speak the 1200-baud 7N2
//!     serial protocol of `top_cdi::pointing` (10 bit times per byte, `1/120 s`
//!     exact period on `CdiTimebase`; official \[7]\[8]). After power-on,
//!     connect, or board reset, `RTS` starts negated until the next `1/120 s`
//!     byte edge (`0..8.333 ms` depending on phase; one full byte period from
//!     tick 0), then asserts so each connected device raises `CTS` and sends
//!     its 1-byte class ID (`M` relative, `J` maneuvering, `T` absolute
//!     tablet, `S` absolute screen). Subsequent 3-byte (40 pkt/s max) or
//!     4-byte (30 pkt/s max) packets update Channel A in deterministic Port 1
//!     then Port 2 order (`choice`, U-4661). `Board::reset` keeps held
//!     physical inputs while re-running `RTS` identification; `power_cycled`
//!     keeps socket classes and clears held inputs.
//! 11. **Line length after a reset.** The MCD212 counts 1,792 crystal
//!     periods to a line until software sets DCR1's CF bit, which this
//!     board's crystal needs for its 1,920. `official` \[3] §5.2.
//! 12. **Fields.** A field runs from the first line of its vertical retrace
//!     to the next one, and its rows are the active lines from 0. The odd
//!     field of an interlaced frame is the upper one, `Parity::Even` in
//!     ADR-0063 §4. Colours are the levels the chip outputs: black is 16. Its
//!     end is known ahead only while the program leaves the format alone: a
//!     field that a change of format makes longer or shorter is delivered
//!     as incomplete. The number of the field is machine state, since
//!     fields differ in length.
//! 13. **Power on.** DRAM starts clear (`choice`; real cells come up with
//!     something else). The battery RAM keeps what the host gives, and its
//!     clock goes on by the seconds the player was off. A clock without saved
//!     data starts at the session's date and runs, although the part is
//!     shipped with its oscillator stopped (`choice`; ADR-0054 §2). What
//!     system software makes of a year after 1999 is U-4677. None of this is
//!     part of the launch identity: the standard and the system ROM are.
//!
//! 14. **Drive.** The CDIC's sector and audio map clocks tick together at
//!     75 Hz, starting one period after power-on or board reset (single
//!     source \[1], U-4643). The board uses the reset tick itself, before
//!     the processor samples reset. A read command that completes on a
//!     sector edge misses that edge (note 1). The next six edges pass
//!     without a request and the seventh can deliver data (`top-cdic`,
//!     quirk 4). The board reads the sector from the host first. If that
//!     fails, the run stops before any event on that tick and the next
//!     run asks again. Outside the disc (past lead-out or in a density-map
//!     gap), on sync loss or uncorrectable Form 1 ECC, with the tray open,
//!     or without a disc, the active read aborts cleanly (note 27; `choice`,
//!     U-4649, U-4678). The samples of an audio frame are words with the
//!     high byte first (`inferred` from \[1]). R to W reach the chip only
//!     from a frame that has any of them set (`choice`, U-4678).
//! 15. **Table of contents.** Lead-in frames are not in a disc image. The
//!     board builds their Q channel from the tracks: each entry in three
//!     frames, first the audio tracks, then `$A0`, `$A1` and `$A2`. CD-i
//!     tracks are not listed: `$A0` gives the number after the last of them
//!     and disc type `$10`, and `$A1` the last audio track, or the same number
//!     as `$A0` without one. `official` \[4] §2.5 and figures II.2 and II.4. A disc of
//!     another type lists all its tracks. When the importer does not know the
//!     type, a data track in front means CD-i (`choice`). The entry follows
//!     from the time asked for, which is also the running time, and the main
//!     channel is zero (`choice`, U-4678).
//! 16. **Discs in the state.** The launch takes the discs of a title and closes
//!     the tray on the first. A state holds the tray and the position of its
//!     disc, never a byte of the disc. The list of media holds the system ROM,
//!     the cartridge ROM when fitted, and then every disc of the set by its
//!     fingerprint, so a state goes with the set and not with the disc that was
//!     in the drive.
//! 17. **Sound.** A sector that starts to play is decoded at once, and a new
//!     one replaces what is left of it. Its samples then pass the 50/15 µs
//!     de-emphasis (`top_audio::cdi::Deemphasis`) if it asks for it, the
//!     converter of `top-xa-adpcm` to 44.1 kHz if it is ADPCM, the Green Book
//!     attenuator and stereo mixer (`top-cdi::audio`), and the canonical 48 kHz
//!     output stage (`top_audio::cdi::CdiOutput`, backed by
//!     `top_audio::CdResampler`). Frame n belongs to tick n of that grid. Each
//!     of the four routing paths (`LL`, `LR`, `RR`, `RL`) accepts `0..=127` dB
//!     in 1 dB steps with bit 7 muting the path (`official` \[5] IV.6.3); ADPCM
//!     and CD-DA mix in wide signed integers before the matrix and saturate
//!     once to signed 16-bit (`choice`, U-4647). CD audio takes the same way;
//!     its emphasis is bit 0 of the control field in its Q channel. Global mute
//!     leaves the four path values alone. When a program stops an audio map,
//!     the sector that plays is heard to its end, as in the reference. The
//!     filters are ideal ones and their place is a `choice` (U-4644, U-4647,
//!     U-4648, U-4679).
//! 18. **Change of disc.** The user can open the tray at any cut and put
//!     another disc of the set in it. Nothing announces it: the SLAVE tells the
//!     kind of disc when it is asked, and an open tray counts as no disc.
//!     Opening the tray or removing/swapping the disc immediately aborts any
//!     active CDIC drive read or seek (clearing `DBUF` bit 14 while preserving
//!     pending `XBUF`, chip RAM, active DMA and independent RAM sound maps)
//!     and mutes disc-sourced audio cleanly so the resampler drains to silence
//!     (`choice`, U-4649, U-4685). Closing the tray with a disc accepts fresh
//!     commands normally.
//! 19. **Data in an audio track.** A CD-i Ready disc has its CD-i sectors in
//!     the pause of the first audio track, from time 00:00:00 (`top-cdi`,
//!     `sector`). A rip can leave them scrambled and exchange the bytes of
//!     each word. A data command recovers the sector by its sync pattern
//!     and absolute address, as in the reference \[1]. This also applies
//!     when an image marks the pause itself as data (import policy).
//!     CD-DA bypasses recovery. Audio samples still need the drive's byte
//!     order. The disc still counts as one with audio only.
//! 20. **Rerun of a refused cycle.** `RTE` from a long frame whose special
//!     status word asks for a rerun raises a format error in the profile and
//!     leaves the frame on the stack (`choice`; U-4600). [`Sink::refused_rerun`]
//!     reports it with the address of the `RTE`, if the frame is in DRAM, and
//!     [`Sink::mmu_fault`] reports what the MMU refuses. Neither changes the
//!     run. The first program that needs the rerun decides its place in the
//!     work (ADR-0054 §5).
//! 21. **`BERR` with `HALT`** reruns a cycle without an exception. The board
//!     never asks for that: no known line of it drives both inputs together,
//!     but no schematic was read (`inferred`, by absence).
//! 22. **Digital Video Cartridge.** When [`Launch::cartridge_rom`] is given
//!     (128 KiB), the expansion slot maps 1 MiB of system RAM at
//!     `0xD00000–0xDFFFFF`, the 64 KiB register space repeated across
//!     `0xE00000–0xE3FFFF` (pixel clock select at `0xE01000–0xE01FFF`), the
//!     128 KiB ROM mirrored twice across `0xE40000–0xE7FFFF`, and 512 KiB of
//!     video decoder DRAM at `0xE80000–0xEFFFFF`. The decoder DRAM raises a
//!     bus error until 64 register writes have occurred (`top-cdi::dvc`
//!     quirk 1, U-4680). Without a cartridge, `0xD00000–0xEFFFFF` is
//!     undriven. Accesses take a plain bus cycle without MCD212 DRAM wait
//!     states (U-4684). A SLAVE reset resets the cartridge registers and
//!     re-locks decoder DRAM while keeping RAM contents (`choice`, matching
//!     note 8; U-4680).
//! 23. **Cartridge interrupt.** The start of MCD212 vertical retrace sets
//!     the cartridge's video `VSYNC` flag once per field. This follows the
//!     blanking event of the reference (single source, `top-cdi::dvc`
//!     quirk 6, U-4681). The event precedes the effect of a status read
//!     ending on that tick. A board reset clears the registers and generates
//!     no field edge.
//! 24. **Cartridge audio poll.** A fitted cartridge runs its timer from
//!     reset, independent of the MCD212 field rate. Each period sets video
//!     `TIM` and audio `POLL` before bus effects (note 1). The audio vector
//!     wins within the cartridge while an enabled audio flag is pending.
//!     The CDIC still competes with the cartridge as a whole (note 6).
//!     Single source, `top-cdi::dvc` quirks 4, 7 and 8, \[1]. The decoder
//!     clock divides the board grid exactly at 9,408,000 ticks (ADR-0054 §2).
//!     The transfer request stays in the audio command register pending
//!     stream delivery (G5).
//! 25. **ADPCM handover.** Each sector edge consumes the due sound map
//!     buffer before the drive can write either bank. Direct audio on
//!     the same edge inherits the resulting predictors and replaces the
//!     samples (CDIC quirks 14 and 16, U-4645). The reference clears
//!     de-emphasis when arming a map \[1] (single source). Here filtering
//!     runs as samples leave the buffer, so the first map buffer starts
//!     with clear filters. Samples already playing keep their history
//!     until that edge. The converters run continuously.
//! 26. **CD-DA and program Q.** One frame feeds 588 stereo pairs to
//!     the audio processing unit (official \[4] §2.1, \[5] figure IV.2
//!     and §5.2). The first pair falls on the first 44.1 kHz edge at
//!     or after delivery. Q and XBUF appear together at delivery
//!     (CDIC quirks 17–18, U-4646). STOP drains that frame. Board reset
//!     cuts it short and keeps RAM and the converter tails (note 8).
//!     The reference synthesizes position Q even for a disc with subcode
//!     \[1] (single source). Here the disc's twelve bytes take priority,
//!     including other ADR modes and bad check codes. An all-zero Q in
//!     a track stands for missing Q (choice, U-4646). In that case the
//!     track supplies CONTROL, track number and index. ADR is 1. Relative
//!     time counts down to index 1 and then up. Absolute time includes
//!     the initial pause. Both use BCD at 75 frames/s (official \[4]
//!     §2.5 and figure II.3, \[6]). The same packet supplies emphasis
//!     and the buffer words, independently of P and R–W.
//! 27. **Error paths.** On data reads, data-track sectors without CD-ROM
//!     sync, Mode 2 Form 1 sectors (second subheader copy, U-4696) with a
//!     recorded EDC/ECC field (`2072..2352` nonzero, format `official`
//!     \[4] §4.7) whose P/Q ECC repair (`top_disc::mode2::correct_form1`)
//!     fails, missing frames outside `CdMedia::contains_frame` (past
//!     lead-out or inside a density-map gap), and reads with no loaded disc
//!     abort an active CDIC read via `Cdic::abort_read` without writing
//!     corrupt bytes, flipping `DBUF` bit 0, or raising `XBUF` (`choice`,
//!     U-4649). Correctable sealed Form 1 sectors (including real-time
//!     Form 1) are repaired in place; Form 1 sectors with an all-zero EDC/ECC
//!     field bypass P/Q repair so stripped-ECC images are not zeroed out.
//!     Aborts mute active disc-sourced audio while leaving pending `XBUF`,
//!     chip RAM, DMA and RAM sound maps untouched (`choice`, U-4649). Mode 1
//!     sectors during `READ_MODE_2` and unsynced audio frames during data
//!     commands land in `DATA_BUFFER` without Mode 2 subheader parsing or
//!     `ADPCM_BUFFER` splitting. `PLAY_CDDA` on a data track (`CdTrack::data`;
//!     track type `official` \[4] §2.5) still runs `Cdic::deliver` (delivering
//!     Q and `XBUF`, dropping any RAM map and pacing `AUDCTL`'s busy timer)
//!     while muting the audio output path (`choice`, U-4649).
//!
//! ## Known unknowns
//!
//! - U-4601 — where a bus cycle falls inside an instruction.
//! - U-4605 — second source for the interrupt wiring.
//! - U-4606 — clock of the UART on this board.
//! - U-4626 — accesses that arrive inside a DRAM slot.
//! - U-4642 — handshake of the CDIC with DMA, and its own wait states.
//! - U-4643 — physical seek delay and sector clock phase after reset.
//! - U-4644 — arithmetic of the ADPCM decoder and its rate conversion.
//! - U-4645 — decoder handover between sound maps and direct disc audio.
//! - U-4646 — CD-DA and Q timing, missing or damaged Q.
//! - U-4647 — attenuator step quantization, SLAVE mute nibble and mixing saturation.
//! - U-4648 — Mono-I DAC, oversampling filter, analogue low-pass and DC blocking.
//! - U-4649 — CDIC and drive error paths on unreadable sectors, mode mismatches and lid open.
//! - U-4661 — pointing-device `RTS`/`CTS` timing, 10-bit absolute scaling in SLAVE, `0xF3` codes, and dual-port arbitration.
//! - U-4675 — processor clocks of a DRAM and of a ROM access.
//! - U-4676 — what the reset line reaches, and for how long.
//! - U-4677 — the years that system software accepts from the clock.
//! - U-4678 — what the CDIC gets outside the program area and from a lead-in.
//! - U-4679 — order, steps and filters of the audio path after the CDIC.
//! - U-4680 — which register opens the cartridge's decoder DRAM window.
//! - U-4681 — video decoder registers and phase of the sync pulse.
//! - U-4682 — audio register constants and DSP interface.
//! - U-4683 — clock source, timer phase and decoder buffering.
//! - U-4684 — wait states and presence of the cartridge's 1 MiB system RAM.
//! - U-4685 — how the software learns of a change of disc.
//!
//! ## References
//!
//! - \[1] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`:
//!   `src/mame/philips/cdi.cpp:99-114`, `200-217`, `246-263`, `380-434`;
//!   `src/mame/philips/cdidvc.cpp:83-89`, `185-206`,
//!   `src/devices/video/mcd251.cpp:288-291`, `968-973`, `1106-1121`,
//!   `src/devices/sound/gsc38gg307.cpp:410-480`,
//!   `src/mame/philips/cdicdic.cpp:351-558`, `:680-706`, `:819-836`, `:1180-1232`,
//!   `:1274-1328`, `:1431-1465` (CDIC reset and both timers),
//!   `cdicdic.cpp:838-862`, `:975-1013`, `:1032-1051` (CD-DA and Q);
//!   `src/mame/philips/mcd212.cpp:1148-1189`;
//!   `src/mame/philips/cdislavehle.cpp:38-46`, `245-306`, `498-528`. Behaviour read;
//!   no code taken.
//! - \[2] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.6, §7, §8.3–8.5, §9.
//! - \[3] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §3.6, §3.7, §4.2, §5.2.
//! - \[4] *CD-i Full Functional Specification* (Green Book), chapter II.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap2>
//! - \[5] Green Book, chapter IV.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap4>
//! - \[6] ECMA-130, clause 22. See `top-disc/src/subchannel.rs:12-32`
//!   for the position fields and check code.
//! - \[7] Philips, *CD-i pointing devices* note, August 1990.
//!   <https://icdia.co.uk/docs/pointing_devices.pdf>
//! - \[8] Green Book, Appendix VII.2, §2.5.1.1 (Pointing Devices).
//!   <https://icdia.co.uk/docs/>

#![no_std]
#![forbid(unsafe_code)]

pub mod board;
mod cartridge;
#[cfg(test)]
mod cartridge_tests;
mod drive;
#[cfg(test)]
mod drive_tests;
mod machine;
#[cfg(test)]
mod machine_tests;
mod output;
#[cfg(test)]
mod output_tests;
#[cfg(test)]
mod pointing_tests;
mod run;
mod sound;
#[cfg(test)]
mod sound_tests;
mod state;
#[cfg(test)]
mod tests;

pub use board::{Board, Config, LaunchError, Pointer, PointerPort, ScanLine, Sink};
pub use drive::Tray;
pub use machine::{Cdi, CdiExt, Launch, Machine, Parameters, Processor};
pub use output::{FIELD_CODES, FIELD_ROWS, FieldTarget, Output, Report};
pub use run::{CPU, advance, resource_table};
pub use state::{BoardScalars, Scalars};
/// Green Book pointing-device classes for the two controller ports, and the
/// largest coordinate of the absolute ones.
pub use top_cdi::pointing::{ABSOLUTE_MAX, DeviceClass};
/// What [`Launch`] takes its discs as.
pub use top_disc::DiscSet;

/// Epoch 15 implements the four Green Book Appendix VII.2 §2.5.1.1
/// pointing-device classes (relative, maneuvering, absolute, absolute screen)
/// over 1200-baud 7N2 dual-port serial links with `RTS`/`CTS` identification
/// (note 10, U-4661).
pub const BEHAVIOUR_EPOCH: u16 = 15;

/// Machine tag of the family (ADR-0054 §3).
pub const MACHINE_TAG: [u8; 4] = *b"CDI1";
