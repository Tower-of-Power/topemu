---
system: md
component: "Z80 bus request"
question: "Which BUSREQ contract violations actually corrupt RAM or desynchronise the Z80?"
impact: low
impact_note: conforming software is unaffected
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0097 — What the BUSREQ misuse warnings actually corrupt

- System: `md`
- Component: Z80 bus request
- Impact: **low** — conforming software is unaffected
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Technical Bulletin #3/#4 and the software manual warn that violating the Z80 bus-request contract corrupts RAM or desynchronises the Z80. Which violations actually corrupt what: a nested BUSREQ release, a pad read without BUSREQ, a bank access racing `$A100xx`? Emulator models drop or open a non-granted 68000 access instead of corrupting anything.

## Why it matters

A core that invents corruption will fail legal drivers. A core that never corrupts will pass those drivers and still disagree with a board when a buggy driver does the thing the bulletin describes. The in-reset BUSACK read (jgenesis versus the other four) is one concrete poll that spins forever or exits, and the spec has already mandated a side for it; hardware has not confirmed that side.

## What the references say

- **crates/top-z80/src/lib.rs §22 N-04 and §16** — The emulator model drops or opens non-granted 68000 accesses and does not corrupt RAM. The bulletins and the software-manual cautions describe RAM corruption and Z80 desynchronisation on real hardware. Confidence: the documents are `official` as warnings. The actual corruption envelope is `unknown`.
- **crates/top-z80/src/lib.rs §20 D-5** — While the Z80 is held in reset with BUSREQ asserted, jgenesis's BUSACK read looks granted. Genesis Plus GX, ares, BlastEm, and Exodus read "not granted". Confidence of the mandate (bit = 1 while in reset): `consensus` of four cores against one. The spec points the hardware distinction at this entry and at test E-4. A poll in that state is not known to be what the bulletins mean by corruption.
- **crates/top-z80/src/lib.rs claim B-05** — The grant *phase* itself is unmeasured and stays in [U-0005](U-0005-md-bus-arbiter-waits-refresh-dma.md). This entry is the contract-violation outcome, not the grant timing.

## How it could be settled

A dedicated abuse ROM on hardware: each violation in its own run, with a checksum of work RAM and of Z80 RAM stored to save RAM, plus a heartbeat so a desynchronised Z80 is distinguishable from a hang. Do not add speculative corruption to the emulator from the bulletin text alone. E-4 covers the in-reset BUSACK poll.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-z80/src/lib.rs` §22 N-04): do not emulate corruption. Non-granted 68000 accesses are dropped or read open, per §16. The in-reset BUSACK bit reads as not granted (§20 D-5).
