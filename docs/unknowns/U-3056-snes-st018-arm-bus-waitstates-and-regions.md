---
system: snes
component: "ST018 ARM bus"
question: "What are the hardware wait states, 8-bit data ROM word-read behaviour, mirroring masks, and unmapped region responses ($2000_0000/$6000_0000/$8000_0000/$C000_0000)?"
impact: medium
impact_note: "sets ST018 execution speed relative to S-CPU and unmapped-bus semantics."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3056 — ST018 internal ARM bus wait states, 8-bit data ROM width, and unmapped regions

- System — `snes`
- Impact — medium
- Source keys and contract — [ST018 specification](../../crates/top-core/src/snes/chips/st018.rs), S-SNES-ST018 #920, M-SNES epic #651

## Question

What are the actual ST018 ARM-side cycle wait states (non-sequential vs sequential, byte vs word, and any internal cache) across all eight 512 MiB windows (`$0000_0000`..`$E000_0000`), what happens on 32-bit word reads from the `$A000_0000` 32 KiB data ROM (which nocash describes as an 8-bit data bus), and what do reads from unmapped regions (`$2000_0000`, `$6000_0000`, `$8000_0000`, `$C000_0000`) return on hardware (including whether `$6000_0000` is an absent external ROM/EPROM aperture or returns a fixed word)?

## Why it matters

Wait states directly scale ST018 execution speed relative to the S-CPU (affecting Shogi AI response latency and exact-cut mailbox timing), while unmapped-region and data-ROM word-read semantics govern ARM bus fault/open-bus behaviour for test probes and edge-case execution.

## What the references say

- Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`, `Core/SNES/Coprocessors/ST018/St018.cpp:175-217,257-311`): charges 1 ARM cycle per read, write, or idle cycle with no wait states, reads 32-bit words from `$A000_0000` as four consecutive little-endian bytes, decodes top nibble (`addr >> 28`, so odd nibbles `$1/$3/$5/$7/$9/$B/$D/$F` also fall through to `0`), and returns `0` for `$2000_0000`, `$6000_0000`, `$8000_0000`, `$C000_0000` (`single-source (Mesen2)`).
- ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/sfc/coprocessor/armdsp/memory.cpp:1-47`) and bsnes v115 (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`, `bsnes/sfc/coprocessor/armdsp/memory.cpp:1-47`): explicitly comment that timings are unverified, charge 1 clock per `get`/`set`/`sleep`, decode the top 3 bits (`addr & 0xE000_0000`), return `pipeline.fetch.instruction` for `$2000_0000`/`$8000_0000`/`$C000_0000`, and return constant `0x4040_4001` for `$6000_0000` (`consensus` between ares and bsnes v115; shared heritage).
- MAME 0.289 (`src/devices/bus/snes/st018.cpp:86-95`): maps only exact unmirrored ranges `0x0000_0000..=0x0001_FFFF`, `0x4000_0000..=0x4000_002F`, `0xA000_0000..=0xA000_7FFF`, and `0xE000_0000..=0xE000_3FFF` without wait states (`single-source (MAME)`).
- nocash `fullsnes` ("SNES Cart Seta ST018"): reports `$0000_0000` as 32-bit 128 KiB ROM, `$A000_0000` as 8-bit 32 KiB ROM (used only with byte loads by the firmware; 32-bit access behaviour unknown), `$6000_0000` as likely an absent external ROM/EPROM for exception redirection, and wait states, mirrors, and unmapped regions as unknown (`single-source (fullsnes)`).

## How it could be settled

Run small uploaded ARM timing and readback probes (via command `$A5` into `$E000_0000` RAM) on a physical `SHVC-1DE3B-01` cartridge, timing tight `LDR`/`LDRB`/`STR`/`LDM` loops in each region against an S-CPU scanline/H-counter reference and reading back `$2000_0000`, `$6000_0000`, `$8000_0000`, `$C000_0000`, odd high nibbles (`$1000_0000`, `$F000_0000`), and word loads from `$A000_0000`.

## Current implementation choice

Follow the pinned Mesen2 baseline (`1` ARM cycle per memory/idle cycle, little-endian word reads across `$0000_0000`/`$A000_0000`/`$E000_0000`, top-nibble decode with `$0` returned on unmapped regions) and record the ares/bsnes `addr & 0xE000_0000`, prefetch open-bus, and `0x4040_4001` divergences until hardware captures exist.
