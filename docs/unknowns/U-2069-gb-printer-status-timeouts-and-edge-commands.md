---
system: gb
component: "Game Boy Printer (`MGB-007`)"
question: "What are the exact `MGB-007` status bits `7..4`, packet/inter-byte timeouts (100 ms vs SameBoy's 256 s), empty-`DATA` prerequisite, partial `DATA`, `sheets`, `palette == $00` and CGB fast-clock behaviour?"
impact: medium
impact_note: "Printer error reporting, retry loops and non-standard drivers"
filed_from: "[Game Boy link, pair, IR and printer spec](../../crates/top-core/src/gb/pair.rs) (issue #769) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2069 — Game Boy Printer status bits 7..4, inactivity timeouts and non-standard command edge cases

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy link, pair, IR and printer specification (`crates/top-core/src/gb/pair.rs`), R-LINK #769, M-GB epic #742

## Question

On real `MGB-007` Game Boy Printer firmware: what are the exact bit positions and trigger conditions of status bits `7..4` (low battery, other error, paper jam, packet error), what are the exact packet inactivity timeout and inter-byte timeout durations and which internal buffers do they clear, does `PRINT` (`$02`) require a preceding zero-length `DATA` (`$04`) packet to execute, and how does the printer handle non-640-byte `DATA` packets, `sheets == 0` vs `sheets > 1`, `palette == $00`, unknown commands, and CGB fast serial clocks (262,144 / 524,288 Hz)?

## Why it matters

Homebrew printer drivers and commercial titles with edge-case retry loops (Game Boy Camera, Pokémon Gold/Silver/Crystal Pokédex, Super Mario Bros. Deluxe, Zelda: Link's Awakening DX) inspect status bits and recovery sequences; conflicting bit definitions between references would misreport faults.

## What the references say

Pan Docs maps status bits 7..4 to Low Battery (`$80`), Other Error (`$40`), Paper Jam (`$20`) and Packet Error (`$10`), states a 100 ms packet timeout that resets both link and image RAM plus an undocumented inter-byte timeout, and states that `PRINT` is ignored without an empty `DATA` packet (`src/Gameboy_Printer.md:72–94,119–125`). mGBA assigns bits 7..4 differently: `$10` low battery, `$20` timeout, `$40` paper jam, `$80` temperature (`include/mgba/internal/gb/sio/printer.h:35–43`), and ignores `PRINT` only if fewer than 320 bytes are buffered (`src/gb/sio/printer.c:167–170`). SameBoy marks non-standard printer usage and timeouts as unverified (`Core/printer.c:4–11`), executes `PRINT` without enforcing an empty `DATA` packet (`Core/printer.c:21–43`), masks command IDs to 4 bits and length high byte to 2 bits (`Core/printer.c:98,110`), and checks its `16,384 Hz` idle counter against `4,194,304` (256 s, resetting only framing/bits rather than image RAM, `Core/printer.c:187–191`, `Core/timing.c:217–223`). Gambatte and ares do not emulate the printer.

## How it could be settled

A hardware test ROM connected to a real `MGB-007` printer (and logic-analyser trace of `SOUT`/`SIN`/`SCK`) sweeping packet delays around 100 ms, inter-byte gaps, `PRINT` with and without empty `DATA`, partial `DATA` packets, `sheets = 0` and `2`, `palette = $00`, malformed headers, low supply voltage and motor stall conditions, plus CGB fast-mode clock rates.

## Current implementation choice

Pan Docs status bit map (`$80` low battery, `$40` other, `$20` paper jam, `$10` packet error) and SameBoy's packet framing, RLE and command baseline per `crates/top-core/src/gb/pair.rs` §9.
