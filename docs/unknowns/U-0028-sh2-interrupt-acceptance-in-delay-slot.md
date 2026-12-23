---
system: 32x
component: "SH-2 interrupts"
question: "Settled for a real delay slot: H §4.6.1 forbids accepting an interrupt or address error between a delayed branch and the following instruction. Untaken BT/S and BF/S remain U-0183"
impact: medium
impact_note: interrupt latency races in raster handlers
---
# U-0028 — Interrupt acceptance inside a delay slot

- System: `32x`
- Component: SH-2 interrupts
- Impact: **medium** — interrupt latency in raster handlers. The taken-slot case is now answered by the manual. The untaken BT/S and BF/S case is [U-0183](U-0183-sh2-untaken-bts-bfs-slot-checks.md)
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does SH-2 hardware forbid accepting an interrupt between a delayed branch and its delay slot?

**Documentary answer, 2026-11-30.** Yes, for an instruction that is actually a delayed branch. Hitachi SH7604 hardware manual §4.6.1: the delayed branch and the following instruction are always executed consecutively, and neither an address error nor an interrupt is accepted between them. Table 4.10 repeats that deferral. The earlier gap was that the sentence had not been located in the extracts. It is located. Do not keep a "split acceptance" candidate for a taken slot.

What remains open is only whether an **untaken** BT/S or BF/S creates that slot. The operation listings call `Delay_Slot` only on the taken path. That question is U-0183, not this entry.

## Why it matters

jgenesis and ares both refuse interrupts while a delay slot is pending. That refusal matches §4.6.1 for a real slot. Raster-timed 32X code lives in this window. Applying the same refusal to the successor of an untaken BT/S is a different behaviour and must not be folded back into this file.

## What the references say

- **Hitachi SH7604 hardware manual, §4.6.1 and table 4.10** — no address error and no interrupt between a delayed branch and the following instruction (`official`).
- **docs/research/sh2-deep-dive.md, §3.7, §8 item 11 and §9 item 3** — written before this sentence was re-found. Those paragraphs still call the manual sentence unknown. The manual outranks that note. ADR-0004 §6.2 likewise still lists this entry as open; that ADR sentence is stale and is not a second behaviour.

## How it could be settled

No further measurement is required for a taken slot. Hardware confirmation of the residual is the U-0183 program: sweep HINT across BT/S and BF/S for both values of T.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::split_slot`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`). The spec requires the §4.6.1 deferral for a real slot.
