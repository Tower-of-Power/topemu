---
system: md
component: "MD VDP command word"
question: "Does command bit CD4 do anything beyond locking a read and being ignored on a write?"
impact: low
impact_note: those two effects are specified
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0116 — Does CD4 do anything beyond destination select?

- System: `md`
- Component: MD VDP command word
- Impact: **low** — the read-lock and the write-ignore are specified; anything further is not
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Command-word bit CD4 makes a read invalid (the data port locks) and is ignored on a write. Does the bit have any further effect?

## Why it matters

An earlier reading treated CD4 as a write selector. The revised spec rejected that. A test that still expects CD4 to retarget a write is testing the rejected rule. A test that expects some other side effect has nothing to assert until this is closed. A DMA whose code is a read is [U-0111](U-0111-md-vdp-dma-read-and-nontarget-copy.md).

## What the references say

- **crates/top-vdp/src/lib.rs, command word** — Genesis Plus GX decodes a data-port read with `code & 0x1F` (cases 0x00 VRAM, 0x04 VSRAM, 0x08 CRAM, 0x0C the 8-bit VRAM read) and decodes writes with `code & 0x0F`, so bit 4 is ignored for the destination. ares sets an internal "command ready" flag from CD4 OR CD0; that flag is not a destination select. Confidence: `consensus` of those decode rules that CD4 does not retarget a write. Further effects `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md, V-02c** — Exodus write decode uses the low 4 bits; read decode uses the low 5 bits, so a read with CD4 set falls into the invalid/lock-up range. BlastEm dispatches writes on `cd & 0xF`. "CD4's hardware effect should be treated as `unknown` pending the Nemesis FIFO ROM, not as a write selector." The spec adopted that split.
- **crates/top-vdp/src/lib.rs, revision note** — "CD4 makes a write" was removed as a divergence because the re-read showed it does not.

## How it could be settled

Nemesis's VDP FIFO Testing ROM on hardware. The spec's command-code test row already requires: a write with CD4 set still hits the low-four-bit target, and an invalid read does not complete. Any further effect the ROM reveals (a stuck flag, a FIFO change, a lock that a later command does not clear) is the rest of this entry.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-vdp/src/lib.rs`, command word): a read with CD4 set locks the data port. A write ignores CD4 and uses the low four bits. No further effect is specified.
