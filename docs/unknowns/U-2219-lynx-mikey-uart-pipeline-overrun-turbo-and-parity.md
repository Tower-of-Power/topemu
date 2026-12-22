---
system: lynx
component: "Mikey ComLynx UART"
question: "What exact pipeline produces the `TXRDY`/`TXEMPTY` bit delays, ~800 µs RX overrun hold threshold, `MTEST0.4` 1 MHz turbo clock, `TXOPEN = 0` behavior, and documented parity silicon bug?"
impact: high
impact_note: "ComLynx multiplayer, self-echo (`uart`–`uart4`), and turbo links"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2219 — ComLynx UART pipeline delays, ~800 µs RX hold threshold, MTEST0 turbo, and parity silicon bug

- System — `lynx`
- Impact — high
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What exact internal hardware pipeline produces the observed UART `TXRDY`/`TXEMPTY` bit delays, the ~800 µs (`12,800`-tick) self-echo overrun threshold between single-deep and two-deep RX buffering, the `MTEST0` bit 4 (`$10`) 1 MHz turbo UART clock, the `TXOPEN = 0` TTL-driver self-echo/link behavior, and the documented Epyx UART parity hardware bug (`PARERR` / `PAREVEN` on non-Lynx peers)?

## Why it matters

ComLynx multiplayer protocols (RedEye), single-console self-echo tests (`uart.lnx` through `uart4.lnx`), and high-speed homebrew serial links (`MTEST0.4` turbo mode) are sensitive to exact bit-level `TXRDY`/`TXEMPTY`/`RXRDY`/`OVERRUN` timing and parity evaluation.

## What the references say

Gearlynx (`29d44b80`: `src/mikey_defines.h:31–44`, `src/mikey_inline.h:406–494,1673–2039`) models: (1) `GLYNX_UART_TX_START_BITS = 1` idle-start latency before the start bit reaches the wire, `tx_ready_bits = 2` from idle (`3` after releasing `TXBRK`), and `tx_empty_bits = 1` (or `tx_empty_cycles = 1` after a chained frame); (2) a 2-deep RX queue (`rxq_data[2]`) that only allows the second slot on self-echo when `rx_age_cycles >= 12,800` ticks (`800 µs`), overwriting and setting `OVERRUN` for back-to-back high-speed echoes (`uart3.lnx` Test 3) while buffering 2 bytes at 9600 baud (`uart2.lnx` Test 1); (3) `MTEST0` bit 4 (`$10`) clocking the UART directly from the 1 µs (`16`-tick) shared timer phase (bypassing Timer 4 and the ÷8 prescaler); (4) `TXOPEN = 0` suppressing external cable publishing while still allowing local self-echo; and (5) standard even/odd parity calculation (`want_even ? odd : !odd`) when `PAREN = 1` and fixed `PAREVEN` 9th-bit compare when `PAREN = 0`. Note that `lynx-tests` (`a920f011`: `uart/`–`uart4/`) shares Gearlynx's author and no raw wire-level capture is published. Holani (`7871f5cc`: `src/mikey/uart/mod.rs:14–19,115–290`) uses `TX_READY_BITS_IDLE = 2`, `TX_READY_BITS_AFTER_BRK = 2`, `TX_EMPTY_BITS = 2`, an unconditional 2-deep RX buffer (no `800 µs` threshold), 24 low bit-times for `RXBRK` (versus Gearlynx's framing-error with `data == $00`), no `MTEST0` turbo mode, and `TXOPEN` unused. Felix (`f5a9cda3`: `libFelix/ComLynx.cpp:74–253`) models coarse per-frame byte transfer with a 1-deep RX buffer and 24-tick break detection. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1540–1628`) uses fixed `11 * 16 µs` timers and omits parity, break, framing, and overrun flags. Epyx documentation notes a parity hardware bug affecting Lynx-to-non-Lynx communication (requiring even parity or mark/space workarounds), whereas `uart2.lnx` Test 2 reports matching `PARBIT` and `PARERR = 0` for both even and odd parity in loopback.

## How it could be settled

Oscilloscope / logic-analyzer captures of the physical ComLynx pin alongside CPU register polling on Lynx I and Lynx II running `uart.lnx` through `uart4.lnx`, an inter-frame gap sweep around `800 µs`, a `MTEST0 = $10` probe, a `TXOPEN = 0` probe, and an external PC-UART parity interoperability test.

## Current implementation choice

Gearlynx's model: 11-bit frames (start `0`, 8 LSB-first data, parity/9th bit, stop `1`), `TX_START_BITS = 1`, `tx_ready_bits = 2` (idle) / `3` (post-break), `tx_empty` 1-bit/1-cycle tail, 2-deep RX queue with `800 µs` (`12,800`-tick) self-echo hold threshold, `RXBRK = !stop_bit && data == 0`, `MTEST0.4` 1 MHz turbo UART clock, and Gearlynx's `PAREN`/`PAREVEN` parity rules.
