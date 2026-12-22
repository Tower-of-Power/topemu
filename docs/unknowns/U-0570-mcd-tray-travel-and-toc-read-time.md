---
system: mcd
component: "Tray / mechanism"
question: "How long do tray open/close and the post-close TOC read take, and what does the drive report meanwhile?"
impact: low
impact_note: disc swap timing
filed_from: "disc-media spec (`crates/top-content/src/disc/stream.rs`) on 2026-12-10"
---
# U-0570 — Mega CD tray travel and TOC read time

- System: `mcd`
- Component: CD drive mechanism / tray
- Impact: **low** — disc swap and the first TOC answer after a close; software that times the tray
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

After an open (guest command D, the Model 1 eject button or the Model 2 lid) and after a close (command C or the button), how long does the mechanism take, and what does the drive report meanwhile (tray moving, focus, reading TOC)? How long after a close until a TOC answer is valid on each mechanism?

## Why it matters

The BIOS CD player and multi-disc games poll the drive across a swap. An instant model can answer sooner than any console, and a game that waits a fixed time before checking could behave differently. It also sets the earliest valid TOC after insertion.

## What the references say

- **G `libretro/libretro.c:2698–2714`, `cdd.c:2310–2352`** — Open and close are instant. Close goes straight to "reading TOC" when a disc is loaded and to no-disc otherwise.
- **B `cdd_mcu.c`** — Has a tray-moving status (`DS_TRAY_MOVING`) and refuses commands in it. Runtime disc swap is not modelled.
- **A `cdd.cpp:538–577`** — Insert reads the TOC and eject clears to no-disc, with no tray delay.
- **`crates/top-core/src/mcd/cdd.rs` "Command and status space"** — RS0 `$E` is "tray moving" by name only. Its timing is unknown.

## How it could be settled

On a Model 1 and a Model 2, a Mode 1 cartridge polls CDD status every report while the user opens and closes the tray (and lid), then sends a TOC request until it succeeds. Record the sequence and count of RS0 values per mechanism, with and without a disc.

## Current implementation choice

[`crates/top-core/src/mcd/cdd.rs` §3.2](../../crates/top-core/src/mcd/cdd.rs) adopts G: open and close are instant, and a close with a disc enters "reading TOC". Implemented by M2d for host tray controls as well as guest C/D. No hack is registered.
