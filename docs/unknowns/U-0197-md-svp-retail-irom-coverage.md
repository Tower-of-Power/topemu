---
system: md
component: "Retail SVP accesses after the internal-ROM bootstrap"
question: "Do untraced retail paths use IROM after boot, and does hardware match the documented post-bootstrap state and duration?"
impact: low
impact_note: "traced retail paths never use IROM after boot; medium for homebrew that calls the library"
---
# U-0197 — Retail SVP accesses after the internal-ROM bootstrap

- System — `md`
- Component — SVP program memory
- Impact — retail paths outside the headless trace and SVP homebrew.

## Question

Do retail Virtua Racing paths outside the traced boot, attract demo and
beginner race access IROM for instructions or data? Does a cartridge see the
documented post-bootstrap state on hardware, on a cold start and after a warm
reset, and how long does the bootstrap take?

## What the references say

HB documents reset through the internal ROM, the header checks, default
IRAM handlers that dispatch back into IROM, the register state at cartridge
entry and callable helpers in that ROM (`hw-measured` for the recovered
contents). Its account of what the code does is a reading of that code, not a
capture of the resulting state. The retail IROM traces (note 6) in
[crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs)
describe the access observations from Tower of Power (`single-source`
emulator evidence). Real-hardware retail traces, the complete mode and
track matrix, and warm-reset coverage remain open.

## How it could be settled

Both parts need a physical SVP board. Retain address, register and event
metadata only, never IROM words.

1. **Bootstrap probe.** Run an independently written cartridge program on the
   SVP board. At its entry point, before any other PM or stack use, store X, Y,
   A, ST, r0–r7, the stack and the raw EXT0 status in shared DRAM. Then read
   one word through PM4 without reprogramming it, followed by a PMC read pair,
   to expose the read cursor. Write a sentinel through PM4 and scan IRAM for it
   to expose the write cursor, and record where the `$03FA–$03FF` stubs
   branch. The 68000 copies the results to save RAM. Expected values are in
   the boot header and note 5 of the SVP header.
2. **Header matrix.** Repeat with a wrong `$1C8` marker, with `$1CA` low ten
   bits of 0, 1, 2 and `$200`, with each of `$1CA` bits 12:10 set alone, and
   with an entry word other than `$0400`. The rejected cases must leave a DRAM
   heartbeat untouched and the 68000 reads `$A15004` for the status.
3. **Warm reset.** Overwrite the IRAM stubs, fill data RAM, DRAM and the stack
   with patterns, press reset and repeat step 1. This shares U-0196's setup.
4. **Duration.** Capture cartridge address and strobes on a logic analyser
   from `/VRES` release. Record the header reads at bytes `$1C8–$1CE` and the
   first program fetch at `$800`, on PAL and NTSC.
5. **Retail coverage.** IROM fetches stay inside the chip and cannot be
   observed directly. Infer internal execution from gaps in the external ROM
   fetch stream that no IRAM routine explains. Cover all courses, two-player and
   time-trial modes, diagnostics and warm reset for each retail revision.
   An emulator run with a supplied IROM and an address-only trap covers the
   same matrix without hardware (`single-source`).

## Current implementation choice

Use the caller's IROM when supplied. Without one,
[HACK-0010](../hacks/HACK-0010-svp-cartridge-boot.md) applies the documented
bootstrap result on the reset edge, including the header checks, and serves
the rejection loop, the default interrupt handler and the vectors. Play reads
cartridge words in the rest of the missing range. Exact stops on the first
program-memory access there.
