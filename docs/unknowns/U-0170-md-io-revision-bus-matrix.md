---
system: md
component: "I/O chip registers"
question: "Per I/O implementation, what are the Version nibble and bit 4, DISK with each add-on, upper-lane and alias decode, S-Ctrl readback and power-on/reset latch values?"
impact: medium
impact_note: boot code and drivers read these on every board
---
# U-0170 — I/O chip revision and bus matrix

- System: `md`
- Component: I/O chip (Version, Data/Control/serial registers)
- Impact: **medium** — boot code, region checks and peripheral drivers read these registers on every board
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For each I/O implementation (discrete 315-5309 / YM6046, FC1004, FF1004, FJ3002 and the later integrated parts, plus Mega CD and 32X CD compositions), what are:

1. the Version nibble and reserved bit 4;
2. the DISK (bit 5) level with each add-on, and whether EXT exists;
3. word and even-byte reads (upper-lane contents) and even-byte writes;
4. whether `$A10020–$A100FF` mirrors the 32-byte register block, floats, or decodes reads without side effects;
5. which S-Ctrl bits read back (manual: bits 7–3; MacDonald: bits 7–4);
6. the power-on Data, TxData and Control contents, and which of them survive the reset button and the 68000 `RESET` instruction?

## Why it matters

Software fingerprints boards through the Version nibble and the disk bit. An alias that mirrors on one board and floats on another changes what a stray write does. Power-on latch contents become visible as soon as software switches a pin to output without first writing Data.

## What the references say

- **../../crates/top-io/src/lib.rs, Bus and pin model / Version / Divergences** — the manual defines only the low byte and version 0 (`official`). MacDonald's US pre-TMSS dump reads Version `$A0`, Data `$7F`, Control `$00`, TxData `$FF`, RxData `$00`, S-Ctrl `$00`, with even-byte reads equal (`hw-measured`). A Genesis 2 reads `$A1`, or `$81` with Sega CD (`hw-measured`).
- **Nuked-MD FC1004 model** (`iochip.c`) — VER hard-wired to 1 and bit 4 zero. Reads and writes are decoded only at `$A10000–$A1001F`, and a word read duplicates the byte on both lanes. Control and S-Ctrl are reset, while Data and TxData are not reset. Bits 7–3 of S-Ctrl are stored (`single-source`, die-derived).
- **ares** mirrors `$A10020–$A100FF` onto the block (`single-source`). **GX** resets TxData to `$FF/$FF/$FB` and Data to `$00` (`single-source`).
- **../../crates/top-core/src/md/board.rs (prior discussion)** — baseline `$A10020–$A100FF` float/discard. A 32-byte mirror on discrete boards is a hypothesis.
- **docs/research/reviews/spec-io-review-opus.md** — R43 reviewer. Confirmed the FC decode range and the S-Ctrl bit 3 storage in a harness. Added the MacDonald/manual S-Ctrl readback disagreement.

## How it could be settled

Self-measuring ROM (the register-lane test in the ../../crates/top-io/src/lib.rs test plan): on revision-labelled boards, read every address `$A10000–$A100FF` as even byte, odd byte and word. Interleave known open-bus values to tell float from mirror. Write upper-only and lower-only bytes and read back. Write `$FF` to S-Ctrl and read it back. Preload Data while every pin is an input, then switch direction and read. Repeat from cold boot, reset button and `RESET`, with and without Mega CD and 32X. Store the results in save RAM.

## Current implementation choice

`crates/top-io` (prior discussion, reviewed in R3f). No hack is registered. Decode `$A10000–$A1001F`, both byte lanes read the register, word reads duplicate it on both lanes, only lower-lane writes take effect, Long accesses are open bus. Reset values are MacDonald's dump and are fixed, not per profile: Version from `Identity`, Data `$7F` (including the hidden latch), Control `$00`, TxData `$FF`, RxData `$00`, S-Ctrl `$00`. RxData read side effects also happen on the even-byte alias.

Spec interim (`../../crates/top-io/src/lib.rs`): decode `$A10000–$A1001F` only, as in ../../crates/top-core/src/md/board.rs. Version from board profile plus the disk line. Control and S-Ctrl reset to `$00`. Data and TxData reset values per profile, with MacDonald's dump as the default.
