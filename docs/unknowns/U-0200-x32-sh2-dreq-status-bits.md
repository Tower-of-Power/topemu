---
system: 32x
component: "32X SH-2 DREQ control"
question: "Do SH-2 $4006 bits 15/14 report the DREQ FIFO or the frame-buffer write cache Sega names, and at what granularity?"
impact: medium
impact_note: "SH-2 polling code reads them"
---
# U-0200 — What the SH-2 side of the DREQ control register reports in bits 15/14

- System: `32x`
- Component: 32X system register $20004006 (SH-2 DREQ control)
- Impact: **medium** — SH-2 code that polls these bits (DREQ receivers, framebuffer writers) behaves differently under each reading
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

SH-2 register $20004006 bits 15 and 14 are named FULL and EMPTY. Do they report the 68000→SH-2 DREQ FIFO (the MD side's bit 7 FULL is that FIFO), or the SH-2 frame-buffer write cache (the four-word write queue), as Sega's register description says? If they report the DREQ FIFO, is EMPTY per word, per four-word block, or something else?

## Why it matters

[crates/top-core/src/x32/mod.rs](../../crates/top-core/src/x32/mod.rs) originally presented these bits as DREQ FIFO status marked `official`. The manual text does not say that. A DREQ receiver that polls EMPTY, or a renderer that polls a write-cache flag before handing FM back, gets a different answer under each implementation.

## What the references say

- **Sega 32X Hardware Manual MAR-32-R4, p. 32**, and **MAR-32-R8, p. 30** — SH side $20004006: "Full: Frame Buffer, Write Cache Full (0 space, 1 no space)" and "EMPT: Frame Buffer, Write Cache Empty (0 data, 1 no data)", followed by "See explanation of MEGA Drive register for more." (`official` text, but the cross-reference to the MD DREQ register suggests a labelling error is possible).
- **ares@1875ec6 `ares/md/m32x/io-internal.cpp:31-38`** — bit 14 = DREQ FIFO empty, bit 15 = DREQ FIFO full, at word granularity (`single-source`).
- **jgenesis@c00da91 `backend/s32x-core/src/registers.rs:138-144,406-413`** — bit 15 = DREQ write block occupied, bit 14 = SH-2 read block not ready, at block granularity (`single-source`).
- **S32X_MiSTer@28ab9a4 `rtl/32X/IF.sv:595,650-660`** — bits 15/14 = DREQ FIFO full/empty from an eight-word occupancy count (`single-source`).
- **PicoDrive@26ecb2b `pico/32x/memory.c:13,761-762`** — register-map comment names them "fUll[fb] Empt[fb]" and the read returns EMPTY=1, FULL=0 constantly, following the manual's frame-buffer label (`single-source`).

Three implementations agree on "DREQ FIFO" but disagree on granularity; one follows the manual. Nothing measured.

## How it could be settled

Self-measuring ROM: (1) with no frame-buffer writes pending, push 0–8 words into the DREQ FIFO with the DMAC idle and record SH-2 $4006 bits 15/14 after each push and after each SH-2 FIFO read; (2) with the DREQ FIFO idle, issue 0–6 back-to-back SH-2 frame-buffer writes from cache-resident code and sample $4006 immediately after each. Whichever stimulus moves the bits answers the question; the counts at which they flip give the granularity.

## Current implementation choice

The cartridge board model returns zero in both disputed status bits and reports U-0200 on an SH read that samples them. MD FULL follows the occupancy of the selected four-word write block.
