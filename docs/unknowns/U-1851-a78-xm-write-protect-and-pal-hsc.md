---
system: a7800
component: "XM write protect, HSC region"
question: "How far does XM write protect reach, and does the HSC work on PAL?"
impact: low
impact_note: "write cart and XM RAM with the bit set on hardware."
filed_from: "[HSC and XM specification](../../crates/top-core/src/a7800/expansion.rs) (issue #594) on 2026-12-21"
---
# U-1851 — XM write protect and HSC on PAL consoles

- System: `a7800`
- Component: XM write protect, HSC region
- Impact: **low**

## Question

Does CNTRL5 d1 block only XM RAM writes, all slot writes, or XM RAM reads? Does the NTSC HSC ROM run on a PAL console, and does the XM carry a PAL one (CNTRL5 d5)?

## Why it matters

A wider write block would stop game bankswitching; a region check decides whether PAL players get high scores.

## What the references say

- A7800@4dbf85ea `xm.cpp:144–160` drops every `$4000–$FFFF` write; line 43 mentions a PAL HSC without code (`single-source`, low).
- js7800@2c1b9146 `Xm.js:98–150` blocks XM reads instead; `Cartridge.js:921–928` loads the HSC only for NTSC.

## How it could be settled

Write cart and XM RAM with the bit set on hardware. Run the HSC ROM on a PAL console.

## Current implementation choice

A7800's write block. The HSC attaches in either region.
