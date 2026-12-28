---
system: neogeo
component: "MV-1T, MV-1ACH and MV-6F board variant facts"
question: "What are the chipset generation, card-slot, coin-lockout, mahjong-port, 8-pin header, LED-display and audio output facts for MV-1T and MV-1ACH, and is MV-6F Generation 1 or 2?"
impact: low
impact_note: "MV-1T and MV-1ACH remain unavailable. The MV-6F chipset and LED wiring need confirmation."
filed_from: "Neo Geo board variants table ([`variant.rs`](../../crates/top-neogeo/src/variant.rs), issue #929) on 2026-12-19"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2440 — MV-1T, MV-1ACH and MV-6F board variant facts

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-SYS (`crates/top-neogeo/src/board.rs`), S-NG-MVS (`crates/top-neogeo/src/mvs.rs`, `card.rs`, `slots.rs`), issue #929 (I-NG-VARIANTS)

## Question

What are the chipset generation, card-slot wiring, coin-lockout presence, mahjong-port wiring, 8-pin header, LED-display wiring and audio output path (stereo or mono) of the MV-1T and MV-1ACH MVS boards? Additionally, does the MV-6F use Generation 1 (LSPC-A0 + PRO-B0 + PRO-C0) or Generation 2 (LSPC2-A2 + NEO-B1)?

## Why it matters

I-NG-VARIANTS (#929) registers explicit board-variant rows from our merged specifications. Without qualified connector, card-slot, audio and chipset rows in S-NG-SYS and S-NG-MVS, MV-1T and MV-1ACH cannot be made available without guessing.

## What the references say

- **MV-1T:** Not documented in any merged specification (`board.rs`, `mvs.rs`, `card.rs`, `slots.rs`, `top-lspc`, `top-opnb`).
- **MV-1ACH:** Named only once in S-NG-SYS (`crates/top-neogeo/src/board.rs:507`) under Generation 3 (`NEO-MGA + NEO-GRC`, "drops coin lockouts and mahjong inputs"), and absent from the S-NG-MVS connector table (`crates/top-neogeo/src/mvs.rs:24-33`), `card.rs:14-18` and `slots.rs:22-25`.
- **MV-6F:** S-NG-SYS (`board.rs:505-506`) lists `MV-6` under Generation 1 (`LSPC-A0 + PRO-B0 + PRO-C0`) and lists only `MV-1F, MV-1FZ, MV-2F, MV-4F` under Generation 2 (`LSPC2-A2 + NEO-B1`), whereas `card.rs:18` and `slots.rs:17` reference `MV-6F` alongside `MV-2F` and `MV-4F`; `slots.rs:22-25` lists `MV-6` rather than `MV-6F` for the LED displays.
- **Audio output (MV-1A, MV-1AX, MV-1B, MV-1C, MV-2B, MV-4, MV-6):** S-NG-AV (`crates/top-opnb/src/lib.rs` §8.6) explicitly distinguishes only stereo AES/MVS boards and mono MV-1FZ (plus the dedicated mono game drivers). Those other variants remain `Unspecified` under U-2477.

## How it could be settled

Add a research amendment to S-NG-SYS and S-NG-MVS from the pinned MAME board table and PCB documentation covering MV-1T, MV-1ACH and MV-6F (and confirm mono vs stereo output per board under U-2477).

## Current implementation choice

- `BoardVariant::Mv1T` and `BoardVariant::Mv1Ach` are registered as **unavailable** rows with a clear error message referencing U-2440.
- I-NG-SLOTS1 (#927) enabled `BoardVariant::Mv6F` with the Generation 2 model (`LSPC2-A2 + NEO-B1`). The [BOOT1 matrix](../process/neogeo-boot-matrix.tsv) records a qualified empty-slot crosshatch for `mvs:mv-6f`. That run alone cannot establish the physical chipset or LED wiring.
- Unspecified audio outputs use `AudioOutput::Unspecified` (the core digital output is the unit-weight sum for every board per OPNB §8.6).
