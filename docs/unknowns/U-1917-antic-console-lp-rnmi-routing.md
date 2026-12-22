---
system: a5200
component: "ANTIC light-pen and RNMI inputs on the 5200"
question: "Trace LP/RNMI input paths on the three 5200 boards."
impact: low
impact_note: "optional input and reset paths."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1917 — ANTIC light-pen and RNMI inputs on the 5200

## Question

Are LP and RNMI routed to controller, expansion, reset or test points on each 5200
revision?

## Why it matters

Connecting console input to a chip-only feature without evidence would make PENH/PENV
or NMIST change in ordinary gameplay.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 76–77 and 162–164, documents the computer connections and measured LP behavior.
The
[Atari CX5200 Field Service Manual, FD100127 Rev. 4](https://retrotechwiki.com/Atari_CX5200_Field_Service_Manual)
, fig. 1-4 and §2, documents the pinout and production boards (official). Console
input behavior remains unverified. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:190–225, 3118–3121` , supplies the chip-level latch and
its RNMI event (single-source).

## How it could be settled

Check original and universal four-port and two-port schematics against continuity
measurements at LP/RNMI, then test edge sampling if a route exists.

## Current implementation choice

Expose a chip-level LP latch input and the computer-only RNMI path. Supply neither
input from the 5200 host pending a confirmed route.
