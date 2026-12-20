// SPDX-License-Identifier: MPL-2.0
//! Game Boy divider and timer — SM83 system counter, DIV and TIMA.
//!
//! # Used in
//!
//! DMG 0/A/B/C, MGB, SGB/SGB2, CGB 0–E in either compatibility mode,
//! and the later AGB host profile. \[1]\[2]
//!
//! # Overview
//!
//! A free-running divider supplies the visible DIV byte, the programmable
//! timer, the serial clock and the APU frame-sequencer clock. The timer
//! raises IF bit 2 ($0050 vector) independently of IE and IME. The board
//! timestamps divider transitions and register strobes in CPU T-cycles. \[1]\[2]\[3]
//!
//! # Register / port map
//!
//! ```text
//! Address  Register  Read                        Write
//! FF04     DIV       Counter bits 15:8           Clear whole counter, any data
//! FF05     TIMA      Current timer count         Counter byte, subject to reload
//! FF06     TMA       Reload byte                 Reload byte
//! FF07     TAC       $F8 | control bits 2:0      2 enable, 1:0 divider tap
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Counting** (consensus \[1]\[2]\[3]). Use a wrapping 16-bit phase in CPU
//!    T-cycle units. A board that advances by M-cycles advances the phase by
//!    four and must retain the phase of writes and reloads. TIMA increments once
//!    on the selected divider bit's falling edge when enabled. TAC writes
//!    never rephase the divider. At double speed all these periods are unchanged
//!    in CPU T-cycles and take half the elapsed crystal time.
//!
//!    ```text
//!    TAC[1:0]  Tap (T-cycle units)  T-cycles / increment  Hz at 4,194,304 T/s
//!    00        9                    1024                   4096
//!    01        3                      16                 262144
//!    10        5                      64                  65536
//!    11        7                     256                  16384
//!    ```
//!
//! 2. **Register-induced edges.** For a DIV write, evaluate falling edges from
//!    old phase to zero, including TIMA if enabled, serial, and APU (bit 12
//!    normal, bit 13 double). A TAC write that switches an enabled timer from
//!    a high tap to a low tap also ticks once. On monochrome hardware the
//!    falling edge of the enabled signal itself can tick when disabling with
//!    the old tap high. On CGB, Pan Docs places the enable gate after edge
//!    detection, so disabling does not tick. Enabling while changing a high
//!    tap to a low tap can be unit-dependent. The SameBoy baseline uses the
//!    monochrome rule across families, including no disabled-to-enabled glitch.
//!    Use that CGB/AGB fallback (single-source (SameBoy)) pending U-2043. \[1]\[2]
//!
//! 3. **Overflow** (consensus for visible reload and IRQ delay \[1]\[2]\[3]).
//!    A tick taking TIMA from $FF to $00 opens the pending interval at T0.
//!    TIMA reads $00 until T0 + 4 T. At T0 + 4 T it takes TMA and raises IF bit
//!    2. A TIMA write in the pending interval stores the written byte and
//!    cancels both reload and request. A TIMA write in the reload M-cycle
//!    loses to the reload. A TMA write in that M-cycle changes both registers.
//!    A TMA write while pending updates the byte that will reload. A plain
//!    TIMA write cannot trigger overflow. Follow the Pan Docs circuit account
//!    for cancellation. SameBoy stages TMA at overflow and masks the pending
//!    read to zero, but its TIMA write path does not clear the pending IRQ.
//!    The remaining subcycle collisions belong to U-2043 and U-2007. \[1]\[2]
//!
//! 4. **STOP, HALT and speed changes** (single-source (SameBoy) for transition
//!    timing \[2]\[4]). A real STOP entry or speed-switch DIV reset uses the
//!    same falling-edge evaluation as the DIV write, then holds or advances
//!    the divider according to the board's clock gates. Ordinary HALT keeps
//!    the divider running. True STOP freezes it at zero until wake. The
//!    SameBoy IME-clear wake path holds reset four additional CPU T-cycles.
//!    Keep the reload phase and shared tap levels through the switch boundary.
//!    See `top-sm83` §§8–9 for W/P/K, the pause and the speed transition.
//!
//! # Known unknowns
//!
//! - U-2043 — Color TAC races and phase-level timer write collisions.
//! - U-2000/U-2001/U-2007 — STOP clock gating, speed transition, and board strobe phase.
//!
//! # References
//!
//! 1. gbdev, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b)
//!    at `728441ad545534989550d3f6c39782af43800b3b`,
//!    `src/Timer_and_Divider_Registers.md:3–64`, `src/Timer_Obscure_Behaviour.md:29–107`.
//! 2. Lior Halphon, [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    at `ea667ad79aa28409f034b1fd6da7304e1844750d`, `Core/timing.c:194–213,271–323,472–520,563–583`,
//!    `Core/memory.c:625–628,669–675,1495–1511,1583–1589`, `Core/sm83_cpu.c:357–453,1610–1627`.
//! 3. mGBA authors, [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195)
//!    at `568c431e0dbd32c1a1ef24230a423d6414178195`, `src/gb/timer.c:17–119`,
//!    `src/gb/io.c:392–420`.
//! 4. TopEmu, `crates/top-sm83/src/lib.rs:455–514,563–604` at
//!    `c6937599426ce93e17dc3c64116220601f5ec503`.
