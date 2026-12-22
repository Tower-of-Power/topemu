---
system: mcd
component: "CDC decoder / reset"
question: "Which block first gives reliable HEAD/STAT/PT after each decoder transition, how long /DECI lasts, what reset keeps, and is the selector 4 or 5 bits per board?"
impact: medium
impact_note: "loaders time header reads from DECI"
---
# U-0210 — CDC decoder pipeline, reset state and selector width per silicon/board

- System: `mcd`
- Component: LC8951-class CDC (decoder, registers, reset)
- Impact: **medium** — boot and loader code that polls HEAD/STAT/DECI right after enabling the decoder or after reset
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).
- Filed by: R-MCD-CD review (opus-5.5), 2026-11-30, from spec item N1 of [`crates/top-core/src/mcd/cdd.rs`](../../crates/top-core/src/mcd/cdd.rs)

## Question

On each Mega CD board/CDC part:

1. After each decoder-mode transition, which block first gives reliable HEAD0–3, PT, STAT0–3?
2. How long is /DECI active per control combination?
3. What survives a RESET-register write, the /RESET pin and power-on (SRAM, WA, PT, HEAD)?
4. Does writing PT start a correction pass?
5. Are COMIN/SBOUT and their handshake pins connected?
6. Is the register selector four or five bits wide, and what is the CDC part number on each board?
7. With CD-DA playing, pause/seek active, or deliberately sync-looking audio/raw
   bytes, which input bytes, generated sync, HEAD/STAT/PT/WA changes and /DECI
   does each SYIEN/SYDEN/DSCREN/MBCKRQ combination produce? Does the board's
   data/music selection gate CDC input independently of those controls?

## Why it matters

The decoder has no FIFO backpressure, so the BIOS and loaders time their header reads from /DECI. A wrong first-valid block, or a wrong DECI width, shifts every sector check and IRQ5-based poll loop.

Mode 1 drivers can poll CDC while playing audio. Silence at the decoder input
is not implied by silence/data routing at the DAC. The MSU-MD H2 trace must
include this path before certifying a driver that relies on it.

## What the references say

- **Sanyo LC8950/LC8951 design manual, Appendix E pp.107–108** (`official`) — gives a decoder-mode table, and under it the rule to ignore the first block, or first two blocks, after a transition out of WRRQ=0 / DECEN=0. The OCR is damaged where the transitions are named. /DECI is active for about 2750 µs in monitor mode, 1800 µs for Mode 1 or Mode 2 Form 1, and 1500 µs for Mode 2 Form 2.
- **Same manual §§11.8–11.12, 12.4** (`official`) — after reset, the header and write-address contents are undefined and the controls are cleared. Writing PT “directs the chip to perform error correction” on the selected block.
- **krikzz mcd-verificator @20c883b, test_cdc_new.c:1236–1266** (`single-source`, author's expectations) — expects 49±1 polls with DECI low and 72±1 with it high in one program. The author's comment says DECI resets “at about 40 % of a frame”, which disagrees with the datasheet widths.
- **Genesis Plus GX @2499cd3, cdc.c:482–493** (`single-source`) — uses a fixed 267000-cycle window (~5.34 ms at 50 MHz), fitted to that test. Its cdc.c:72–85 uses a four-bit selector on LC8951/LC89515 and a five-bit selector on LC89513K boards (CDX, Wondermega M2, X'Eye).
- **BlastEm @1935a96, lc8951.c:90–105, 174–191** (`single-source`) — five-bit selector on all models. A comment records inconclusive tests of the PT-write trigger.
- **Sega Mega-CD Software Development Manual, `$FF8004`** (`official`) — the gate exposes CA3–CA0, and the text sends readers to the *LC89510* manual. The desk documents do not name the CDC part on each board.
- **[Drive spec, “CD-DA and subcode”](../../crates/top-core/src/mcd/cdd.rs)** —
  inherited research records differing audio/pause/seek decoder models and an
  internally generated-sync probe. Sanyo §§11.8–11.16,12.5–12.6 and Appendix E
  describe decoder/sync controls (`official`), but do not establish the Sega
  board's audio-input wiring or complete control-dependent results (`unknown`).
  R0 read the spec, not the cited emulator implementations; it adds no fresh
  silicon result.

## How it could be settled

Use an E1.7 sub-CPU probe on authored Mode 1 and XA discs:

- Toggle DECEN, WRRQ and P/Q at known sector phases, and log HEAD/STAT/PT/WA per block plus DECI timing against the gate stopwatch into backup RAM.
- Repeat across the RESET register, warm reset and power-on.
- Read the selector wrap after 16 accesses.
- Use authored audio with and without raw sync/header-like patterns. Sweep
  SYIEN/SYDEN/DSCREN/MBCKRQ and DECEN/WRRQ across audio/data transitions,
  pause and seek. Capture CDC input clocks/bytes, CDD D/M, /DECI and gate IRQ5;
  log HEAD/STAT/PT/WA. Separate board input gating from internal sync generation
  and decoder status windows; identify board/part and input phase.

Do this on MCD1, MCD2, CDX/Multi-Mega, Wondermega and X'Eye. Read the CDC part marking on each board.

## Current implementation choice

The LC8951 baseline retains separate 16-bit WA, PT and DAC registers over the wrapping 16 KiB SRAM. The normalized input has no erasure metadata. The streaming profile takes a raw byte every 96 drive edges, publishes monitor status before the next block sync and capture-only status after the incoming block, completes the preceding buffered block in streaming P/Q mode, and uses the nominal mode-specific valid width from S Appendix E. Strict execution stops when entering the unresolved first-valid pipeline. External status/command wiring, erasure-flag access and repeat correction remain unknown.

In streaming P/Q mode, a pause or seek leaves the last complete captured
block buffered while DECEN and WRRQ remain enabled. The first decoder IRQ
after data delivery resumes therefore reports the block captured before
the break. This is a deliberate playable-profile choice. The corresponding
silicon behavior remains unknown.

The authored XA Form 1 generator uses zero header bytes for its P/Q parity. Its own output cannot establish the LC8951 XA correction input. A legible XA coding specification or a board capture of a deliberately corrupted XA sector would settle this. The streaming decoder checks XA EDC and reports this file when XA P/Q is requested. Mode 1 P/Q uses the ECMA-130 layout.

During audio tracks the current profile sends sectors only to the DAC. An enabled decoder receives no bytes. CTRL1 SYIEN, SYDEN and DSCREN have no effect on the normalized input stream. With MBCKRQ clear, the raw mode byte selects the EDC range and form rules even when MODRQ disagrees. STAT2 bit 3 reports MODRQ, and monitor mode retains the previous STAT0. Power-on and internal RESET expose HEAD 00 00 00 01 and STAT 00 00 00 80, including on strict reads. These are fixture values for fields whose reset contents the manual leaves undefined.

This audio/CDC choice is not a hardware prohibition and currently need not
raise a stop. R0 explicitly extends this entry rather than filing a duplicate
unknown. H2 must pull in the required reviewed audio/raw-sync hardware slice
if the selected driver depends on it. No compatibility bypass is introduced.
