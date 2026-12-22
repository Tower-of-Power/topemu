---
system: tdo
component: "CLIO XBUS host"
question: "What is the exact `CREADY` abort timeout threshold in `X25M` ticks, what timing does `TYPE0` use, and what tail behaviour occurs on non-word-aligned `XFRCNT` DMA?"
impact: medium
impact_note: "boot probing and XBUS/CD-ROM DMA streaming"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1049 — CLIO XBUS TYPE0..4 timing, CREADY timeout threshold, and non-word-aligned XFRCNT

- System — `tdo`
- Impact — medium
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §4), S-CLIO-DSPP #442, M-3DO epic #422

## Question

What is the exact `X25M`-tick threshold for the `CREADY` abort pre-warning (`CLIOCODE` info 0) on absent or DIPIR-blocked XBUS units, what fixed timing does `TYPE0` use, and what exact byte/FIFO residue occurs on non-word-aligned `XFRCNT` (`0x040C`) DMA transfers (both `DMAWR = 0` and `DMAWR = 1`)?

## Why it matters

Boot ROM device probing relies on `CLIOT` data aborts for absent XBUS IDs, and CD-ROM / expansion DMA timing and partial-word transfers affect streaming drivers and diagnostics.

## What the references say

The 1993 Opera Hardware Specification (§5.0 p. 109, `official`) explicitly leaves the `CREADY` abort pre-warning timeout as `????? ticks [TODO]`. `Opera Hardware Addresses` (pp. 30–31, `official`) defines the 8-bit `TYPE1..4` setup/strobe/hold fields (`cnt = n + 1`), states `TYPE0` is fixed for `WR_POLL`/`WR_CMD`, defines `SetExpCtl`/`ClrExpCtl` (`EXPRST`, `DMARST`, `DMAON`, `DMAACT`, `DMAWR`, `ARMCTL`, `ARMCTLRQ`), and notes that non-word-aligned `XFRCNT` writes leave extra bytes in the FIFO, non-word-aligned reads pull garbage bytes into DRAM, and writing `XFRCNT` during active DMA corrupts the bus. Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:385-449`, `single-source (Opera)`) completes XBUS DMA synchronously in zero ticks, ignores `TYPE0..4` and `XFRCNT`, and treats both `DMAWR` directions as XBUS-to-DRAM reads. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:206-220,564-685`, `single-source (MAME)`) triggers an immediate abort on absent units (never on `WR_SEL`) and delegates XBUS DMA to MADAM without decrementing `XFRCNT`.

## How it could be settled

Time an absent-unit `RD_POL` abort on real hardware using CLIO timers to measure the `CREADY` timeout in `X25M` ticks; run loopback/CD-ROM XBUS DMA tests with `XFRCNT` modulo 4 in `{1, 2, 3}` and inspect DRAM tail bytes and `ExpCtl` (`ARMCTL`/`ARMCTLRQ`/`DMAACT`) sub-beat grant latency.

## Current implementation choice

Model bidirectional `DMAWR` XBUS DMA paced through MADAM CRC-20 bursts with `XFRCNT` countdown, gate beats on `ARMCTL == 0 && EXPRST == 0 && DMAON == 1 && DMAREQEN[20] == 1 && dipir_allows_dma`, grant `ARMCTL = 1` / clear `ARMCTLRQ = 0` immediately at the atomic beat boundary on `WR_SEL` (pausing armed DMA cleanly until `ClrExpCtl` clears `ARMCTL`; see `U-1078` and `crates/top-clio/src/lib.rs` §4 note 13), assert `CLIOT` abort on absent/DIPIR-blocked non-select transactions after a fixed nominal timeout, and zero-fill unaligned read tails until measured.
