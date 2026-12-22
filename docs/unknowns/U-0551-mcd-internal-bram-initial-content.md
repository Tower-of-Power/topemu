---
system: mcd
component: "Internal backup RAM"
question: "What does a never-written or battery-dead internal BRAM hold?"
impact: low
impact_note: first boot with no save file
filed_from: "Mega CD disc-boot spec (`crates/top-core/src/mcd/mod.rs`) on 2026-12-10"
---
# U-0551 — Contents of a never-written or battery-dead internal backup RAM

- System: `mcd`
- Component: Internal backup RAM (8 KiB, battery-backed)
- Impact: **low** — what the BIOS sees on first boot with no save file
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does the internal backup RAM hold when the battery has never been charged or has failed? Zeroes, ones, a pattern, or random contents that differ per unit and per power cycle?

## Why it matters

With no persisted image the emulator must pick power-on contents. The BIOS decides from them whether the store is formatted. An unformatted store changes what the BIOS and games show (format prompt, refusal to save). A fill that accidentally matches a valid directory would hide that path.

## What the references say

- **Mega-CD Hardware Manual p. 15** (`official`) — Internal backup is battery-backed, 8 KiB on odd addresses. No power-on content is given.
- **G `scd.c:1786`** — Clears the store to zero at initialization. Its libretro frontend then writes a formatted directory into a store that is not formatted (`libretro/libretro.c:1136–1149`). That is host convenience, not hardware.
- No inspected reference models random or decayed contents.

## How it could be settled

Remove the battery (or discharge the backup capacitor) on a Model 1 and a Model 2, power on, and dump `$FE0001–$FE3FFF` odd bytes through a Mode 1 test cartridge across several power cycles.

## Current implementation choice

Spec [`crates/top-core/src/mcd/bram.rs` §5.1](../../crates/top-core/src/mcd/bram.rs) adopts G's zero fill for an absent save file and forbids host-side formatting. No code yet. No hack is registered.
