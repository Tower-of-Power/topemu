---
system: md
component: "Retail SVP accesses after the internal-ROM bootstrap"
question: "Do retail Virtua Racing paths outside the traced boot, attract demo and beginner race access IROM for instructions or data? Which documented bootstrap effects would a clean-room firmware-free model need to reproduce?"
impact: unrated
impact_note: "retail paths outside the headless trace and SVP homebrew"
---
# U-0197 — Retail SVP accesses after the internal-ROM bootstrap

- System — `md`
- Component — SVP program memory
- Impact — retail paths outside the headless trace and SVP homebrew.

## Question

Do retail Virtua Racing paths outside the traced boot, attract demo and
beginner race access IROM for instructions or data? Which documented
bootstrap effects would a clean-room firmware-free model need to reproduce?

## What the references say

HB documents reset through the internal ROM, default IRAM handlers that
dispatch back into IROM, and callable helpers in that ROM (`hw-measured`
for the recovered contents). The retail IROM traces (note 6) in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs)
describe the access observations from Tower of Power (`single-source`
emulator evidence). Real-hardware retail traces, the complete mode and
track matrix, and warm-reset coverage remain open.

## How it could be settled

Capture IROM program-port addresses or instrument the physical cartridge's
IRAM entry and compare the documented boot state. Check other courses,
two-player and time-trial modes, diagnostics, and warm reset for all retail
revisions. Retain address and event metadata only.

## Current implementation choice

Use the caller's IROM when supplied. Without one,
[HACK-0010](../hacks/HACK-0010-svp-cartridge-boot.md) selects cartridge entry
and exposes the registered compatibility hypothesis. Exact stops on
the first later program-memory access in the missing range.
