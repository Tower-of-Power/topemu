---
system: 32xcd
component: "32X CD combined system"
question: "How do the 32X and Mega CD interact beyond Technical Bulletins #13/#33: combined memory maps, boot acceptance per region/BIOS combination (pure dis..."
impact: high
impact_note: "32X CD is the project's defining configuration"
---
# U-0058 — 32X + Mega CD interaction, regional boot, and CD streaming behaviour

- System: `32xcd`
- Component: 32X CD combined system
- Impact: **high** — 32X CD is the project's defining configuration
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How do the 32X and Mega CD interact beyond Technical Bulletins #13/#33: combined memory maps, boot acceptance per region/BIOS combination (pure disc and Mode 1), and checked CD-streaming behaviour into SH-2 code?

## Why it matters

The five CPUs have two boot paths. A cartridge-assisted launch does not validate the pure-disc handoff. The streaming checks need separate firmware, ownership and delivery milestones in each mode.

## What the references say

- **docs/research/docs-census.md, §12** — 32X+Mega CD interaction beyond TB #13/#33 is 'mostly `unknown`' (plus SpritesMind t=1279). TB #13 (CD precaution) and #33 (backup RAM with 32X CD) flagged for platform 32x_scd.
- **docs/research/known-bugs.md, Open hardware questions and rows 32XCD-002/003/012/013** — pure-disc boot failures (MAME 0.288 to BIOS CD player, Fusion freeze at 32X leg), PicoDrive substitute boot-ROM delay, MAME combined drivers MACHINE_NOT_WORKING (`single-source`).
- **docs/research/test-rom-census.md, §6 gap 9 and §4.1** — no checked CD32X streaming test exists; Fusion is a game whose golden is 'runs correctly' (`unknown` for checked behaviour).

## How it could be settled

Boot a self-measuring disc via the `_CD_` path. Stream known sectors
through Main to the SH-2, checksum the delivered data and store timing
and checksum results in backup RAM. Repeat for Mode 1 and for each
region and BIOS combination on hardware. The composition spec now
cites both bulletins.

## Current implementation choice

[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) defines the M6 baseline
for both modes. Use ares for composition and 32X, Genesis Plus GX for
CD devices, and the documented Play line-slice exception. The contract
precedes combined implementation.
[U-0800 through U-0808](INDEX.md) track the remaining hardware and media
questions, including [region acceptance](U-0803-32xcd-regions.md) and
[streaming visibility](U-0804-32xcd-visibility.md). No new hack.
