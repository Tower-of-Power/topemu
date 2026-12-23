---
system: 32x
component: "32X bus contention"
question: "What are the exact cycle costs of 32X bus contention: dual-SH-2 SDRAM/ROM/framebuffer arbitration, SH-2 ROM reads stalled by the 68K and by RV=1, a..."
impact: high
impact_note: "no emulator is a trustworthy 32X timing oracle today"
---
# U-0049 — Exact 32X bus contention: dual-SH-2, 68K, ROM RV=1, SDRAM budgets

- System: `32x`
- Component: 32X bus contention
- Impact: **high** — no emulator is a trustworthy 32X timing oracle today
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the exact cycle costs of 32X bus contention: dual-SH-2 SDRAM/ROM/framebuffer arbitration, SH-2 ROM reads stalled by the 68K and by RV=1, and the resulting per-frame render budgets?

## Why it matters

This is the single largest 32X unknown. Emulator frame cadence already diverges at fixed poses (ares 593 vs PicoDrive 300 fresh presentations per 600 fields on identical colour data), and homebrew renderers budget against hardware, not against any emulator. Includes the unexplained cart-to-framebuffer path cost anomaly from the desk notes.

## What the references say

- **docs/research/emulator-census.md, §3.2 item 2** — ares TODO on 68K-bus stalls with flat waits (ROM 6, FB 5, SDRAM 0); jgenesis reference 556 (RV=1) and reference 493 (memory benchmark); MiSTer S32X #37; 'No current software emulator can be trusted alone... real hardware measurements (HARDWARE-LAB-QUEUE.md) are required' (`official`/`single-source`/`unknown` exact counts).
- **docs/research/known-bugs.md, Open hardware questions and rows 32X-004/32X-021/32X-025/32X-026** — fade deadline met in emulators but missed on console (`hw-measured`), RV=1 checksum failures on console (`hw-measured`), SDRAM benchmark divergence, fixed-pose cadence divergence (`single-source` desk benches).
- **docs/research/sh2-deep-dive.md, §7.2/§7.5** — MAR-32 wait table is `official` text (cartridge 6-15 waits, SDRAM read fixed 12/8 words, write fixed 2) but 'stays official text, not hw-measured' until a board measurement exists; jgenesis/ares simplifications itemised.
- **docs/research/reviews/stack-review-fable.md, §2.4** — desk cart-to-framebuffer cost anomaly 'nobody has explained', expects an unknowns entry (`[desk]`).
- **docs/research/test-rom-census.md, §6 gaps 1-2** — no SH-2 cache-timing, contention, DIVU-timing or interrupt-latency suite exists (`unknown`).

## How it could be settled

Self-measuring dual-SH-2 ROM (E1.7): calibrated copy/fill kernels over SDRAM, cartridge ROM (RV=0/1) and framebuffer, run single- and dual-CPU at swept phases, FRT-timed, budgets stored in save RAM; PAL and NTSC runs. Logic-analyser capture of contested bursts is the arbitration tie-breaker. This ROM is the highest-priority E1.7 deliverable after the template.

Include an uncontended SH-2 cartridge baseline. Run the kernel from SDRAM with RV=0, the other SH-2 parked in an internal loop and the 68000 parked in work RAM. Time with the FRT, over enough iterations to average out its prescaler:

1. One word read per iteration through the uncached alias (`$2200_0000` region).
2. One read per iteration through the cached alias (`$0200_0000` region), advancing 16 bytes each time so that every read is a cold line fill. Purge the cache before each pass and never repeat an address within one.
3. The same two loops against SDRAM (`$2600_0000` and `$0600_0000`) as controls, and an empty loop to subtract the overhead.

Report clocks per word and per line fill. The current Play model charges +6 clocks per cartridge word and +12 more per cartridge line fill. The +6 matches the low end of the MAR-32 range above. Neither charge has a hardware measurement behind it. [HACK-0027](../hacks/HACK-0027-x32-fast-cartridge-rom.md) optionally waives both and does not depend on the result.

## Current implementation choice

The 4e-2a cartridge model uses the ordering in ADR-0012, the R4 nominal
SH-side minimum (8 clocks) and the existing MD and Z80 bridge models. The
model's ready, effect and end edges are deterministic. Exact physical
timings and the data returned by a read that begins with RV set still
need hardware captures.

## Epoch 26 development profile

Direct private SDRAM reads and writes add zero target waits, even with one SH idle. The changed single-SH bandwidth is part of this software contract. MD/cart contention and physical SDRAM waits remain separate measurements. See the peer contract.
