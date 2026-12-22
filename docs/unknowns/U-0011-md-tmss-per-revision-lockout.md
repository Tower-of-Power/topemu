---
system: md
component: "TMSS"
question: "What is the exact TMSS lock-out behaviour on each board revision, and is the 315-5402 (MD1 VA5) TMSS actually broken?"
impact: medium
impact_note: boot path differs per board
---
# U-0011 — TMSS behaviour per revision, including the 315-5402 question

- System: `md`
- Component: TMSS
- Impact: **medium** — boot path differs per board
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What is the exact TMSS lock-out behaviour on each board revision, and is the 315-5402 (MD1 VA5) TMSS actually broken?

## Why it matters

TMSS determines whether unlicensed/homebrew headers boot at all on later boards. Sprite Masking Test ROM failing under TMSS (Genesis Plus GX #69) shows boot-condition sensitivity. Flash-cart and homebrew boot testing needs per-revision truth.

## What the references say

- **docs/research/docs-census.md, §12** — `partial`: Technical Bulletin #18 (official, software side), the md.railgun.works TMSS disassembly, SEGAChips (`single-source`); the 315-5402 'broken TMSS?' note is unproven.
- **docs/research/docs-census.md, §9.2** — VA5 has 315-5402 (arbiter+I/O, 'broken TMSS?'), VA6 has 315-5433 with TMSS (SEGAChips, `single-source` for the broken claim).
- **docs/research/known-bugs.md, rows MD-030, MD-135** — TMSS boot-condition failure and a cartridge-specific TMSS bypass mapping (`single-source`).

## How it could be settled

Self-measuring ROM (E1.7): boot the same header variants (valid, missing, and malformed TMSS writes) on each revision, record boot/reset behaviour in save RAM. Document route: TMSS disassembly plus TB #18 to define the variants worth testing.

## Current implementation choice

The early board (`tmss=false`, version 0) leaves canonical TMSS accesses
unacknowledged, per [the bus spec](../../crates/top-core/src/md/board.rs).
On TMSS-enabled boards the implementation stores signature words and currently
permits VDP decode only while both equal the valid signature. A later zero
write therefore removes authorization. This describes the current model;
physical re-lock timing and per-ASIC behavior remain `unknown`. No new hack
is registered by this investigation.

## reference 368 zero-overwrite evidence (2026-12-07)

The six-hash research note
records hash-only emulator traces at `f92f81ce`. All six stop at a word write
of zero to `$A14000` on the early profile. A firmware-free TMSS/version-1
passthrough control accepts the write; three reach a later VDP write and
stop under the current signature comparison. The other three were observed
at PCs after the acknowledged zero write, without another VDP access in the
captured interval. These observations identify an affected
software cluster; they do not prove a hardware response or a cartridge device.
No external emulator source or console firmware was read.

Extend the synthetic hardware experiment above: write the valid signature,
perform a VDP transaction, overwrite either signature word with zero, and
perform another VDP transaction. Sweep the overwrite around the first VDP
boundary. Capture `/DTACK`, CPU reset and video authorization on named ASICs,
plus canonical `$A14000` word-write termination on a no-TMSS board. This
separates initial acceptance from later re-lock and absent-register decode.
archived project notes question/evidence: message 1669 (`genesis`); no new hardware
answer was available when submitted. Any implementation change needs its
own reviewed spec amendment before implementation.
