---
system: snes
component: "XBAND address decode and reset"
question: "Who drives the reset vector, and which banks and control mirrors decode on each retail board?"
impact: high
impact_note: cold boot, firmware addressability and switch bypass
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3060 — Which SNES XBAND devices respond at reset and in each bus map?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — high — cold boot, firmware addressability and switch bypass.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  SNES aperture survey, board markings and the patent reset model. Use the reported USA execution and SRAM windows as starting evidence.

## Question

Which device drives the reset vector and first opcode, and how do the USA and Japanese ROMs, SRAM and registers decode across bank mirrors, switch positions and reset types?

## Why it matters

A plausible high ROM window alone does not let the 65816 reach the firmware from reset. Incorrect mirrors can mask the child cartridge or its CIC-dependent boot path.

## What the references say

Fullsnes (single-source, nocash) reports USA ROM at $D0:0000–$DF:FFFF, SRAM at $E0:0000–$E0:FFFF, several I/O windows and a possible dependency on the fitted game for CIC. It lists potential control aliases at $61:7000/7001 and $FB:FF80/FF82 without verifying them. The patent (official design) describes a game-hidden reset and a bypass switch. The inventory identifies a 2 MiB Japan image, twice the size of the USA image.

## How it could be settled

On each retail revision, trace address, data and read/write/select strobes from reset through entry into the OS, with and without a matched game and in both switch positions. Sweep suspect mirrors with a synthetic cartridge and bounded read/write probes. Compare alias side effects and cycle timing.

## Current implementation choice

Stage 1 only. Keep the two firmware/board profiles distinct and leave unevidenced aliases and reset routing unspecified.
