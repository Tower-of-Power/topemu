---
system: md
component: "Mapper required by the owner's RoadRash_v1.0.1 image"
question: "Which board or emulator compatibility convention does the reported > 32 MiB image require? Does it use SSF-FS, ordinary wide bank writes, or another device?"
impact: unrated
---
# U-0534 — Mapper required by the owner's RoadRash_v1.0.1 image

- System/component: `md` / cartridge selection
- Status: open, 2026-12-09

## Question

Which board or emulator compatibility convention does the reported > 32 MiB
image require? Does it use SSF-FS, ordinary wide bank writes, or another device?

## Why it matters

The loader returns `NeedsBoardProfile(LargeImage)`. The filename and reported
PicoDrive boot do not identify its mapper or show that later banks work.
No owner file or header was available in this research.

## What the references say

[cartridge mappers](../../crates/top-cart/src/mapper.rs) §2 documents PicoDrive's
size-based SSF selection and unmasked indices (`single-source`, pinned P).
Its §3 contrasts vendor-documented PRO/MegaSD capacities and SSF-FS's guest
software fallback (`official` vendor contracts). These are compatible leads,
not evidence about this specific image (`unknown`).

## How it could be settled

Follow the metadata/header checklist in that spec §5, then locally trace
bank writes and save/file-I/O use. Compare against author documentation or
an identified hardware/firmware run. Use only hashes and observations in the
repository; do not submit ROM bytes, code, assets or dumps.

## Current implementation choice

`Mapper::Ssf` remains six bits. The owner-approved `SsfWide8` compatibility
profile in [cartridge mappers](../../crates/top-cart/src/mapper.rs) uses
eight-bit indices, complete 512 KiB banks, a fixed slot 0, the 4 MiB aperture
and independent standard SRAM. It is automatic for otherwise unidentified
images over 32 MiB through 128 MiB and available explicitly. This is
`single-source` compatibility policy, not hardware verification or resolution
of this unknown. No filename/title special case is introduced.
