---
system: 32x
component: "32X PWM registers"
question: "Mono mechanism and status, control bit 4, byte-write latch"
impact: medium
impact_note: mono drivers poll status
---
# U-0204 — PWM mono register mechanism and status, control bit 4, byte-write latch

- System: `32x`
- Component: 32X PWM registers
- Impact: **medium** — mono drivers poll $A15138/$20004038 status; byte writes are legal from the 68000
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

1. Does a mono write push into both FIFOs, or set a mode in which one FIFO feeds both outputs?
2. What do mono FULL/EMPTY report when the left and right FIFOs hold different counts?
3. Is control bit 4 a real (writable/readable) bit, and what does it do?
4. For byte writes (68000 only, upper then lower per TI item 19): when is the sample committed, and what does a lone upper or lower byte do? What do the write-only width fields read?

## Why it matters

Implementations differ on all four. Status polling decides whether a driver stalls or overruns.

## What the references say

- **MAR-32-R4 pp. 26–27, 34, 59** — mono writes "the same value to both L ch and R ch"; width bits are write-only and read undefined (`official`).
- **TI item 19** — SH-2 must use word access to the pulse registers; 68000 may write bytes in upper-then-lower order (`official`).
- **ares@1875ec6 `io-internal.cpp:80-113,246-294`** — pushes into both FIFOs; mono FULL = either full, EMPTY = both empty; latches control bit 4; upper byte latched, commit on lower byte (`single-source`).
- **jgenesis@c00da91 `pwm.rs:320-326`** — same reduction as ares, no bit 4 (`single-source`).
- **S32X_MiSTer@28ab9a4 `rtl/32X/IF.sv:446-448,698-699`** — a MONO control flag routes the right FIFO to both outputs; mono status returns the right FIFO's status (`single-source`).

## How it could be settled

With both outputs off (counters stopped, R4 p. 27), prepare unequal occupancies via L/R writes, then read mono status. Write mono samples and drain with one output enabled to see which FIFO they landed in. Toggle bit 4 and read back; capture both PWM pins before the filter. Byte-write upper-only, lower-only and both orders and count accepted samples via FULL.

## Current implementation choice

The serial board accepts MD high-then-low byte pairs per pulse port and
word writes from either CPU. A mono write pushes both queues. Its status
uses either-full and both-empty. Strict inspection reports unequal mono
occupancy, undefined readback, unsupported SH byte writes, and malformed
MD byte pairs. The development profile ignores control bit 4.
