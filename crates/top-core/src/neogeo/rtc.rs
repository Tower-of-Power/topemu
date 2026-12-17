// SPDX-License-Identifier: MPL-2.0
//! NEC uPD4990A serial calendar clock on the Neo Geo MVS boards.
//!
//! This is the calendar part of the S-NG-MVS specification (issue #845, plan
//! M-NG phase 1). It is a specification only: this module holds the header
//! and cited constants, no behaviour. The rest of S-NG-MVS lives in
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
//! Provenance. Written 2026-12-17 by a research agent that read the references
//! above only as evidence. No reference-source file was copied. Scratch clones
//! were fetched at the pinned revisions and removed afterwards. No hardware
//! was measured; `hw-measured` appears nowhere.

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
}
