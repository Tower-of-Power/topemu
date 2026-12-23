---
system: 32x
component: "SH-2 DIVU"
question: "What exact bit pattern do DVDNTH/DVDNTL/DVDNT hold after the 6-cycle overflow path (beyond Table 10.2's 'intermediate result'), and do the 39-cycle..."
impact: medium
impact_note: "OVFIE handlers can read the partials"
---
# U-0046 — DIVU 6-cycle intermediate bit pattern and latency vectors

- System: `32x`
- Component: SH-2 DIVU
- Impact: **medium** — OVFIE handlers can read the partials
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What exact bit pattern do DVDNTH/DVDNTL/DVDNT hold after the 6-cycle overflow path (beyond Table 10.2's 'intermediate result'), and do the 39-cycle/6-cycle latencies hold in all operand classes?

## Why it matters

Latencies and saturation constants are official, but the partial bit pattern is only as specified as Table 10.2. Cores diverge here: jgenesis completes instantly without the overflow interrupt and can host-trap on INT_MIN/-1; Ymir documents 39/6 but also completes immediately; Kronos delays 39 with an unverified partial.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.3 and §10.2(d)** — latency/saturation/OVFIE rules `official` (§10, Table 10.2); intermediate pattern warning: 'A test that demands a specific partial bit pattern beyond that table is inventing one' (`unknown` beyond the table). Per-core behaviours `single-source`. Bulletin #32's 3 cycles is register access, not the 39-cycle operation.

## How it could be settled

Self-measuring SH-2 ROM (E1.7): divisor-0, INT_MIN/-1 and quotient-overflow vectors with OVFIE 0 and 1, FRT-timed from start write to readable result; store partials and latencies in save RAM. Spec must assert only what Table 10.2 plus this measurement state.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::divide_partial`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
