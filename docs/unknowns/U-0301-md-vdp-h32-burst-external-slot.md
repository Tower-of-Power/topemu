---
system: md
component: "MD VDP slots (H32)"
question: "Is the H32 mid-burst external slot at slot 156 (Kabuto) or 157 (die model, BlastEm)?"
impact: medium
impact_note: "one H32 FIFO slot and CRAM-dot X (265 vs 267)"
filed_from: "VDP implementation questions (VDP-Q, prior discussion and reference 164) on 2026-11-30"
---
# U-0301 — H32: where is the external slot inside the sprite-pattern burst?

- System: `md`
- Component: MD VDP slots (H32)
- Impact: **medium** — one H32 FIFO/DMA opportunity per line moves by one slot (two pixels), and the CRAM dot of that slot moves from X = 265 to X = 267
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

After the two end-of-tiles external slots (E12, E13 at slots 141–142), is the H32 burst `s × 13 ~ s × 13 ~` (Kabuto) or `s × 14 ~ s × 12 ~` (die model, BlastEm)? In other words, is E14 at slot 156 or at slot 157 (internal H `0x123`)?

## Why it matters

H32 titles that push CRAM or VRAM writes during the right border, or that time FIFO writes to the slot, see a two-pixel shift. Raster-effect homebrew in H32 depends on the exact slot. It also decides whether the H32 CRAM-dot X column is entirely the H40 rule (E14 at 265) or has one exception (267).

## What the references say

- **Kabuto, memory access pattern** — `H32: … ~ ~ s × 13 ~ s × 13 ~`. `hw-measured`, one author. He gave no X anchor for H32.
- **Nuked-MD sim (2026-11-30)** — the VRAM-bus trace of an active H32 line has external slots at internal H `0x103`, `0x105`, then 14 sprite fetches, the external at `0x123`, 12 sprite fetches, and the external at `0x1E7`. A CRAM-write loop changes the backdrop at X = 235, 237 and 267. `hw-measured` by die analysis.
- **BlastEm (`1935a966:vdp.c`, H32 line)** — the external slot after the sprite-scan start is at its `hslot` 145 (internal H `0x122`–`0x123`), with sprite slots 136–144 and 146 onward. That agrees with the die model.
- ares and Genesis Plus GX do not schedule this slot individually.

## How it could be settled

A direct-colour-style capture in H32: stream CRAM writes during active display and record the X of the dot in the right border (265 versus 267). Or a self-measuring ROM: sweep a single FIFO write across the end of an H32 line and timestamp completion with the HV counter.

## Current implementation choice

The H32 table and implementation use slot 157 (X = 267) from the die model. Console confirmation remains open.
