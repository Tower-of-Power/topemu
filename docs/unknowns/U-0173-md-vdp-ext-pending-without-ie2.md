---
system: md
component: "MD VDP interrupts"
question: "Does an HL falling edge with IE2 clear leave a pending level-2 interrupt that fires when IE2 is set?"
impact: medium
impact_note: spurious or missing interrupt at enable time
---
# U-0173 — External-interrupt pending with IE2 clear

- System: `md`
- Component: MD VDP interrupts / I/O `/HL`
- Impact: **medium** — gun games and any software that enables IE2 after TH or UART activity
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When the HL line falls while VDP register `$0B` bit 3 (IE2) is clear, does the VDP still record a pending external interrupt that presents level 2 as soon as IE2 is set? Or is the edge discarded?

## Why it matters

Software that configures a gun or serial port first and enables IE2 afterwards either takes an immediate level-2 interrupt or does not. The two VDP-side descriptions in this repository give different answers. A wrong choice produces a spurious or missing interrupt at enable time.

## What the references say

- **crates/top-vdp/src/lib.rs, Interrupts** — the text says "a level is the OR of pending and enabled", which implies pending exists independently of the enable. It also says "pending is set by the peripheral HL/TH falling edge when IE2 is enabled", which qualifies pending by IE2. The spec is internally ambiguous.
- **Nuked-MD YM7101 VDP model** (`vdp.c`) — the falling PEN sample sets the external pending flag regardless of IE2, and IE2 gates presentation to /IPL (`single-source`, die-derived).
- **Genesis Plus GX** — raises level 2 only if IE2 is set when its gun line matches, and has no separate pending state for a disabled edge (`single-source`).
- **Genesis Technical Overview 1.00 pp. 17, 35** — falling edge, interrupt and counter latch together. Silent on the disabled case (`official` for the edge only).
- **docs/research/reviews/spec-io-review-opus.md, X1** — R43 reviewer. Raised the conflict.

## How it could be settled

Self-measuring ROM. With IE2 clear and the 68000 mask at 7, pulse TH low on port 2 with Control bit 7 set (TH as output, so no gun is needed). Then set IE2, lower the mask to 1, and record whether a level-2 interrupt is taken. Repeat with a pulse while IE2 is set and the mask is 7, then clear IE2 before unmasking. That tests whether clearing IE2 cancels pending. Store the outcomes in save RAM.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim: owned by the VDP spec. ../../crates/top-io/src/lib.rs routes the falling edge to the VDP and defers the pending rule.
