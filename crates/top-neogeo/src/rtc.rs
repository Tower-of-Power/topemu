// SPDX-License-Identifier: MPL-2.0
//! NEC uPD4990A serial calendar clock on the Neo Geo MVS boards.
//!
//! This is the calendar part of the S-NG-MVS specification (issue #845, plan
//! M-NG phase 1). The header and the cited constants are the specification;
//! [`Upd4990a`] implements it (issue #881, I-NG-MVS1) and is the chip model of
//! the MVS boards. The rest of S-NG-MVS lives in
//! [`super::mvs`] (DIPs, coins, test and service, backup RAM, peripherals),
//! [`super::card`] (memory card) and [`super::slots`] (slot switching, LEDs).
//! The board map, clock tree and status-register layout are S-NG-SYS
//! ([`super::board`]); this header does not repeat them.
//!
//! # Used in
//!
//! Every MVS board (MV-1 through MV-6, one to six slots). The AES has no
//! calendar chip: MAME marks the AES status bits unused ("AES has no
//! upd4990a"), Geolith passes RTC writes on only for MVS, and `FBNeo` only
//! for its MVS system type (consensus). \[1]\[6]\[7]\[8]\[9]
//!
//! # Overview
//!
//! The chip counts time from its own 32.768 kHz crystal and keeps running on
//! the board battery while the cabinet is off (the MV-1 board drawing shows
//! the D4990A, a 3.6 V battery and a 32.768 kHz crystal side by side,
//! single-source (MAME comment)). It is not clocked from the 24 MHz master
//! clock. \[1]
//!
//! On the MVS the chip's chip-select, output-enable and three parallel
//! command pins are tied high, so it always runs in **serial mode**: commands
//! arrive through the data input with the shift clock and are executed on the
//! strobe (MAME forces the five pins high at machine start; Geolith and
//! `FBNeo` model serial mode only; the neogeodev wiki says the parallel
//! command inputs are tied high, consensus). \[1]\[3]\[6]\[9]\[12]
//!
//! The chip holds three things:
//!
//! - a **4-bit command register**;
//! - a **48-bit shift register** holding one time record;
//! - the **time counter** (seconds through year) and a 15-stage binary
//!   divider that turns 32,768 Hz into 1 Hz. The 1 Hz output and the 64 Hz to
//!   4,096 Hz timing pulses are taps of that divider.
//!
//! In serial mode the command register and the shift register form one chain:
//!
//! ```text
//! DATA IN → cmd b3 → b2 → b1 → b0 → shift b47 → … → shift b0 → DATA OUT (in shift and time-set modes)
//! ```
//!
//! Every rising edge of CLK moves the command register one place (consensus).
//! The shift register moves only while the latched mode is "register shift"
//! (command 1); the bit that falls out of command bit 0 enters shift bit 47
//! (consensus: MAME, Geolith and `FBNeo` all take the new top bit from the
//! command register's low bit). A rising edge of STB executes the command
//! now in the command register. \[3]\[6]\[9]
//!
//! # Register / port map
//!
//! ```text
//! Address   Dir    Bits                                         Source
//! 380051    write  bit 0 DATA IN, bit 1 CLK, bit 2 STB           odd byte; S-NG-SYS output table
//! 320001    read   bit 6 TP (timing pulse), bit 7 DATA OUT        other bits: coins, service, slot sense (S-NG-MVS mvs.rs, S-NG-SYS)
//! ```
//!
//! Consensus on both addresses and all five bits (MAME's output decode and
//! input port, Geolith's handlers, `FBNeo`'s write and read). `FBNeo` also
//! sends writes at `3800D1` to the chip; MAME and Geolith decode only
//! `380051` (U-2454). \[1]\[7]\[9]\[10]
//!
//! ## Time record in the shift register
//!
//! ```text
//! bits    47..40      39..36  35..32     31..24    23..16     15..8       7..0
//! field   year (BCD)  month   weekday    day (BCD) hour (BCD) minute (BCD) second (BCD)
//!         00..99      1..12   0..6       01..31    00..23     00..59      00..59
//! ```
//!
//! The month is a plain binary nibble (1–12), not BCD; the weekday is 0–6
//! with Sunday 0. Bit 0 (the units of seconds) is shifted out first (consensus
//! across the three references; the wiki's calendar BIOS call returns the same
//! fields). \[3]\[6]\[9]\[12]
//!
//! ## Commands (executed on the rising edge of STB)
//!
//! ```text
//! code  name                       DATA OUT                TP                       other effect
//! 0     register hold              1 Hz                    unchanged (see quirk 6)  releases a time-set hold
//! 1     register shift             shift register bit 0    unchanged                shift register follows CLK; releases a hold
//! 2     time set and counter hold  shift register bit 0    unchanged                shift register → time counter; divider stages 10–15 held
//! 3     time read                  1 Hz                    unchanged                time counter → shift register; releases a hold
//! 4–7   TP = 64 / 256 / 2,048 / 4,096 Hz   unchanged       square wave, 50 % duty
//! 8–11  TP = 1 / 10 / 30 / 60 s interval   unchanged       interval timer reset and started
//! 12    interval flag reset         unchanged              interval output reset
//! 13    interval timer run          unchanged              interval timer runs
//! 14    interval timer stop         unchanged              interval timer stops, output kept
//! 15    test mode                   see quirk 9            see quirk 9              counters advance fast
//! ```
//!
//! Codes 0–11 consensus (all three references). Codes 12–14: MAME leaves them
//! unimplemented; Geolith and `FBNeo` model them (quirk 8). Code 15: only MAME
//! models it (quirk 9). \[2]\[3]\[6]\[9]
//!
//! # Behaviour and quirks
//!
//! 1. **Command latch.** The command register keeps shifting on every CLK
//!    rising edge in every mode, so the last four bits clocked before a
//!    strobe are the command (consensus). Writing a time therefore takes 52
//!    clocks: the 48 record bits, low bit first, then the four command bits
//!    (code 2), then STB. Reading takes a time-read strobe (code 3), then a
//!    shift strobe (code 1), then 48 clocks, sampling DATA OUT before each
//!    clock. The command code the strobe sees is the register's low nibble.
//!    \[3]\[6]\[9]
//! 2. **CLK and STB in the same write.** One byte write can change DATA IN,
//!    CLK and STB together. MAME applies them in the order data, clock,
//!    strobe, and shifts on every rising CLK whatever STB is, so a write that
//!    raises CLK and STB together shifts first and then executes the new
//!    command. Geolith and `FBNeo` execute the strobe first and shift only
//!    while STB is low after the write. Adopted: MAME's order (board
//!    reference for MVS-only parts, `single-source (MAME)`). The BIOS is not
//!    known to raise both at once. [U-2454] \[1]\[3]\[6]\[9]
//! 3. **Time counter.** Seconds 0–59, minutes 0–59, hours 0–23 (24-hour),
//!    then the day; the weekday counts 0–6 independently of the date; the
//!    day wraps at the month length; the month 1–12; the year 00–99. February
//!    has 29 days when the two-digit year is a multiple of four (Geolith; the
//!    intent of `FBNeo`'s table, which indexes it one month off: a defect, not
//!    adopted; MAME's framework calendar was not inspected). Adopted: the
//!    four-year rule, consensus of intent. \[6]\[9]
//! 4. **Time set holds the divider.** Command 2 copies the shift register
//!    into the counter and holds divider stages 10–15 (the 64 Hz stage and
//!    faster keep running). Commands 0, 1 and 3 release the hold; the first
//!    new second then arrives at the 64th 64 Hz step after the release,
//!    counting the step in progress as the first, so 63/64 s plus the rest of
//!    the current step (MAME and Geolith agree, consensus; `FBNeo` does not
//!    hold the divider at all, a simplification). This is the documented
//!    ±15.625 ms setting accuracy. \[3]\[6]\[9]
//! 5. **DATA OUT and the 1 Hz output.** In register hold and time read the
//!    pin carries the 1 Hz divider output; in shift and time set it carries
//!    shift register bit 0 (consensus). The phase differs: Geolith and
//!    `FBNeo` tie the 1 Hz square wave to the second boundary (low in the
//!    first half of each second, high in the second half); MAME restarts a
//!    1 Hz toggle at the strobe. Adopted: MAME (board reference), recorded as
//!    `single-source (MAME)`; MAME's own time-set release treats the divider
//!    as free-running, so its restart at the strobe is a research lead, not
//!    settled. [U-2453] \[3]\[6]\[9]
//! 6. **Timing pulse output (TP).** Commands 4–7 give a 50 % square wave;
//!    commands 8–11 select an interval. TP is a separate command group: hold,
//!    shift, time set and time read do not change it (MAME and Geolith; MAME
//!    adds that hold starts 64 Hz when TP was never set or when it cancels
//!    test mode). `FBNeo` switches TP to 64 Hz on every register hold. Phase:
//!    MAME restarts the square wave at the strobe; Geolith and `FBNeo` keep
//!    the divider's phase. Adopted: MAME (board reference). [U-2453] \[3]\[6]\[9]
//! 7. **Power-on state is battery state.** The chip runs from the battery
//!    while the board is off, so its command register, mode, TP selection,
//!    divider phase and time are whatever the last session left (Geolith's
//!    comment). The three models start differently: MAME with TP low and not
//!    toggling, Geolith with 4,096 Hz selected (what the BIOS calendar test
//!    leaves), `FBNeo` with 64 Hz. Contract for plan D8/D9: the full chip
//!    state (time, divider phase in crystal ticks, command register, mode, TP
//!    selection, interval timer) is part of the **sealed RTC seed**, an
//!    input of reproducible boot. Default seed when the user has none: the
//!    MAME start (all registers zero, TP low and idle, divider phase 0), with
//!    the time supplied by the frontend's seal, never read from the host
//!    clock inside `top-core`. [U-2453] \[3]\[6]\[9]
//! 8. **Interval modes.** MAME leaves codes 12–14 as no-ops and drives
//!    codes 8–11 as a square wave with half the interval as its half-period.
//!    Geolith runs an interval counter in 64 Hz steps, starts it at mid
//!    interval so TP is high first, sets TP high on code 12 until the next
//!    low phase, resets and runs the counter on 13 and stops it (keeping
//!    the level) on 14. `FBNeo` starts low, and its code 13 does not reset
//!    the counter. Adopted: MAME for codes 8–11 (board reference) and
//!    Geolith for 12–14 (the reference does not model them; Geolith is the
//!    model with the most behaviour). [U-2454] \[3]\[6]\[9]
//! 9. **Test mode (code 15).** MAME advances the counters at 8,192 Hz (its
//!    comment calls this untested) and forces DATA OUT active; Geolith and
//!    `FBNeo` ignore the command. Adopted: MAME, `single-source (MAME)`.
//!    [U-2454] \[3]\[6]\[9]
//! 10. **Exact schedule (plan D3).** The proposed MVS time unit is
//!     1/1,536,000,000 s. One master clock is 64 units and one crystal tick is
//!     46,875 units, so every divider edge falls on a whole unit:
//!
//!     ```text
//!     event                       crystal ticks   grid units        master clocks
//!     crystal tick                1               46,875            732.421875 (not whole)
//!     64 Hz step (interval clock) 512             24,000,000        375,000
//!     TP 64 Hz half-period        256             12,000,000        187,500
//!     TP 256 Hz half-period       64              3,000,000         46,875
//!     TP 2,048 Hz half-period     8               375,000           5,859.375 (not whole)
//!     TP 4,096 Hz half-period     4               187,500           2,929.6875 (not whole)
//!     1 Hz half-period            16,384          768,000,000       12,000,000
//!     second                      32,768          1,536,000,000     24,000,000
//!     ```
//!
//!     Geolith and `FBNeo` count the chip in 68000 cycles and so cannot place
//!     the 2,048 and 4,096 Hz edges exactly; Geolith's comment says so. On
//!     the grid the divider phase is a crystal-tick count since an origin
//!     fixed by the seed, and an edge's time is `origin + ticks × 46,875`.
//!     Edges MAME restarts at a strobe (quirks 5, 6) fall at the strobe's
//!     instant plus whole half-periods, also whole units. A 68000 read of
//!     `320001` samples TP and DATA OUT as they stand at the read's instant;
//!     the tie order between an RTC edge and a CPU access in the same unit is
//!     the M-NG family ADR's (plan phase 2), not this spec's. \[1]\[3]\[6]\[13]
//! 11. **BIOS use.** The MVS BIOS reads the calendar through its own routine
//!     and stores the BCD fields in work RAM (wiki, single-source). Which
//!     commands, clock widths and TP checks the BIOS issues at boot is an
//!     oracle task (I-NG-MVS1), not guessed here. \[12]
//!
//! # Known unknowns
//!
//! - [U-2453] — uPD4990A power-on state and output phases
//! - [U-2454] — uPD4990A serial edge cases, interval and test modes
//!
//! # References
//!
//! Pinned revisions are those in `docs/process/CLEAN-ROOM.md` (Neo Geo AES /
//! MVS cartridge row). Citations name behaviour; nothing is copied.
//!
//! 1. MAME `src/mame/snk/neogeo.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp`:
//!    board drawing with the calendar crystal 136–148, RTC output decode
//!    957–961, input port bits 1845–1853, serial-mode pins at machine start
//!    1597–1603, AES status bits 1887–1897.
//! 2. MAME `src/devices/machine/upd1990a.h` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/devices/machine/upd1990a.h:37,74-92,133`
//!    (32,768 Hz default clock, command codes).
//! 3. MAME `src/devices/machine/upd1990a.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/devices/machine/upd1990a.cpp`:
//!    serial-mode test 64–68, start state 74–114, hold release 136–151,
//!    strobe and commands 216–405 (hold 254–265, shift 267–283, time set
//!    285–320, time read 322–350, TP 352–375, interval control 377–381, test
//!    383–397), clock and shift 412–452, output pins 508–523.
//! 4. M-NG plan r2, decisions D3 (time units), D8 (state contracts) and D9
//!    (storage): <https://plans.paulo.dev/p/m-ng-neo-geo-aes-mvs-b5b38b21>.
//! 5. S-NG-SYS, [`super::board`] (clock tree, status registers, output table).
//! 6. Geolith `src/geo_rtc.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_rtc.c`:
//!    68000-cycle time base 40–44, register layout 50–59, power-on state
//!    183–237, read 239–251, commands 253–394, shift 396–407, calendar carry
//!    410–450, divider and outputs 452–506.
//! 7. Geolith `src/geo_m68k.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:835-848,1027-1031`
//!    (status A read with the RTC bits, RTC write).
//! 8. Geolith `src/geo.h` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.h:52-54`
//!    (system types).
//! 9. `FBNeo` `src/burn/drv/neogeo/neo_upd4990a.cpp` — `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_upd4990a.cpp`:
//!    start state 29–65, counters and month table 85–151, commands 166–260,
//!    shift 262–287, outputs 289–304.
//! 10. `FBNeo` `src/burn/drv/neogeo/neo_run.cpp` — `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp`:
//!     12 MHz time base 4330, RTC writes at `380051` and `3800D1` 2167–2171
//!     and 2191–2195, status A read 2077.
//! 11. `docs/process/CLEAN-ROOM.md`, "Existing emulators are the baseline".
//! 12. neogeodev wiki, pages "UPD4990" (revision of 2020-06-15) and
//!     "READ CALENDAR" (2016-10-09), <https://wiki.neogeodev.org/> — community
//!     documentation, `single-source`; read 2026-12-17 through a fetch summary.
//! 13. Plan M-NG phase 2 (family ADR): tie order inside one time unit.
//!
//! # Implementation (I-NG-MVS1, issue #881)
//!
//! [`Upd4990a`] is a lazy model: it holds no scheduled events. Every access
//! first brings the counter forward to the access instant, so the state is a
//! pure function of the seed and the timestamped writes, and a save at any cut
//! (including the middle of a serial transfer) restores to the same future.
//! The choices below fill what the references leave open; each is recorded
//! under its unknown and none is a hardware measurement.
//!
//! 12. **Instants.** All instants are ticks of the MVS grid (quirk 10). A
//!     calendar edge at tick `t` is visible to an access at `t` (the chip runs
//!     ahead of the 68000 effect, like the LSPC and the YM2610 in the family
//!     tie order). Counter seconds are counted at `phase + n × 1,536,000,000`;
//!     the seed carries the divider phase in crystal ticks. [U-2453]
//! 13. **Restarted waves.** The timing pulse, the interval wave and the 1 Hz
//!     output restart at the strobe that selects them and are **high for the
//!     first half-period** (no reference gives the first level). The 1 Hz
//!     output restarts at every strobe of command 0 or 3. [U-2453]
//! 14. **Time-set release.** The first second after a release arrives at the
//!     64th 64 Hz divider boundary strictly after the release, so a release on
//!     a boundary waits a full step (quirk 4). The divider boundaries are the
//!     crystal-aligned phase of the counter, not of the restarted waves.
//!     [U-2454]
//! 15. **Invalid time-set fields.** A field that is not valid BCD or is out of
//!     range loads as its minimum (seconds, minutes, hours, weekday and year
//!     0, day and month 1). A day above the month length wraps to 1 at the
//!     next day carry. The BIOS never writes such a value. [U-2454]
//! 16. **Commands 12 to 14.** Code 12 forces TP high until the interval wave's
//!     next falling edge; code 13 restarts the selected interval wave (no
//!     effect if none is selected); code 14 freezes TP at its current level.
//!     Selecting a frequency (codes 4 to 7) forgets the interval. Any strobe
//!     other than code 15 leaves test mode. In test mode the counter advances
//!     every 187,500 grid units (8,192 Hz) from the strobe and DATA OUT reads 1.
//!     [U-2454]
//! 17. **Warm reset.** The chip is on the battery, so a board reset changes
//!     nothing in it, including the three input pin levels and the command
//!     register. [U-2453]
//!
//! Provenance. Written 2026-12-17 by a research agent that read the references
//! above only as evidence. No reference-source file was copied. Scratch clones
//! were fetched at the pinned revisions and removed afterwards. No hardware
//! was measured; `hw-measured` appears nowhere. The implementation section was
//! written from this header alone.

use top_state::{pod_enum, pod_struct};
use top_time::civil::{CivilTime, ClockAct};

/// Proposed MVS time unit per second (plan D3): 1/1,536,000,000 s. The family
/// ADR allocates the domain and may change the figure. \[4]
pub const GRID_UNITS_PER_SECOND: u64 = 1_536_000_000;
/// Grid units per 24 MHz master clock. Derived from D3 and S-NG-SYS \[4]\[5].
pub const GRID_UNITS_PER_MCLK: u64 = 64;
/// Grid units per 32.768 kHz crystal tick. Derived from D3 \[4].
pub const GRID_UNITS_PER_RTC_TICK: u64 = 46_875;

/// Crystal ticks per second. Consensus with S-NG-SYS \[1]\[2].
pub const RTC_TICKS_PER_SECOND: u32 = super::board::RTC_CRYSTAL_HZ;
/// Crystal ticks per 64 Hz divider step (the interval timer clock and the
/// time-set resolution). Consensus (MAME, Geolith) \[3]\[6].
pub const RTC_TICKS_PER_64HZ_STEP: u32 = 512;

/// 68000 byte address of the calendar write port (odd byte). Consensus \[1]\[7]\[10].
pub const RTC_WRITE_PORT: u32 = 0x38_0051;
/// Write-port bit: serial data in. Consensus \[1]\[6]\[9].
pub const RTC_DATA_IN: u8 = 0x01;
/// Write-port bit: shift clock (acts on the rising edge). Consensus \[1]\[6]\[9].
pub const RTC_CLK: u8 = 0x02;
/// Write-port bit: strobe (executes the command on the rising edge). Consensus \[1]\[6]\[9].
pub const RTC_STB: u8 = 0x04;

/// 68000 byte address of the status byte carrying the calendar outputs. Consensus \[1]\[7].
pub const RTC_READ_PORT: u32 = 0x32_0001;
/// Read-port bit: timing pulse (TP). Consensus \[1]\[6]\[9].
pub const RTC_TP: u8 = 0x40;
/// Read-port bit: serial data out. Consensus \[1]\[6]\[9].
pub const RTC_DATA_OUT: u8 = 0x80;

/// Width of the command register in bits. Consensus \[3]\[6]\[9].
pub const COMMAND_BITS: u32 = 4;
/// Width of the shift register in bits (serial mode). Consensus \[3]\[6]\[9].
pub const SHIFT_REGISTER_BITS: u32 = 48;

/// Command: register hold (DATA OUT = 1 Hz). Consensus \[2]\[6]\[9].
pub const CMD_REGISTER_HOLD: u8 = 0x0;
/// Command: register shift (DATA OUT = shift register bit 0). Consensus \[2]\[6]\[9].
pub const CMD_REGISTER_SHIFT: u8 = 0x1;
/// Command: time set and counter hold. Consensus \[2]\[6]\[9].
pub const CMD_TIME_SET: u8 = 0x2;
/// Command: time read (DATA OUT = 1 Hz). Consensus \[2]\[6]\[9].
pub const CMD_TIME_READ: u8 = 0x3;
/// First timing-pulse frequency command (codes 4–7). Consensus \[2]\[6]\[9].
pub const CMD_TP_FREQUENCY_FIRST: u8 = 0x4;
/// First timing-pulse interval command (codes 8–11). Consensus \[2]\[6]\[9].
pub const CMD_TP_INTERVAL_FIRST: u8 = 0x8;
/// Command: interval output flag reset. Geolith and `FBNeo`; MAME no-op \[3]\[6]\[9].
pub const CMD_INTERVAL_FLAG_RESET: u8 = 0xC;
/// Command: interval timer run. Geolith and `FBNeo`; MAME no-op \[3]\[6]\[9].
pub const CMD_INTERVAL_RUN: u8 = 0xD;
/// Command: interval timer stop. Geolith and `FBNeo`; MAME no-op \[3]\[6]\[9].
pub const CMD_INTERVAL_STOP: u8 = 0xE;
/// Command: test mode. Single-source (MAME) \[3].
pub const CMD_TEST: u8 = 0xF;

/// Timing-pulse frequencies of commands 4–7, Hz. Consensus \[3]\[6]\[9].
pub const TP_FREQUENCIES_HZ: [u32; 4] = [64, 256, 2_048, 4_096];
/// Timing-pulse intervals of commands 8–11, seconds. Consensus \[3]\[6]\[9].
pub const TP_INTERVALS_S: [u32; 4] = [1, 10, 30, 60];

const _: () = {
    assert!(GRID_UNITS_PER_SECOND == super::board::MVS_MASTER_HZ as u64 * GRID_UNITS_PER_MCLK);
    assert!(GRID_UNITS_PER_SECOND == RTC_TICKS_PER_SECOND as u64 * GRID_UNITS_PER_RTC_TICK);
    assert!(RTC_TICKS_PER_SECOND == 64 * RTC_TICKS_PER_64HZ_STEP);
    assert!(COMMAND_BITS + SHIFT_REGISTER_BITS == 52);
    assert!(
        CMD_TP_FREQUENCY_FIRST as usize + TP_FREQUENCIES_HZ.len() == CMD_TP_INTERVAL_FIRST as usize
    );
    assert!(
        CMD_TP_INTERVAL_FIRST as usize + TP_INTERVALS_S.len() == CMD_INTERVAL_FLAG_RESET as usize
    );
};

const SECOND: u64 = GRID_UNITS_PER_SECOND;
/// Grid units of one 64 Hz divider step.
const STEP_64HZ: u64 = RTC_TICKS_PER_64HZ_STEP as u64 * GRID_UNITS_PER_RTC_TICK;
/// Grid units between counter seconds in test mode (8,192 Hz), quirk 16.
const TEST_PERIOD: u64 = SECOND / 8_192;
/// 64 Hz steps between a time-set release and the first new second, minus the
/// step in progress (quirk 4).
const STEPS_AFTER_RELEASE: u64 = 63;

/// The calendar fields of the time counter, binary (not BCD).
///
/// Ranges: year 0–99, month 1–12, weekday 0–6 (Sunday 0), day 1–31, hour
/// 0–23, minute and second 0–59.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Calendar {
    pub year: u8,
    pub month: u8,
    pub weekday: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

pod_struct!(Calendar {
    1 => year: u8 => 0..100, 2 => month: u8 => 1..13, 3 => weekday: u8 => 0..7,
    4 => day: u8 => 1..32, 5 => hour: u8 => 0..24, 6 => minute: u8 => 0..60,
    7 => second: u8 => 0..60,
});

impl Calendar {
    /// The smallest valid calendar: 00-01-01 00:00:00, weekday 0.
    pub const MIN: Self = Self {
        year: 0,
        month: 1,
        weekday: 0,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    };

    /// Days in `month` of the two-digit `year` (quirk 3: a multiple of four is leap).
    #[must_use]
    pub const fn month_len(month: u8, year: u8) -> u8 {
        match month {
            2 if year % 4 == 0 => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    /// The calendar of `date`. The chip keeps two digits of the year.
    #[must_use]
    pub fn new(date: CivilTime) -> Self {
        let date = date.civil();
        Self {
            year: small(u64::from(date.year % 100)),
            month: date.month,
            weekday: date.weekday,
            day: date.day,
            hour: date.hour,
            minute: date.minute,
            second: date.second,
        }
    }

    /// The 48-bit time record of the shift register (module header).
    #[must_use]
    pub fn to_record(self) -> u64 {
        let bcd = |v: u8| u64::from(v / 10) << 4 | u64::from(v % 10);
        bcd(self.second)
            | bcd(self.minute) << 8
            | bcd(self.hour) << 16
            | bcd(self.day) << 24
            | u64::from(self.weekday) << 32
            | u64::from(self.month) << 36
            | bcd(self.year) << 40
    }

    /// Load a 48-bit record; an invalid or out-of-range field takes its
    /// minimum (quirk 15).
    #[must_use]
    pub fn from_record(record: u64) -> Self {
        let bcd = |shift: u32, min: u8, max: u8| {
            let byte = (record >> shift).to_le_bytes()[0];
            let (tens, units) = (byte >> 4, byte & 15);
            let value = tens.wrapping_mul(10).wrapping_add(units);
            if tens > 9 || units > 9 || value < min || value > max {
                min
            } else {
                value
            }
        };
        let nibble = |shift: u32, min: u8, max: u8| {
            let value = (record >> shift).to_le_bytes()[0] & 15;
            if value < min || value > max {
                min
            } else {
                value
            }
        };
        Self {
            year: bcd(40, 0, 99),
            month: nibble(36, 1, 12),
            weekday: nibble(32, 0, 6),
            day: bcd(24, 1, 31),
            hour: bcd(16, 0, 23),
            minute: bcd(8, 0, 59),
            second: bcd(0, 0, 59),
        }
    }

    /// One second later (quirk 3). The weekday counts independently of the date.
    pub fn tick_second(&mut self) {
        self.second += 1;
        if self.second < 60 {
            return;
        }
        self.second = 0;
        self.minute += 1;
        if self.minute < 60 {
            return;
        }
        self.minute = 0;
        self.hour += 1;
        if self.hour < 24 {
            return;
        }
        self.hour = 0;
        self.weekday = (self.weekday + 1) % 7;
        if self.day < Self::month_len(self.month, self.year) {
            self.day += 1;
            return;
        }
        self.day = 1;
        if self.month < 12 {
            self.month += 1;
        } else {
            self.month = 1;
            self.year = (self.year + 1) % 100;
        }
    }

    /// `seconds` later, for the frontend's off-time advance of a retained cabinet.
    ///
    /// Matches repeated calls to [`Self::tick_second`] (quirk 3, including the
    /// four-year leap rule and first-carry wrap for an out-of-range day), in
    /// bounded time for arbitrarily large `seconds`.
    pub fn advance_seconds(&mut self, seconds: u64) {
        // 100 years contain 25 leap years (year % 4 == 0) and 75 common years.
        const DAYS_PER_CENTURY: u64 = 25 * 366 + 75 * 365;
        let secs_of_day =
            u64::from(self.second) + u64::from(self.minute) * 60 + u64::from(self.hour) * 3_600;
        let extra_days = seconds / 86_400;
        let rem_secs = secs_of_day + (seconds % 86_400);
        let mut days = extra_days.saturating_add(rem_secs / 86_400);
        let rem = rem_secs % 86_400;
        self.second = small(rem % 60);
        self.minute = small(rem / 60 % 60);
        self.hour = small(rem / 3_600);
        if days == 0 {
            return;
        }
        self.weekday = small((u64::from(self.weekday) + days % 7) % 7);
        // An invalid day past month_len wraps to 1 on the first day carry (quirk 15).
        let len = u64::from(Self::month_len(self.month, self.year));
        if u64::from(self.day) > len {
            self.day = 1;
            if self.month < 12 {
                self.month += 1;
            } else {
                self.month = 1;
                self.year = (self.year + 1) % 100;
            }
            days -= 1;
            if days == 0 {
                return;
            }
        }
        days %= DAYS_PER_CENTURY;
        while days > 0 {
            let len = u64::from(Self::month_len(self.month, self.year));
            let left = len - u64::from(self.day);
            if days <= left {
                self.day = small(u64::from(self.day) + days);
                break;
            }
            days -= left + 1;
            self.day = 1;
            if self.month < 12 {
                self.month += 1;
            } else {
                self.month = 1;
                self.year = (self.year + 1) % 100;
            }
        }
    }
}

/// The mode a strobe latched; it decides what DATA OUT carries and whether
/// the shift register follows CLK.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Mode {
    /// Command 0: register hold.
    Hold = 0,
    /// Command 1: register shift.
    Shift = 1,
    /// Command 2: time set and counter hold.
    TimeSet = 2,
    /// Command 3: time read.
    TimeRead = 3,
}

pod_enum!(Mode: u8 { Hold = 0, Shift = 1, TimeSet = 2, TimeRead = 3 });

/// What the timing-pulse pin does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PulseKind {
    /// Never selected: low.
    Idle = 0,
    /// A square wave restarted at a strobe.
    Wave = 1,
    /// Stopped by command 14 at a level.
    Frozen = 2,
}

pod_enum!(PulseKind: u8 { Idle = 0, Wave = 1, Frozen = 2 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Pulse {
    kind: PulseKind,
    /// Grid units of one half-period of the wave.
    half: u64,
    /// The strobe instant the wave restarted at.
    anchor: u64,
    /// The level a frozen pulse holds.
    level: bool,
    /// Command 12 forces TP high before this instant.
    forced_until: u64,
}

pod_struct!(Pulse {
    1 => kind: PulseKind, 2 => half: u64, 3 => anchor: u64, 4 => level: bool,
    5 => forced_until: u64,
});

impl Pulse {
    const IDLE: Self = Self {
        kind: PulseKind::Idle,
        half: 0,
        anchor: 0,
        level: false,
        forced_until: 0,
    };

    const fn wave(half: u64, anchor: u64) -> Self {
        Self {
            kind: PulseKind::Wave,
            half,
            anchor,
            level: false,
            forced_until: 0,
        }
    }

    fn level_at(self, at: u64) -> bool {
        match self.kind {
            PulseKind::Idle => false,
            PulseKind::Frozen => self.level,
            PulseKind::Wave => wave_high(at, self.anchor, self.half) || at < self.forced_until,
        }
    }

    /// The first falling edge strictly after `at`.
    fn next_fall(self, at: u64) -> u64 {
        let k = at.saturating_sub(self.anchor) / self.half;
        let j = if (k + 1) % 2 == 1 { k + 1 } else { k + 2 };
        self.anchor + j * self.half
    }

    fn valid(self, synced: u64) -> bool {
        match self.kind {
            PulseKind::Idle | PulseKind::Frozen => self.half == 0 && self.anchor == 0,
            PulseKind::Wave => self.anchor <= synced && Upd4990a::HALF_PERIODS.contains(&self.half),
        }
    }
}

/// A calendar field that is known to fit a byte.
fn small(value: u64) -> u8 {
    u8::try_from(value).expect("calendar field")
}

/// Square wave high in the first half-period after the restart (quirk 13).
const fn wave_high(at: u64, anchor: u64, half: u64) -> bool {
    at.saturating_sub(anchor) / half % 2 == 0
}

/// Boundaries `phase + n × period` in `(from, to]`.
const fn boundaries(from: u64, to: u64, period: u64, phase: u64) -> u64 {
    (to + period - phase) / period - (from + period - phase) / period
}

/// The uPD4990A in serial mode (module header; quirks 1 to 17).
///
/// The chip's whole state is plain data: it is the sealed RTC seed at the
/// start of a session and the `NGRT` state chunk during one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Upd4990a {
    calendar: Calendar,
    /// The 4-bit command register.
    command: u8,
    /// The 48-bit shift register.
    shift: u64,
    mode: Mode,
    /// Levels of DATA IN, CLK and STB after the last write (bits 0 to 2).
    pins: u8,
    /// A time set holds the divider: no seconds count (quirk 4).
    held: bool,
    test: bool,
    /// Second boundaries are `phase + n × 1,536,000,000` grid units.
    phase: u64,
    /// Test-mode boundaries are `test_phase + n × 187,500`.
    test_phase: u64,
    /// The instant the counter is accurate to.
    synced: u64,
    pulse: Pulse,
    /// 0 when no interval is selected, else the index of codes 8 to 11 plus one.
    interval: u8,
    /// The instant the 1 Hz output restarted at.
    one_hz: u64,
    /// Time sets (command 2) of the guest since power-on (ADR-0069 K3). The
    /// guest cannot read the count, and the battery does not keep it.
    date_writes: u64,
}

pod_struct!(Upd4990a {
    1 => calendar: Calendar, 2 => command: u8 => 0..16, 3 => shift: u64, 4 => mode: Mode,
    5 => pins: u8 => 0..8, 6 => held: bool, 7 => test: bool, 8 => phase: u64,
    9 => test_phase: u64, 10 => synced: u64, 11 => pulse: Pulse, 12 => interval: u8 => 0..5,
    13 => one_hz: u64, 14 => date_writes: u64,
});

/// The chip as `NGRT` v1 holds it, before the count of time sets. Files only.
#[derive(Clone, Copy, Debug)]
pub struct Upd4990aV1 {
    calendar: Calendar,
    command: u8,
    shift: u64,
    mode: Mode,
    pins: u8,
    held: bool,
    test: bool,
    phase: u64,
    test_phase: u64,
    synced: u64,
    pulse: Pulse,
    interval: u8,
    one_hz: u64,
}

pod_struct!(Upd4990aV1 {
    1 => calendar: Calendar, 2 => command: u8 => 0..16, 3 => shift: u64, 4 => mode: Mode,
    5 => pins: u8 => 0..8, 6 => held: bool, 7 => test: bool, 8 => phase: u64,
    9 => test_phase: u64, 10 => synced: u64, 11 => pulse: Pulse, 12 => interval: u8 => 0..5,
    13 => one_hz: u64,
});

impl From<Upd4990a> for Upd4990aV1 {
    fn from(chip: Upd4990a) -> Self {
        Self {
            calendar: chip.calendar,
            command: chip.command,
            shift: chip.shift,
            mode: chip.mode,
            pins: chip.pins,
            held: chip.held,
            test: chip.test,
            phase: chip.phase,
            test_phase: chip.test_phase,
            synced: chip.synced,
            pulse: chip.pulse,
            interval: chip.interval,
            one_hz: chip.one_hz,
        }
    }
}

impl From<Upd4990aV1> for Upd4990a {
    fn from(old: Upd4990aV1) -> Self {
        Self {
            calendar: old.calendar,
            command: old.command,
            shift: old.shift,
            mode: old.mode,
            pins: old.pins,
            held: old.held,
            test: old.test,
            phase: old.phase,
            test_phase: old.test_phase,
            synced: old.synced,
            pulse: old.pulse,
            interval: old.interval,
            one_hz: old.one_hz,
            date_writes: 0,
        }
    }
}

impl Upd4990a {
    /// The inert chip of a board that has none (the AES) and the default seed
    /// chip: registers zero, TP idle, divider phase 0, calendar [`Calendar::MIN`].
    #[must_use]
    pub fn inert() -> Self {
        Self::start(Calendar::MIN, 0)
    }

    /// Half-periods a restarted wave can have: TP 64, 256, 2,048 and 4,096 Hz
    /// and the intervals of 1, 10, 30 and 60 seconds.
    const HALF_PERIODS: [u64; 8] = [
        SECOND / 128,
        SECOND / 512,
        SECOND / 4_096,
        SECOND / 8_192,
        SECOND / 2,
        SECOND * 5,
        SECOND * 15,
        SECOND * 30,
    ];

    /// The start state of a session: MAME's power-on registers (quirk 7), the
    /// given time and the divider `phase_ticks` crystal ticks into a second.
    ///
    /// # Panics
    /// If the calendar is invalid or `phase_ticks` is not below 32,768.
    #[must_use]
    pub fn start(calendar: Calendar, phase_ticks: u32) -> Self {
        assert!(phase_ticks < RTC_TICKS_PER_SECOND);
        assert_eq!(Calendar::from_record(calendar.to_record()), calendar);
        let next_second = u64::from(RTC_TICKS_PER_SECOND - phase_ticks) * GRID_UNITS_PER_RTC_TICK;
        Self {
            calendar,
            command: 0,
            shift: 0,
            mode: Mode::Hold,
            pins: 0,
            held: false,
            test: false,
            phase: next_second % SECOND,
            test_phase: 0,
            synced: 0,
            pulse: Pulse::IDLE,
            interval: 0,
            one_hz: 0,
            date_writes: 0,
        }
    }

    /// Byte length of the durable battery snapshot produced by
    /// [`Self::to_battery_bytes`] (plan D9, ADR-0021 "Durable storage").
    pub const BATTERY_LEN: usize = 55;

    /// The divider phase expressed as crystal ticks since the last second
    /// boundary (`0..RTC_TICKS_PER_SECOND`), matching [`Self::start`].
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Result is reduced modulo RTC_TICKS_PER_SECOND (32,768).
    pub const fn phase_ticks(&self) -> u32 {
        if self.phase == 0 {
            0
        } else {
            (((SECOND - self.phase) / GRID_UNITS_PER_RTC_TICK) % RTC_TICKS_PER_SECOND as u64) as u32
        }
    }

    /// Advance the battery calendar by `seconds` of powered-off wall time
    /// without touching registers, divider phase or a held/test counter
    /// (ADR-0021 "Durable storage" rule 2, RTC quirk 3).
    pub fn advance_off_seconds(&mut self, seconds: u64) {
        if !self.held && !self.test {
            self.calendar.advance_seconds(seconds);
        }
    }

    /// Replace the date and begin a second, as a start with a given date does.
    /// The other registers stay (ADR-0069 S3).
    ///
    /// # Panics
    /// If the calendar is invalid.
    pub fn set_date(&mut self, calendar: Calendar) {
        assert_eq!(Calendar::from_record(calendar.to_record()), calendar);
        self.calendar = calendar;
        self.phase = 0;
    }

    /// Change the counter at `at`, as the player asked for it. The other
    /// registers stay. A second set begins now.
    pub fn change(&mut self, act: ClockAct, at: u64) {
        self.advance(at);
        match act {
            ClockAct::Set(date) => {
                self.set_date(Calendar::new(date));
                self.phase = at % SECOND;
                self.date_writes = self.date_writes.wrapping_add(1);
            }
            ClockAct::Advance(seconds) => self.advance_off_seconds(seconds),
        }
    }

    /// Capture the full battery-backed chip state at grid tick `at` as a
    /// canonical big-endian byte array (plan D9, RTC quirk 7).
    ///
    /// A copy is brought forward to `at` before encoding so the counter is
    /// current; session-relative anchors (`synced`, `one_hz`, `pulse.anchor`)
    /// are normalized to zero on reload so the chip satisfies `valid_at(0)`
    /// (so TP/1 Hz wave phase resets across cold boots).
    #[must_use]
    pub fn to_battery_bytes(&self, at: u64) -> [u8; Self::BATTERY_LEN] {
        let mut chip = *self;
        chip.advance(at);
        let forced_remaining = match chip.pulse.kind {
            PulseKind::Wave => chip.pulse.forced_until.saturating_sub(chip.synced),
            PulseKind::Idle | PulseKind::Frozen => 0,
        };
        let mut out = [0u8; Self::BATTERY_LEN];
        out[0] = chip.calendar.year;
        out[1] = chip.calendar.month;
        out[2] = chip.calendar.weekday;
        out[3] = chip.calendar.day;
        out[4] = chip.calendar.hour;
        out[5] = chip.calendar.minute;
        out[6] = chip.calendar.second;
        out[7] = chip.command;
        out[8..16].copy_from_slice(&chip.shift.to_be_bytes());
        out[16] = chip.mode as u8;
        out[17] = chip.pins;
        out[18] = u8::from(chip.held);
        out[19] = u8::from(chip.test);
        out[20..28].copy_from_slice(&chip.phase.to_be_bytes());
        out[28..36].copy_from_slice(&chip.test_phase.to_be_bytes());
        out[36] = chip.pulse.kind as u8;
        out[37..45].copy_from_slice(&chip.pulse.half.to_be_bytes());
        out[45] = u8::from(chip.pulse.level);
        out[46..54].copy_from_slice(&forced_remaining.to_be_bytes());
        out[54] = chip.interval;
        out
    }

    /// Decode and validate a durable battery snapshot into a tick-zero chip
    /// state that satisfies `valid_at(0)` and `synced() == 0`.
    ///
    /// Returns `None` if any field is out of range or internally inconsistent.
    #[must_use]
    pub fn from_battery_bytes(bytes: &[u8; Self::BATTERY_LEN]) -> Option<Self> {
        let u64_at = |start: usize| {
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&bytes[start..start + 8]);
            u64::from_be_bytes(raw)
        };
        let bool_at = |idx: usize| match bytes[idx] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        let calendar = Calendar {
            year: bytes[0],
            month: bytes[1],
            weekday: bytes[2],
            day: bytes[3],
            hour: bytes[4],
            minute: bytes[5],
            second: bytes[6],
        };
        if calendar.year >= 100
            || !(1..=12).contains(&calendar.month)
            || calendar.weekday >= 7
            || !(1..=31).contains(&calendar.day)
            || calendar.hour >= 24
            || calendar.minute >= 60
            || calendar.second >= 60
        {
            return None;
        }
        let command = bytes[7];
        if command >= 16 {
            return None;
        }
        let shift = u64_at(8);
        if shift >= (1u64 << SHIFT_REGISTER_BITS) {
            return None;
        }
        let mode = match bytes[16] {
            0 => Mode::Hold,
            1 => Mode::Shift,
            2 => Mode::TimeSet,
            3 => Mode::TimeRead,
            _ => return None,
        };
        let pins = bytes[17];
        if pins >= 8 {
            return None;
        }
        let held = bool_at(18)?;
        let test = bool_at(19)?;
        let phase = u64_at(20);
        let test_phase = u64_at(28);
        let pulse_kind = match bytes[36] {
            0 => PulseKind::Idle,
            1 => PulseKind::Wave,
            2 => PulseKind::Frozen,
            _ => return None,
        };
        let pulse_half = u64_at(37);
        let pulse_level = bool_at(45)?;
        let forced_remaining = u64_at(46);
        let interval = bytes[54];
        if interval >= 5 {
            return None;
        }
        if pulse_kind != PulseKind::Wave && forced_remaining != 0 {
            return None;
        }
        let chip = Self {
            calendar,
            command,
            shift,
            mode,
            pins,
            held,
            test,
            phase,
            test_phase,
            synced: 0,
            pulse: Pulse {
                kind: pulse_kind,
                half: pulse_half,
                anchor: 0,
                level: pulse_level,
                forced_until: forced_remaining,
            },
            interval,
            one_hz: 0,
            date_writes: 0,
        };
        chip.valid_at(0).then_some(chip)
    }

    /// Whether the state is consistent with a cut at grid tick `cut`.
    #[must_use]
    pub fn valid_at(&self, cut: u64) -> bool {
        self.synced <= cut
            && self.shift < 1 << SHIFT_REGISTER_BITS
            && self.phase < SECOND
            && self.test_phase < TEST_PERIOD
            && self.one_hz <= self.synced
            && self.pulse.valid(self.synced)
            && (self.interval == 0
                || self.pulse.kind != PulseKind::Wave
                || self.pulse.half == Self::HALF_PERIODS[3 + usize::from(self.interval)])
    }

    /// The counter, accurate to [`Self::synced`].
    #[must_use]
    pub const fn calendar(&self) -> Calendar {
        self.calendar
    }

    /// How many times the guest set the time since power-on.
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.date_writes
    }

    /// The instant the counter is accurate to.
    #[must_use]
    pub const fn synced(&self) -> u64 {
        self.synced
    }

    /// The shift register.
    #[must_use]
    pub const fn shift_register(&self) -> u64 {
        self.shift
    }

    /// The command register.
    #[must_use]
    pub const fn command(&self) -> u8 {
        self.command
    }

    /// The mode the last strobe latched.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Whether a time set holds the divider.
    #[must_use]
    pub const fn held(&self) -> bool {
        self.held
    }

    /// Whether test mode is on.
    #[must_use]
    pub const fn test_mode(&self) -> bool {
        self.test
    }

    /// The levels of DATA IN, CLK and STB after the last write.
    #[must_use]
    pub const fn pins(&self) -> u8 {
        self.pins
    }

    /// The timing-pulse output mode (idle, wave or frozen).
    #[must_use]
    pub const fn pulse_kind(&self) -> PulseKind {
        self.pulse.kind
    }

    /// Selected interval index (`0` when none, else `1..=4` for codes 8 to 11).
    #[must_use]
    pub const fn interval(&self) -> u8 {
        self.interval
    }

    /// Bring the counter forward to `at` (a no-op for an earlier instant).
    pub fn advance(&mut self, at: u64) {
        if at <= self.synced {
            return;
        }
        if !self.held {
            let (period, phase) = if self.test {
                (TEST_PERIOD, self.test_phase)
            } else {
                (SECOND, self.phase)
            };
            for _ in 0..boundaries(self.synced, at, period, phase) {
                self.calendar.tick_second();
            }
        }
        self.synced = at;
    }

    /// TP and DATA OUT as a read of `320001` at `at` sees them (bits 6 and 7).
    /// A pure function: a debugger peek and a bus read agree.
    #[must_use]
    pub fn read_bits(&self, at: u64) -> u8 {
        let at = at.max(self.synced);
        let data_out = self.test
            || match self.mode {
                Mode::Hold | Mode::TimeRead => wave_high(at, self.one_hz, SECOND / 2),
                Mode::Shift | Mode::TimeSet => self.shift & 1 != 0,
            };
        (u8::from(self.pulse.level_at(at)) * RTC_TP) | (u8::from(data_out) * RTC_DATA_OUT)
    }

    /// A 68000 byte write to the calendar port at `at`: data, then CLK, then STB
    /// (quirk 2).
    pub fn write(&mut self, byte: u8, at: u64) {
        self.advance(at);
        let before = self.pins;
        let pins = byte & (RTC_DATA_IN | RTC_CLK | RTC_STB);
        if pins & RTC_CLK != 0 && before & RTC_CLK == 0 {
            self.clock(pins & RTC_DATA_IN != 0);
        }
        if pins & RTC_STB != 0 && before & RTC_STB == 0 {
            self.strobe(at);
        }
        self.pins = pins;
    }

    /// One rising CLK edge (quirk 1).
    fn clock(&mut self, data: bool) {
        let leaving = self.command & 1;
        self.command = self.command >> 1 | u8::from(data) << (COMMAND_BITS - 1);
        if self.mode == Mode::Shift {
            self.shift = self.shift >> 1 | u64::from(leaving) << (SHIFT_REGISTER_BITS - 1);
        }
    }

    /// The next 64 Hz divider boundary strictly after `at`.
    fn next_step(&self, at: u64) -> u64 {
        let since = (at + STEP_64HZ - self.phase % STEP_64HZ) % STEP_64HZ;
        at + (STEP_64HZ - since)
    }

    /// Commands 0, 1 and 3 release a time-set hold (quirk 4).
    fn release(&mut self, at: u64) {
        if self.held {
            self.held = false;
            self.phase = (self.next_step(at) + STEPS_AFTER_RELEASE * STEP_64HZ) % SECOND;
        }
    }

    /// A rising STB edge at `at`: execute the command register.
    fn strobe(&mut self, at: u64) {
        let code = self.command;
        let was_test = self.test;
        if code != CMD_TEST {
            self.test = false;
        }
        match code {
            CMD_REGISTER_HOLD => {
                self.release(at);
                self.mode = Mode::Hold;
                self.one_hz = at;
                if was_test || self.pulse.kind == PulseKind::Idle {
                    self.interval = 0;
                    self.pulse = Pulse::wave(Self::HALF_PERIODS[0], at);
                }
            }
            CMD_REGISTER_SHIFT => {
                self.release(at);
                self.mode = Mode::Shift;
            }
            CMD_TIME_SET => {
                self.calendar = Calendar::from_record(self.shift);
                self.mode = Mode::TimeSet;
                self.held = true;
                self.date_writes = self.date_writes.wrapping_add(1);
            }
            CMD_TIME_READ => {
                self.release(at);
                self.shift = self.calendar.to_record();
                self.mode = Mode::TimeRead;
                self.one_hz = at;
            }
            4..=7 => {
                self.interval = 0;
                let half = Self::HALF_PERIODS[usize::from(code - CMD_TP_FREQUENCY_FIRST)];
                self.pulse = Pulse::wave(half, at);
            }
            8..=11 => {
                self.interval = code - CMD_TP_INTERVAL_FIRST + 1;
                self.pulse = Pulse::wave(Self::HALF_PERIODS[3 + usize::from(self.interval)], at);
            }
            CMD_INTERVAL_FLAG_RESET => match self.pulse.kind {
                PulseKind::Wave => self.pulse.forced_until = self.pulse.next_fall(at),
                PulseKind::Frozen => self.pulse.level = true,
                PulseKind::Idle => {}
            },
            CMD_INTERVAL_RUN => {
                if self.interval != 0 {
                    let half = Self::HALF_PERIODS[3 + usize::from(self.interval)];
                    self.pulse = Pulse::wave(half, at);
                }
            }
            CMD_INTERVAL_STOP => {
                if self.pulse.kind == PulseKind::Wave {
                    self.pulse = Pulse {
                        kind: PulseKind::Frozen,
                        level: self.pulse.level_at(at),
                        ..Pulse::IDLE
                    };
                }
            }
            _ => {
                self.test = true;
                self.test_phase = at % TEST_PERIOD;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every timing-pulse half-period is a whole number of grid units (plan D3).
    #[test]
    fn timing_pulse_edges_fall_on_whole_grid_units() {
        for hz in TP_FREQUENCIES_HZ {
            let edges_per_second = u64::from(hz) * 2;
            assert_eq!(GRID_UNITS_PER_SECOND % edges_per_second, 0, "{hz} Hz");
        }
        assert_eq!(GRID_UNITS_PER_SECOND / (2 * 4_096), 187_500);
    }

    /// The two fastest timing pulses do not fall on whole master clocks, which is
    /// why the calendar needs the finer grid.
    #[test]
    fn fast_timing_pulses_are_not_whole_master_clocks() {
        let mclk = u64::from(super::super::board::MVS_MASTER_HZ);
        assert_ne!(mclk % (2 * 2_048), 0);
        assert_ne!(mclk % (2 * 4_096), 0);
        assert_eq!(mclk % (2 * 256), 0);
    }

    /// One 64 Hz step is 375,000 master clocks and 24,000,000 grid units.
    #[test]
    fn divider_step_lengths() {
        let step = u64::from(RTC_TICKS_PER_64HZ_STEP) * GRID_UNITS_PER_RTC_TICK;
        assert_eq!(step, 24_000_000);
        assert_eq!(step / GRID_UNITS_PER_MCLK, 375_000);
    }

    #[test]
    fn advance_seconds_matches_tick_second_across_boundaries_and_centuries() {
        let cases = [
            Calendar {
                year: 0,
                month: 2,
                weekday: 2,
                day: 28,
                hour: 23,
                minute: 59,
                second: 50,
            },
            Calendar {
                year: 1,
                month: 2,
                weekday: 3,
                day: 28,
                hour: 23,
                minute: 59,
                second: 50,
            },
            Calendar {
                year: 99,
                month: 12,
                weekday: 5,
                day: 31,
                hour: 23,
                minute: 59,
                second: 50,
            },
            Calendar {
                year: 0,
                month: 2,
                weekday: 0,
                day: 31,
                hour: 23,
                minute: 59,
                second: 55,
            },
        ];
        for start in cases {
            for delta in [0u64, 1, 10, 60, 3_600, 86_400, 86_400 * 3] {
                let mut fast = start;
                fast.advance_seconds(delta);
                let mut slow = start;
                for _ in 0..delta {
                    slow.tick_second();
                }
                assert_eq!(fast, slow, "start={start:?} delta={delta}");
            }
        }
        // Full 100-year cycle (25 leap + 75 common = 36,525 days): date repeats,
        // weekday shifts by 36,525 % 7 == 6.
        let mut century = Calendar::MIN;
        century.advance_seconds((25 * 366 + 75 * 365) * 86_400);
        assert_eq!(century.year, 0);
        assert_eq!(century.month, 1);
        assert_eq!(century.day, 1);
        assert_eq!(century.weekday, 6);
    }

    #[test]
    fn battery_snapshot_round_trips_and_validates_fields() {
        let cal = Calendar {
            year: 26,
            month: 12,
            weekday: 5,
            day: 18,
            hour: 23,
            minute: 45,
            second: 12,
        };
        let mut chip = Upd4990a::start(cal, 1_234);
        assert_eq!(chip.phase_ticks(), 1_234);
        // Select 4,096 Hz TP wave and advance two seconds.
        let mut wire = Wire::new(chip, 0);
        wire.command(CMD_TP_FREQUENCY_FIRST + 3);
        wire.idle_until(2 * GRID_UNITS_PER_SECOND);
        chip = wire.chip;

        let raw = chip.to_battery_bytes(2 * GRID_UNITS_PER_SECOND);
        let restored = Upd4990a::from_battery_bytes(&raw).expect("valid battery snapshot");
        assert_eq!(restored.synced(), 0);
        assert!(restored.valid_at(0));
        assert_eq!(restored.calendar(), chip.calendar());
        assert_eq!(restored.command(), chip.command());
        assert_eq!(restored.mode(), chip.mode());
        assert_eq!(restored.phase_ticks(), chip.phase_ticks());

        // Reject invalid bytes across key fields.
        for (idx, val) in [
            (0usize, 100u8),
            (1, 0),
            (2, 7),
            (3, 0),
            (4, 24),
            (5, 60),
            (6, 60),
            (7, 16),
            (16, 4),
            (17, 8),
            (18, 2),
            (19, 2),
            (36, 3),
            (45, 2),
            (54, 5),
        ] {
            let mut bad = raw;
            bad[idx] = val;
            assert_eq!(Upd4990a::from_battery_bytes(&bad), None, "idx={idx}");
        }

        // advance_off_seconds respects held mode.
        let mut held = restored;
        held.held = true;
        let before = held.calendar();
        held.advance_off_seconds(3_600);
        assert_eq!(held.calendar(), before);
    }

    /// A driver that plays the serial protocol the way the BIOS does: data,
    /// then a CLK pulse, then an STB pulse, one write per step.
    struct Wire {
        chip: Upd4990a,
        at: u64,
        /// The instant of the last STB rising edge.
        strobed: u64,
        log: alloc::vec::Vec<(u8, u64)>,
    }

    impl Wire {
        const STEP: u64 = 1_000;

        fn new(chip: Upd4990a, at: u64) -> Self {
            Self {
                chip,
                at,
                strobed: 0,
                log: alloc::vec::Vec::new(),
            }
        }

        fn put(&mut self, byte: u8) {
            self.log.push((byte, self.at));
            self.chip.write(byte, self.at);
            self.at += Self::STEP;
        }

        fn clock(&mut self, data: bool) {
            let data = u8::from(data);
            self.put(data);
            self.put(data | RTC_CLK);
            self.put(data);
        }

        fn strobe(&mut self) {
            self.strobed = self.at;
            self.put(RTC_STB);
            self.put(0);
        }

        fn command(&mut self, code: u8) {
            for bit in 0..COMMAND_BITS {
                self.clock(code >> bit & 1 != 0);
            }
            self.strobe();
        }

        /// The BIOS write sequence: shift mode, 48 record bits, command 2.
        fn set_time(&mut self, calendar: Calendar) {
            self.command(CMD_REGISTER_SHIFT);
            let record = calendar.to_record();
            for bit in 0..SHIFT_REGISTER_BITS {
                self.clock(record >> bit & 1 != 0);
            }
            for bit in 0..COMMAND_BITS {
                self.clock(CMD_TIME_SET >> bit & 1 != 0);
            }
            self.strobe();
        }

        /// The BIOS read sequence: time read, shift mode, then sample DATA OUT
        /// before each of 48 clocks.
        fn read_time(&mut self) -> Calendar {
            self.command(CMD_TIME_READ);
            self.command(CMD_REGISTER_SHIFT);
            let mut record = 0u64;
            for bit in 0..SHIFT_REGISTER_BITS {
                let out = self.chip.read_bits(self.at) & RTC_DATA_OUT != 0;
                record |= u64::from(out) << bit;
                self.clock(false);
            }
            Calendar::from_record(record)
        }

        /// Idle until `at`, then a harmless write so the chip catches up.
        fn idle_until(&mut self, at: u64) {
            self.at = at;
            self.put(0);
        }

        fn tp(&self) -> bool {
            self.chip.read_bits(self.at) & RTC_TP != 0
        }
    }

    fn y2k_eve() -> Calendar {
        Calendar {
            year: 99,
            month: 12,
            weekday: 5,
            day: 31,
            hour: 23,
            minute: 59,
            second: 58,
        }
    }

    #[test]
    fn the_calendar_follows_the_four_year_rule_and_a_free_weekday() {
        let mut c = Calendar {
            year: 24,
            month: 2,
            weekday: 4,
            day: 28,
            hour: 23,
            minute: 59,
            second: 59,
        };
        c.tick_second();
        assert_eq!((c.month, c.day, c.weekday), (2, 29, 5), "24 is a leap year");
        c.advance_seconds(86_400);
        assert_eq!((c.month, c.day, c.weekday), (3, 1, 6));
        let mut c = Calendar {
            year: 25,
            month: 2,
            day: 28,
            ..c
        };
        c.advance_seconds(86_400);
        assert_eq!((c.month, c.day), (3, 1), "25 is not");
        let mut c = y2k_eve();
        c.advance_seconds(2);
        assert_eq!(
            c,
            Calendar {
                year: 0,
                month: 1,
                weekday: 6,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0
            }
        );
    }

    #[test]
    fn the_record_is_bcd_with_a_binary_month_and_loads_invalid_fields_as_minimums() {
        let c = y2k_eve();
        assert_eq!(c.to_record(), 0x99_C5_31_23_59_58);
        assert_eq!(Calendar::from_record(c.to_record()), c);
        // A bad BCD nibble, a month of 13, a weekday of 7, hour 24, day 0.
        let bad = 0x9A_D7_00_24_60_5F_u64;
        assert_eq!(
            Calendar::from_record(bad),
            Calendar {
                year: 0,
                month: 1,
                weekday: 0,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0
            }
        );
    }

    #[test]
    fn a_date_gives_the_two_digit_calendar() {
        let epoch = Calendar::new(CivilTime::MIN);
        assert_eq!(
            (epoch.year, epoch.month, epoch.day, epoch.weekday),
            (70, 1, 1, 4)
        );
        let leap_day = Calendar::new(CivilTime::new(951_782_400 + 3_661).unwrap());
        assert_eq!(
            leap_day,
            Calendar {
                year: 0,
                month: 2,
                weekday: 2,
                day: 29,
                hour: 1,
                minute: 1,
                second: 1
            }
        );
    }

    #[test]
    fn only_a_time_set_of_the_guest_counts_as_a_date_write() {
        let mut wire = Wire::new(Upd4990a::inert(), 0);
        wire.read_time();
        wire.at += 5 * SECOND;
        wire.chip.advance(wire.at);
        assert_eq!(wire.chip.date_writes(), 0);
        wire.set_time(y2k_eve());
        // The same date again is a write too.
        wire.set_time(y2k_eve());
        assert_eq!(wire.chip.date_writes(), 2);
        let kept = Upd4990a::from_battery_bytes(&wire.chip.to_battery_bytes(wire.at)).unwrap();
        assert_eq!(kept.date_writes(), 0);
    }

    #[test]
    fn a_new_date_keeps_the_other_registers() {
        let mut wire = Wire::new(Upd4990a::start(y2k_eve(), 12_345), 0);
        wire.read_time();
        let before = wire.chip;
        let mut chip = before;
        chip.set_date(Calendar::MIN);
        assert_eq!((chip.calendar(), chip.phase_ticks()), (Calendar::MIN, 0));
        assert_eq!(chip.shift_register(), before.shift_register());
        assert_eq!(
            (chip.command(), chip.mode()),
            (before.command(), before.mode())
        );
        let mut new = Upd4990a::inert();
        new.set_date(y2k_eve());
        assert_eq!(new, Upd4990a::start(y2k_eve(), 0));
    }

    #[test]
    fn a_time_set_then_a_time_read_returns_the_time_over_the_serial_wire() {
        let mut wire = Wire::new(Upd4990a::inert(), 0);
        wire.set_time(y2k_eve());
        assert!(wire.chip.held());
        assert_eq!(wire.chip.calendar(), y2k_eve());
        // While held nothing counts, however long the BIOS takes.
        wire.at += 5 * SECOND;
        assert_eq!(wire.read_time(), y2k_eve());
    }

    #[test]
    fn the_first_second_after_a_release_comes_on_the_sixty_fourth_step() {
        let mut chip = Upd4990a::inert();
        chip.advance(10);
        let mut wire = Wire::new(chip, 10);
        wire.set_time(y2k_eve());
        wire.command(CMD_REGISTER_HOLD);
        // The release strobe is the last write of `command` before its clear.
        let release = wire.strobed;
        let step = release - release % STEP_64HZ + STEP_64HZ;
        let first = step + 63 * STEP_64HZ;
        let mut before = wire.chip;
        before.advance(first - 1);
        assert_eq!(before.calendar().second, 58);
        let mut on = wire.chip;
        on.advance(first);
        assert_eq!(on.calendar().second, 59);
        on.advance(first + SECOND - 1);
        assert_eq!(on.calendar().second, 59);
        on.advance(first + SECOND);
        assert_eq!(on.calendar().second, 0, "59 s then the minute carries");
        assert_eq!(on.calendar().minute, 0);
    }

    #[test]
    fn the_divider_phase_of_the_seed_places_the_counter_seconds() {
        let start = Calendar::MIN;
        // 100 crystal ticks into a second: the first carry after 32,668 ticks.
        let mut chip = Upd4990a::start(start, 100);
        let first = u64::from(RTC_TICKS_PER_SECOND - 100) * GRID_UNITS_PER_RTC_TICK;
        chip.advance(first - 1);
        assert_eq!(chip.calendar().second, 0);
        chip.advance(first);
        assert_eq!(chip.calendar().second, 1);
        chip.advance(first + 3 * SECOND);
        assert_eq!(chip.calendar().second, 4);
        // Phase 0 means a boundary was just passed: a whole second to the next.
        let mut chip = Upd4990a::start(start, 0);
        chip.advance(SECOND - 1);
        assert_eq!(chip.calendar().second, 0);
        chip.advance(SECOND);
        assert_eq!(chip.calendar().second, 1);
    }

    #[test]
    fn timing_pulse_frequencies_toggle_on_whole_grid_units() {
        let mut wire = Wire::new(Upd4990a::inert(), 0);
        assert!(!wire.tp(), "TP is low until a command selects it");
        wire.command(CMD_TP_FREQUENCY_FIRST + 3); // 4,096 Hz
        let at = wire.strobed;
        let half = SECOND / 8_192;
        for (offset, high) in [(0, true), (half - 1, true), (half, false), (2 * half, true)] {
            wire.at = at + offset;
            assert_eq!(wire.tp(), high, "{offset}");
        }
        wire.command(CMD_TP_FREQUENCY_FIRST); // 64 Hz
        let at = wire.strobed;
        wire.at = at + SECOND / 128 - 1;
        assert!(wire.tp());
        wire.at = at + SECOND / 128;
        assert!(!wire.tp());
    }

    #[test]
    fn a_register_hold_starts_the_64_hz_pulse_when_none_was_selected() {
        let mut wire = Wire::new(Upd4990a::inert(), 0);
        wire.command(CMD_REGISTER_HOLD);
        let at = wire.strobed;
        wire.at = at + SECOND / 128;
        assert!(!wire.tp());
        wire.at = at + SECOND / 64;
        assert!(wire.tp());
        // A later selection is kept by a hold.
        wire.command(CMD_TP_FREQUENCY_FIRST + 1);
        wire.command(CMD_REGISTER_HOLD);
        let at = wire.strobed;
        wire.at = at;
        assert!(wire.tp());
        wire.at = at + SECOND / 512;
        assert!(!wire.tp(), "256 Hz, not 64 Hz");
    }

    #[test]
    fn data_out_is_a_one_hertz_wave_in_hold_and_read_and_the_register_bit_in_shift() {
        let mut wire = Wire::new(Upd4990a::inert(), 0);
        wire.command(CMD_REGISTER_HOLD);
        let at = wire.strobed;
        wire.at = at + SECOND / 2 - 1;
        assert_eq!(wire.chip.read_bits(wire.at) & RTC_DATA_OUT, RTC_DATA_OUT);
        wire.at = at + SECOND / 2;
        assert_eq!(wire.chip.read_bits(wire.at) & RTC_DATA_OUT, 0);
        wire.command(CMD_REGISTER_SHIFT);
        assert_eq!(
            wire.chip.read_bits(wire.at) & RTC_DATA_OUT,
            0,
            "shift bit 0 is 0"
        );
    }

    #[test]
    fn interval_codes_run_stop_and_force_the_pulse() {
        let mut wire = Wire::new(Upd4990a::inert(), 0);
        wire.command(CMD_TP_INTERVAL_FIRST); // 1 s: half-period 0.5 s
        let at = wire.strobed;
        wire.at = at + SECOND / 2;
        assert!(!wire.tp());
        // Code 12 holds TP high until the wave's next falling edge.
        wire.command(CMD_INTERVAL_FLAG_RESET);
        assert!(wire.chip.read_bits(wire.strobed) & RTC_TP != 0);
        wire.at = at + SECOND * 3 / 2 - 1;
        assert!(wire.tp(), "forced through the low phase");
        wire.at = at + SECOND * 3 / 2;
        assert!(!wire.tp());
        // Code 14 keeps the level it stops at.
        wire.command(CMD_INTERVAL_STOP);
        let stopped = wire.chip.read_bits(wire.strobed) & RTC_TP;
        wire.at += 100 * SECOND;
        assert_eq!(wire.chip.read_bits(wire.at) & RTC_TP, stopped);
        // Code 13 restarts the selected interval, high first.
        wire.command(CMD_INTERVAL_RUN);
        wire.at = wire.strobed;
        assert!(wire.tp());
        wire.at += SECOND / 2;
        assert!(!wire.tp());
    }

    #[test]
    fn test_mode_counts_at_8192_hz_and_forces_data_out_until_the_next_command() {
        let mut wire = Wire::new(Upd4990a::inert(), 0);
        wire.command(CMD_TEST);
        assert!(wire.chip.test_mode());
        let at = wire.strobed;
        wire.idle_until(at + 3 * TEST_PERIOD);
        assert_eq!(wire.chip.calendar().second, 3);
        assert_eq!(wire.chip.read_bits(at) & RTC_DATA_OUT, RTC_DATA_OUT);
        wire.command(CMD_REGISTER_HOLD);
        assert!(!wire.chip.test_mode());
        let after = wire.strobed;
        // Leaving test mode starts the 64 Hz pulse (quirk 6) and the counter is
        // back on the one-second divider.
        assert!(wire.chip.read_bits(after) & RTC_TP != 0);
        let seconds = wire.chip.calendar().second;
        wire.idle_until(after + SECOND / 2);
        assert_eq!(wire.chip.calendar().second, seconds);
    }

    #[test]
    fn a_write_that_raises_clk_and_stb_shifts_first_and_then_executes() {
        let mut chip = Upd4990a::inert();
        // Code 9 (interval 10 s) is bits 1, 0, 0, 1 low bit first. Clock the
        // first three, then raise data, CLK and STB in one write.
        for (n, bit) in [1u8, 0, 0].into_iter().enumerate() {
            let at = 100 * n as u64;
            chip.write(bit, at);
            chip.write(bit | RTC_CLK, at + 1);
            chip.write(bit, at + 2);
        }
        chip.write(RTC_DATA_IN | RTC_CLK | RTC_STB, 1_000);
        assert_eq!(chip.command(), 9);
        assert!(chip.read_bits(1_000) & RTC_TP != 0);
        assert_eq!(chip.read_bits(1_000 + 5 * SECOND) & RTC_TP, 0);
    }

    #[test]
    fn a_save_in_the_middle_of_a_serial_transfer_resumes_to_the_same_chip() {
        let seed = Upd4990a::start(y2k_eve(), 12_345);
        let mut wire = Wire::new(seed, 7);
        wire.set_time(Calendar::new(CivilTime::new(1_000_000_000).unwrap()));
        wire.at += 3 * SECOND;
        let read = wire.read_time();
        // The time set held the divider through the idle gap, so no second passed.
        assert_eq!(read, Calendar::new(CivilTime::new(1_000_000_000).unwrap()));
        let (script, end) = (wire.log.clone(), wire.chip);
        // The same writes from the same seed give the same chip: replay is exact.
        let mut replay = seed;
        for &(byte, at) in &script {
            replay.write(byte, at);
        }
        assert_eq!(replay, end);
        // Copy the chip after every write (the state a save restores) and finish
        // the transfer on the copy: always the same end state.
        let mut live = seed;
        for (done, &(byte, at)) in script.iter().enumerate() {
            let mut restored = live;
            assert!(restored.valid_at(at));
            for &(byte, at) in &script[done..] {
                restored.write(byte, at);
            }
            assert_eq!(restored, end, "cut after write {done}");
            live.write(byte, at);
        }
    }

    #[test]
    fn the_player_changes_the_counter_of_a_running_machine() {
        let mut wire = Wire::new(Upd4990a::start(y2k_eve(), 12_345), 0);
        wire.read_time();
        let at = wire.at + 5 * SECOND + 123;
        let mut chip = wire.chip;
        let date = CivilTime::new(1_000_000_000).unwrap();
        chip.change(ClockAct::Set(date), at);
        assert!(chip.valid_at(at));
        assert_eq!(chip.date_writes(), 1);
        assert_eq!(chip.shift_register(), wire.chip.shift_register());
        chip.advance(at + SECOND - 1);
        assert_eq!(chip.calendar(), Calendar::new(date));
        chip.advance(at + SECOND);
        assert_eq!(
            chip.calendar(),
            Calendar::new(CivilTime::new(1_000_000_001).unwrap())
        );
        chip.change(ClockAct::Advance(86_400), at + SECOND);
        assert_eq!(
            chip.calendar(),
            Calendar::new(CivilTime::new(1_000_086_401).unwrap())
        );
        assert_eq!(chip.date_writes(), 1);

        // While the guest holds the counter to set it, no time passes.
        wire.set_time(y2k_eve());
        let mut held = wire.chip;
        if held.held() {
            held.change(ClockAct::Advance(100), wire.at);
            assert_eq!(held.calendar(), y2k_eve());
        }
    }
}
