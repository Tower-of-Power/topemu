// SPDX-License-Identifier: MPL-2.0
//! Game Boy serial I/O — SM83 SB, SC and link-port signals.
//!
//! # Used in
//!
//! DMG, MGB, SGB/SGB2 and CGB 0–E, plus the later AGB compatibility host.
//! SGB has the registers internally. The original SGB has no external link
//! jack, while SGB2 exposes one. \[1]\[2]
//!
//! # Overview
//!
//! An eight-bit bidirectional shift register sends its most significant bit
//! first with a locally generated clock or an incoming clock. A board
//! endpoint exchanges the outgoing and incoming bit at a timestamped clock
//! event. Pair scheduling, electrical link timing, IR and the Printer
//! protocol belong to R-LINK (#769). \[1]\[3]
//!
//! # Register / port map
//!
//! ```text
//! Address  Register  Read                           Write
//! FF01     SB        Live 8-bit shift register      Replace the live byte
//! FF02     SC        $7E | (control & $81), mono    7 arm, 0 internal clock
//! FF02     SC        $7C | (control & $83), CGB     7 arm, 1 fast, 0 internal
//! ```
//!
//! Here mono includes CGB/AGB compatibility mode. SC bit 1 reads 1 and
//! has no effect after compatibility-mode control writes. The initial raw
//! SC latch across handover is covered by the board table. \[1]\[3]
//!
//! # Behaviour and quirks
//!
//! 1. **Shift and complete** (consensus \[1]\[3]\[4]). While armed, each bit event
//!    presents the old SB bit 7 and shifts incoming data into bit 0. SB
//!    reads expose partial progress. The eighth event commits the received
//!    byte, clears SC bit 7 and requests IF bit 3 at that event. IE and IME
//!    only gate dispatch to $0058. Internal clock with an idle disconnected
//!    input shifts in ones. External clock waits indefinitely for eight
//!    supplied events, with no autonomous shift or IRQ.
//!
//! 2. **Internal clock rate** (consensus \[1]\[3]\[4]). These rates use the
//!    nominal 4.194304 MHz base; SGB scales with its host clock. Double
//!    speed doubles both rates without changing CPU T-cycles per bit.
//!
//!    ```text
//!    Mode     T-cycles/bit   normal Hz   double Hz
//!    Slow            512        8192       16384
//!    Fast             16      262144      524288
//!    ```
//!
//! 3. **Clock phase** (single-source (SameBoy) \[3], boot-phase test \[5]).
//!    Use divider bit 7 (slow) or 2 (fast) in CPU T-cycle units. Every falling
//!    edge toggles the local serial clock phase, including while idle or
//!    externally clocked. An armed internal transfer shifts on the local
//!    high-to-low toggle. A reset of DIV can therefore supply an early
//!    toggle. SC writes preserve the divider phase, reset the bit count,
//!    and drive a high local phase low under the **old** SC control before
//!    latching the new control and tap. This may clock one old-transfer bit.
//!    A clear bit 7 disarms subsequent shifts. Keep divider phase, serial
//!    phase, SB, SC and progress in the board's deterministic state.
//!
//! 4. **Source switch and STOP** (single-source (SameBoy) \[3]). External
//!    bit events are consumed only while armed and in external clock mode.
//!    Internal bit timing follows the divider across HALT, true STOP and
//!    a speed-switch reset. U-2045 tracks the exact electrical edge and
//!    simultaneous control/clock writes. R-LINK supplies external bit
//!    events and defines simultaneous endpoint ordering.
//!
//! # Known unknowns
//!
//! - U-2045 — Serial divider phase on unusual writes, external edges and disconnect transients.
//! - U-2000/U-2001 — STOP entry and speed-switch clock gating.
//!
//! # References
//!
//! 1. gbdev, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b)
//!    at `728441ad545534989550d3f6c39782af43800b3b`,
//!    `src/Serial_Data_Transfer_(Link_Cable).md:12–95`.
//! 2. Joonas Javanainen, [Game Boy: Complete Technical Reference](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21)
//!    at `8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21`,
//!    `chapter/console/intro.typ:25–45`, `chapter/console/clocks.typ:14–24`.
//! 3. Lior Halphon, [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    at `ea667ad79aa28409f034b1fd6da7304e1844750d`, `Core/timing.c:238–323`,
//!    `Core/memory.c:1745–1763`, `Core/gb.c:1350–1385,1742–1743`.
//! 4. mGBA authors, [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195)
//!    at `568c431e0dbd32c1a1ef24230a423d6414178195`, `src/gb/sio.c:14–105`.
//! 5. Joonas Javanainen, [Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite/tree/8d742b9d55055f6878a2f3017e0ccf2234cd692c)
//!    at `8d742b9d55055f6878a2f3017e0ccf2234cd692c`,
//!    `acceptance/serial/boot_sclk_align-dmgABCmgb.s:21–30`.
