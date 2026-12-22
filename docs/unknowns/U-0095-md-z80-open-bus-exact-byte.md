---
system: md
component: "Z80 open bus"
question: "Is a floating Z80 data bus a flat $FF, a last-driven latch, or per-revision?"
impact: medium
impact_note: "work-RAM reads, undecoded reads, and banked access of the Z80's own area"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0095 — What a floating Z80 data bus returns

- System: `md`
- Component: Z80 open bus
- Impact: **medium** — work-RAM reads, undecoded reads, and banked accesses of the Z80's own area
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Is the floating Z80 data bus a flat `$FF`, a last-driven-byte latch, or a per-revision value? The question includes a Z80 read of 68000 work RAM through the bank, undecoded Z80-map reads, and the lock-versus-value split when the Z80 banks its own `$A0xxxx` area. Per-board fingerprinting of the same bytes is [U-0012](U-0012-md-board-revision-fingerprint-behaviours.md). Partial bank-register sequences are [U-0125](U-0125-md-z80-bank-partial-sequence.md), not this entry.

## Why it matters

Sound drivers that read work RAM by accident, or that probe an unmapped address, branch on the byte. Three accurate cores return `$FF` and BlastEm returns `$00`. A lockup (DTACK never comes) is a different outcome from either byte: the machine hangs instead of continuing with a value.

## What the references say

- **crates/top-z80/src/lib.rs §14.3 / claim B-06** — Z80 writes to `$E00000–$FFFFFF` succeed and Z80 reads do not return RAM data. Genesis Plus GX returns `$FF` (`2499cd3:core/genesis.c:102-112`). ares returns its `$FF` initial (`1875ec6:ares/md/apu/bus.cpp:40-55`). Exodus forces undriven bus bits to 1 from hardware tests (`08f388f:Devices/MD1600IO/MDBusArbiter.cpp:403-412`). BlastEm returns `$00` (`1935a96:genesis.c:1818-1821`). Confidence: `consensus` that the read fails and that three sources return `$FF`, one of them citing hardware tests. The exact byte on a given board is `unknown`. BlastEm `$00` is a recorded divergence.
- **crates/top-z80/src/lib.rs §20 D-6** — Banked access to the Z80's own area (`$A0xxxx`): Genesis Plus GX locks up (DTACK-less). BlastEm returns `$00` and drops writes. ares returns `$FF` and ignores writes. jgenesis returns `$FF` and logs that it should lock up. Mandate in the spec: lock up, `single-source` (Genesis Plus GX), to be confirmed before it is treated as settled.
- **crates/top-z80/src/lib.rs §20 D-7 and the review L10 note** — Undecoded Z80 reads: ares catch-all `$00`; Genesis Plus GX and jgenesis `$FF`. Exodus reports hardware tests that `$6000`-window reads return all ones (`MDBusArbiter.cpp:422-436`), `single-source`, supporting `$FF` for that window. `$7F20–$7FFF` is ignore versus lockup-routed. PSG write width (odd addresses only versus `$7F10–$7F17`) is a decode question the spec has already mandated; it is not the open-bus byte.
- **docs/research/reviews/spec-z80-review-opus.md, L10** — the Exodus `$6000` → `$FF` lead is extra evidence, not a second board.

## How it could be settled

Test E-7 from the Z80 spec: the Z80 reads `$6100`, the work-RAM window, and its own area through the bank, and stores the bytes plus whether execution continued (watchdog or heartbeat). Run per board revision. A hang versus a stored `$FF` is the D-6 distinction.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-z80/src/lib.rs` §14.3, D-6, D-7): work-RAM reads and undecoded reads return `$FF`. Writes to undecoded space are ignored. Banked `$A0xxxx` locks up, tagged `single-source`, and flips to a clean `$FF` or `$00` if E-7 says so. Do not adopt BlastEm's `$00`.
