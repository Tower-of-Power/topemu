---
system: mcd
component: "Subcode buffer"
question: "When are subcode words, STA, SAOR and IRQ6 published, and what do the sync slots read?"
impact: low
impact_note: "BIOS-owned; CD+G and diagnostics"
---
# U-0213 — Subcode buffer publication, SAOR and IRQ6 phase

- System: `mcd`
- Component: gate-array subcode buffer (`$FF8068`, `$FF8100–$FF817F`)
- Impact: **low** — the BIOS owns subcode, so it matters mainly for CD+G players, BIOS timing and diagnostic software
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).
- Filed by: R-MCD-CD review (opus-5.5), 2026-11-30, from spec item N4 of [`crates/top-core/src/mcd/cdd.rs`](../../crates/top-core/src/mcd/cdd.rs)

## Question

1. Does the 64-word subcode buffer fill progressively or all at once? What do the two sync-slot bytes read as?
2. When does STA update relative to the writes and to IRQ6?
3. Exactly when does SAOR set? The manual's wording reads “when writing in 32 bytes” in a damaged scan.
4. What appears on a read-write collision?
5. What is written when Q is missing or has a bad CRC?

## Why it matters

The packing (P in bit 7, high byte first) and the 98-byte stride are agreed. The publication point and the IRQ6 phase are modelled three different ways.

## What the references say

- **Sega Mega-CD Hardware Manual p.55** (`official`) — gives STA6–1 as the top address, SAOR as an overrun flag cleared by SYNC, and a 64-word buffer. The BIOS controls subcode. The timing diagram there is not legible in the desk OCR.
- **Genesis Plus GX @2499cd3, cdd.c:1759–1802 and ares @1875ec6, cdd.cpp:302–330** (`consensus`) — write 48 words at once per sector, advance the pointer by 98 bytes mod 128, then raise IRQ6.
- **BlastEm @1935a96, cdd_mcu.c:719–754** (`single-source`) — updates progressively, writes sync bytes 9F/FD, and raises IRQ6 near the block boundary.

## How it could be settled

Use an E1.7 sub-CPU probe on an authored disc with walking-bit subcode. Snapshot all 64 words, STA and SAOR at IRQ6 and at stopwatch offsets after it, over several wraps. A logic-analyser capture of the subcode input and the gate writes would give the phase directly.

## Current implementation choice

The normalized-sector profile uses the atomic G/A publication model. It leaves the sync word untouched and publishes the 96 supplied symbols, then raises the level-6 source for reception at the gate. The top address advances by 98 modulo 128. Strict mode reports this file before publication. The fixture exercises wrapping and both register mirrors with supplied P–W, including index zero.
