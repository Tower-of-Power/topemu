---
system: a7800
component: "XM control registers"
question: "What do the XM control bits that no reference models do?"
impact: low
impact_note: "obtain the maker's register document."
filed_from: "[HSC and XM specification](../../crates/top-core/src/a7800/expansion.rs) (issue #594) on 2026-12-21"
---
# U-1850 — XM control bits with no modelled effect

- System: `a7800`
- Component: XM control registers
- Impact: **low**

## Question

What do CNTRL1 d0–d2, CNTRL4 d0–d7 and CNTRL5 d2–d5 do on hardware, and are the enable locks sticky until power-off?

## Why it matters

Loader or menu software could rely on locks, top-slot selection or flash banking.

## What the references say

- A7800@4dbf85ea `xm.cpp:13–44` names them in a comment; the code acts only on CNTRL1 d0–d1, as a read-only address bit 8 (`single-source`, low).
- js7800@2c1b9146 copies that.

## How it could be settled

Obtain the maker's register document. Probe each bit on a board with a RAM and ROM signature test.

## Current implementation choice

Stored in the savestate. No effect beyond the read-address OR of CNTRL1 d0–d1.
