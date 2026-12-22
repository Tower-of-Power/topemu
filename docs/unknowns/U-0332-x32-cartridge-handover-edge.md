---
system: 32x
component: "Cartridge arbitration"
question: "When one CPU releases the cartridge at r, does the waiting CPU's beat start on its clock edge at r or on a later one?"
impact: low
impact_note: one clock per contested cartridge beat
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0332 — Edge on which a waiting 32X cartridge access starts after the holder releases

- System: `32x`
- Component: Cartridge arbitration
- Impact: low. Each contested cartridge beat can be off by one clock of the waiting CPU (about 43 ns on the SH-2 at the nominal NTSC rate, derived from [ADR-0002 §2.2](../adr/0002-timebase-and-scheduling.md#22-clock-table)). That is inside the 6–15 wait spread of U-0049.

## Question

The MD side's cartridge cycle ends at r. An SH-2 cartridge access has been waiting for it. Does the 32X adapter start the SH-2 beat on the SH-2 clock edge at r, or one or more SH-2 clocks later? In the other direction, a 68000 or Z80-bridge cartridge cycle waits for an SH-2 beat. Does its access start on the first MD clock edge at or after the SH-2 release, or on the first edge strictly after it? The two choices differ only when the release lands on an edge of the waiting CPU's clock. In the scheduler's nominal clock grid, a 68000 release on a full clock boundary lands on an SH-2 edge (21 ticks = 3 × 7). Every third SH-2 edge coincides with a 68000 edge and every 45th with a Z80 edge. These are derived from [ADR-0002 §2.2](../adr/0002-timebase-and-scheduling.md#22-clock-table), which cites the Sega clock periods as `official` and the Z80 divider as `consensus`. Measure the actual phase on the board.

## Why it matters

Every 32X title that reads the cartridge from both sides at once, such as a 68000 streaming ROM while an SH-2 does uncached ROM reads. The error is one clock per contested beat. It accumulates in tight ROM loops and moves the order of later same-instant ties. prior discussion (4e-2a) shares the alignment rule between both CPU sides.

## What the references say

- **MAR-32-R4 p. 16, "ROM Access When Using the 32X", and p. 74, "ROM Access Competition"** (`official`). The SH-2 has priority when both CPUs access the cartridge at the same time. Otherwise "the second access waits until the first is over." Neither page gives the edge on which the second access starts.
- **MAR-32-R4 p. 77, §4.4** (`official`). SH-2 cartridge access is 6–15 waits, 68000 access 0–5 waits. "1 Wait means that the minimum bus cycle + 1 Clock is necessary." The page does not split the range into contention and access latency. Sega says its boot ROM leaves only external waits configured (same page, footnote).
- **Hitachi SH7604 hardware manual, §7.4.2 and Figure 7.12** (`official`). For ordinary-space accesses configured for software waits, the SH-2 samples WAIT on the rising edge that would advance the last Tw to T2. If WAIT is asserted, an external wait clock is inserted. See the WAIT setup timing in §15. The manual leaves open when the 32X adapter negates WAIT after the MD side releases the cartridge.
- **MC68000 user's manual §5.1.1, as cited in [68000 §3.1](../../crates/top-m68000/src/engine.rs)** (`official`). For an asynchronous read, /DTACK must meet setup at the falling edge at the end of S4. A missed termination adds a full wait clock. The adapter’s /DTACK assertion after an SH-2 release is `unknown`.
- **[U-0049](U-0049-x32-bus-contention-exact-cycles.md)** records that no current software emulator is a trustworthy 32X contention oracle, and that ares charges a flat ROM wait (`single-source`). No emulator source was read for this entry.
- **[ADR-0002 §4.1](../adr/0002-timebase-and-scheduling.md#41-grant-effect-end), clarification of 2026-12-03.** The model starts the cartridge beat at or after r and counts the table offset from that edge. The hardware edge remains `unknown`.

## How it could be settled

1. On a named board with RV=0, capture both clocks, SH-2 WAIT/CS1/RD, 68000 /AS and /DTACK, and cartridge /CE, /OE and enough address bits to distinguish the two requesters. Run an E1.7 ROM with 68000 reads and uncached SH-2 word reads to distinct markers in the same cartridge ROM, sweeping the issue phase and recording which holder releases on a waiting-CPU edge. Use isolated reads with identical settings as the control. Measure from the holder's last ROM beat to the first cartridge strobes and address of the waiter. Calibrate strobe-to-clock offsets in the control and correlate the inferred start with the actual SH-2 T2 entry and end separately. At a coincidence, test for start at r or one clock later. Compare off-edge cases against the ceiling of r. If strobes stay active or the capture cannot distinguish the two start edges, report the observed interval.
2. Swap roles and capture the waiting 68000 clock and /DTACK termination. For the Z80 bank-read variant, also capture the Z80 clock and the bridge read and wait signals available on that board. Sweep the relative phase in each direction and record the cartridge-side handover separately from the CPU's completion.
3. The finest internal FRT counter clock is φ/8 ([SH7604 spec, FRT row](../../crates/top-sh7604/src/lib.rs), H §11, `official`). A single software-only FRT reading gives neither the release timestamp nor one-clock resolution.

## Current implementation choice

At-or-after, under the ADR-0002 §4.1 clarification: `pair::cart_timing` for the SH-2 and `MdMachine::cart_timing` for the 68000 and Z80 in prior discussion. The table offset counts from the first edge of the waiting CPU's clock at or after the release. The merged reference 221 arbitration fixture (`decode::timing` with `lead ≥ 1`) counts from the release in the same way. This is a contract default, not a registered hack.
