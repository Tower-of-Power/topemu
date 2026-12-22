---
system: a5200
component: "Reliance on title-screen state"
question: "Does software depend on incidental state left by the original screen?"
impact: low
impact_note: documented addresses are kept
filed_from: "[open BIOS contract](../../firmware/a5200-open/README.md) (#469)"
---
# U-1957 — reliance on state left by the 5200 title screen

## Question

Does software depend on the original screen's display list bytes, bitmap or character
contents, temporary RAM, Y register, colour phase in `$08`, or the time spent before
handoff?

## Why it matters

The open BIOS draws its own screen, so these differ from the original by design.

## What the references say

The original leaves its screen displayed with VBI and DLI running (`official`, firmware
analysis). Altirra 4.40's replacement ROM uses a different screen and notes that one title
needs the display list at `$2000` and another needs black COLPF3
(`src/Kernel/source/SuperKernel/main.xasm:288-300`, `single-source`). No scan can settle
whether a title reads the other state.

## How it could be settled

Run titles with both images and compare reads of `$1000–$3CFF` and page zero before the
title first writes them, together with what stays on screen during its startup.

## Current implementation choice

Keep the documented addresses, shadows and row locations. Draw original artwork and leave
the other incidental values free.
