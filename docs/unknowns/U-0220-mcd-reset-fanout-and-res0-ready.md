---
system: mcd
component: "Gate array reset / RES0"
question: "Which latches and RAM survive each Mega CD reset class, how long does RES0 stay busy, and does reset abort a stalled Sub access?"
impact: high
impact_note: "boot and Mode 1 upload depend on retained state"
---
# U-0220 — Mega CD reset fanout and RES0 ready time

- System: `mcd`
- Component: Gate array reset / RES0
- Impact: **high** — boot and Mode 1 program upload depend on which state a reset actually clears
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Across cold power-on, Mega Drive reset, ordinary Sub SRES, the forced gate-array sequence (word `$FF00` at `$A12002`, then bytes `$03`, `$02`, `$00` at `$A12001`), and Sub RES0, which latches and RAM images survive, and does a reset abort a Sub access that is waiting for `/DTACK`? After RES0 is written 0, when does the ready bit return to 1 on each board?

## Why it matters

A program upload that assumes the wrong preserved registers will boot into a stale H-INT vector, a stale bank, or a Sub that is still held. Treating the manual's approximate 100 ms RES0 busy time as instant, which several emulators do, changes any software that polls the ready bit. An in-flight Word RAM stall that reset does not release becomes a hung Sub.

## What the references say

- **Mega-CD Hardware Manual pp. 20–22, 56–57** (`official`) — The forced sequence initializes Sub-side functions, including refresh, timer, stopwatch, DMA, rotation, interrupt, CDC, subcode and fader. It does not say that Main-side registers, including the H-INT latch, are cleared. RES0 written 0 requests a peripheral reset, and the ready indication returns after about 100 ms.
- **K `test_std.c:927–942`** (`hw-measured`) — The H-INT low word survives that diagnostic's init routine. The test does not sweep every latch or RAM image.
- **G `scd.c:1858–1899`, J `bus.rs:554–569`, A `mcd.cpp:221–226`** (`single-source` each) — Their RES0 paths return ready immediately. They do not agree on which CD-side registers the write clears.
- **P Mode 1 guide** (`single-source`) — Omitting a second reset after program upload can fail even when Sub was held during the upload.
- **B `segacd.c:19–20,703–708,799–804`** (`single-source`) — Models a 100 ms busy window (5,000,000 CD clocks), but opens it on a write of **1** to bit 0. A write of 0, which is what the BIOS and the manual use, reads ready immediately.
- **G `scd.c:590–595,833–841,1858–1900`** — The read always returns 1. A write of 0 resets the CDC mode register, stopwatch, timer, IRQ mask and pending requests, CDD/CDC/stamp/PCM state and the registers from `$FF8030` up. Mailboxes, flags, memory mode, LEDs and the Main-visible IFL2 bit are kept.
- **A `io-internal.cpp:4–7,196–199`** — The read always returns 1. A write of 0 resets only the drive. Its comment says the bit should stay low for about 100 ms.
- **M1e trace** (report; this project's emulation, not a hardware measurement) — Under a 5,000,000-edge busy, all three regional retail BIOSes repeat RES0 and never finish Sub initialization. A diagnostic build with an immediate ready bit gets past it (`crates/top-core/src/mcd/gate.rs` §13.1).

## How it could be settled

On MCD1 and MCD2, fill sentinel patterns in PRG-RAM, Word RAM, the mailbox, WP, the H-INT latch, LED bits, the timer reload, and the IRQ mask. Apply each reset class and read the sentinels back. Time RES0 with a Sub loop that counts from the write until the ready bit reads 1, and record the version nibble. For the stall, start a Sub Word RAM write while Main owns 2M, then assert SRES and see whether `/DTACK` is released and whether the write landed. A logic analyser on `/RESET`, `/HALT` and `/DTACK` settles the abort. The counter test belongs on the hardware-lab queue.

## Current implementation choice

Spec [`crates/top-core/src/mcd/gate.rs` §4.1](../../crates/top-core/src/mcd/gate.rs) (2026-12-10, after the M1e trace) is the implementation contract for both non-strict profiles. The ready bit reads 1 immediately, and RES0 applies G's fan-out. Strict mode keeps the `ResetFanout` stop at the write. The 100 ms busy and the exact fan-out on hardware stay open here. Code before that change held the bit at 0 for 5,000,000 CD edges and reset only the PCM. No hack is registered: this is the reference behaviour (`consensus` for the ready bit, `single-source` G for the fan-out).

## Open spec-review point: RES0 while the stamp engine is busy

The §4.1 Strict stop is kept as written. A RES0 write while the stamp
engine is busy now reports U-0220 (`ResetFanout`) before the reset effect,
rather than U-0233 (`GraphicsLatches`): the general RES0 check precedes
the graphics-busy branch in `sub.rs::effect` (the general check is in
`sub.rs::check_gate_write`). This is a local
implementation/diagnostic-order observation, not a hardware measurement.
Which uncertainty should take precedence in this overlap, and whether a
separate stamp-abort boundary is needed, remain **unknown** for spec review.
No change to the adopted RES0 fan-out is made here.
