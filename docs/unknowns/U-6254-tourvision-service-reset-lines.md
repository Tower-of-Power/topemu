---
system: arcade
component: "TourVisión JP107, RST 6.5, RST 7.5, and NE555N"
question: "How are JP107, RST 6.5, RST 7.5, and the NE555N reset circuit wired on V4?"
impact: medium
impact_note: "service, bookkeeping, clear-time, and reset controls"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6254 — JP107, RST 6.5/7.5, and NE555N reset wiring

## Question

What physical switches or connectors drive `D8085AHC` `RST 6.5` (bookkeeping), `RST 7.5` (clear time/score), and the `ST NE555N` (`IC36`) timer, and what is `JP107` wired to?

## Why it matters

Determines how operator service/clear buttons map to host inputs and whether a single button can trigger credit-erasing reset via `NE555N`.

## What the references say

MAME `src/mame/pce/tourvis.cpp:242–243, 622–630, 876–879` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) connects `SERVICE1` to `RST 6.5` and `SERVICE2` to `RST 7.5` (annotated `JP107?`) (`single-source (MAME)`). System11 (`?p=1785`) observed that grounding `JP107` on a V4 PCB did not act like a normal button, whereas touching the other side of the pulldown resistor triggered `NE555N`, resetting the game and erasing all credits (`hw-measured`).

## How it could be settled

Trace `JP107`, `IC36` (`NE555N`), `RST 6.5`, and `RST 7.5` on a V4 motherboard and compare against the dedicated cabinet control-panel reset button.

## Current implementation choice

No driver yet. Plan maps `service` to `RST 6.5`, `service2` to `RST 7.5`, and `PT` (`ram-clear`) to `SID`.
