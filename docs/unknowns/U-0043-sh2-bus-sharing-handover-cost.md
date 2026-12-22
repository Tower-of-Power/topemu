---
system: 32x
component: "SH-2 bus sharing"
question: "How do the two 32X SH-2s share the single external bus (total-slave vs partial-share semantics), and what does master/slave handover cost, includin..."
impact: high
impact_note: "the core contention model for all 32X rendering"
---
# U-0043 — SH-2 bus sharing mode and master/slave handover cost on 32X

- System: `32x`
- Component: SH-2 bus sharing
- Impact: **high** — the core contention model for all 32X rendering
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How do the two 32X SH-2s share the single external bus (total-slave vs partial-share semantics), and what does master/slave handover cost, including internal-I/O stalls while the peer holds the bus?

## Why it matters

Dual-SH-2 renderers alternate on one bus millions of times per second. Bulletin #32 (via wiki) says internal I/O waits while the other CPU holds the bus, but the MD5/partial-share mapping to Sega's master/slave names was never shown, and no emulator models handover cost.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.1/§7.3 and §9 item 18** — MD5/PSHR modes `official` (chip); Sega-name mapping not shown; wiki/bulletin #32 contention statement is `single-source` (PDF not opened); Bulletin #32 minima: BSC/DMAC/DIV/UBC 3, INTC/CCR/SBYCR 4, FRT/WDT/SCI 11 cycles.
- **docs/research/reviews/stack-review-fable.md, §2.4** — 'Master/slave bus handover cost is a spec item and probably an unknown. No open emulator I know of models it' (`[lead]`).

## How it could be settled

Document route first: read Bulletin #32's PDF (desk FILE-ONLY set) instead of the wiki transcription. Then a self-measuring dual-SH-2 ROM (E1.7): one CPU holds the bus with calibrated SDRAM bursts while the other times internal-I/O accesses (FRT/HV-timed); handover cost table stored in save RAM. Logic-analyser capture is the tie-breaker if the ROM numbers and bulletin disagree.

## Current implementation choice

The 4d pair profile serializes the four SH CPU/DMAC slots on one bus. A
retained fill or DMA unit keeps ownership. Otherwise the oldest select wins,
with the wired master chip first at equality (R4 pp. 61–63, official). CPU
before DMAC on the same chip at equality and zero added turnaround are
fixture scheduling choices pending measurement. The on-chip I/O path waits
for the pair bus and uses the TB #32 minimums. Retail arbitration against
adapter targets is outside this profile.

The wired pair profile ([U-0057](U-0057-x32-sci-master-slave-link.md)) also
reads the SCI minimum as a scheduler lead: a CPU's private window may run to
the peer CPU's frontier plus 11 S clocks. The bus timing and the lead share
one constant (`SCI_ACCESS_CLOCKS` in `x32/pair.rs`), and the wired table
fingerprint includes it. If this unknown settles on a shorter or
phase-dependent SCI access, the lead is the least grant-to-effect distance
of an SCI write, never the nominal one.

## Epoch 26 development profile

Private SDRAM and local register work can proceed across peer turns without charging a bus ownership handover. MD-shared accesses retain the existing arbitration. See the peer contract.
