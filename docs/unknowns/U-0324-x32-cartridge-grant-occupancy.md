---
system: 32x
component: "Cartridge arbitration"
question: "Can the peer SH use SDRAM during an RV=1 or arbiter-loss cartridge wait?"
impact: high
impact_note: "contested ROM changes independent bus occupancy"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0324 — SH pair-bus occupancy during a cartridge wait

- System: `32x`
- Impact: high — the peer SH-2 may lose SDRAM access throughout an RV=1 interval or a contested cartridge read.

## Question

Can the waiting SH-2 release the external pair bus to its peer during (1) an RV=1 cartridge wait or (2) a loss to an MD cartridge transaction?

## What the references say

External WAIT stretches an SH bus cycle after boot (MAR-32, official). RV=1 defers an external SH ROM access until the 68000 clears RV (official). TB #32 describes a peer stall while the bus is held (single-source). Whether the chip can hand the bus over during either wait is unknown. Deep dive §§6.1, 7.3, [SH7604 board bus and BSC](../../crates/top-sh7604/src/lib.rs), U-0324 spec ruling.

The MD-side occupancy follows from official premises. The adapter supplies readiness within one in-flight beat (Sega 32X manual §3.1). The 68000 keeps /AS low and completes its cycle before handoff. A waiting Z80 bridge that has /BGACK keeps main and sound until its cycle retires. Evidence that the bridge honours adapter readiness is single-source. The length of that wait belongs to U-0049. [MD bus, External responder hooks and Z80 arbitration](../../crates/top-core/src/md/board.rs), [68000 §3.1 item 5](../../crates/top-m68000/src/engine.rs), [Z80 §14.6](../../crates/top-z80/src/lib.rs), [U-0049](U-0049-x32-bus-contention-exact-cycles.md).

## How it could be settled

1. Find the SH7604 hardware manual §7 rule for BRLS/BGR during a WAIT-extended cycle. Apply it using the Sega master/slave to MD5/PSHR mapping tracked in [U-0043](U-0043-sh2-bus-sharing-handover-cost.md).
2. On a named board, have the 68000 hold RV=1 for a known interval while the slave issues an uncached cart read. Have the master count uncached SDRAM loop iterations against its FRT. Compare with the same interval without the slave read. A frozen count during the wait indicates a held pair bus, continued progress indicates peer access. Swap SH roles.
3. Repeat with RV=0 and the SH losing to a long MD cart stream. Record the two outcomes independently. If the count is ambiguous, capture WAIT, bus handoff and peer SDRAM selects across the losing beat.

## Current implementation choice

ADR-0012 proposes hold-then-wait (b) for both SH waits in Fast and Exact. The WAIT-pin evidence favours a started pair-bus cycle. A peer SDRAM grant inside either wait would falsify that assumption for that case.
