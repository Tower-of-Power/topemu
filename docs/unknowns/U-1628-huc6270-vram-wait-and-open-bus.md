---
system: pce
component: "VDC CPU wait and open bus"
question: "When does a CPU VRAM request take ownership, what happens at a read/write turnaround, and what drives reads from unpopulated upper VRAM?"
impact: high
impact_note: "VRAM I/O values and CPU stall timing."
---
# U-1628 — VDC CPU wait and open bus

## Question

When does a CPU VRAM request take ownership, what happens at a read/write
turnaround, and what drives reads from unpopulated upper VRAM?

## Why it matters

The VRAM prefetch result and delay affect timed CPU code, transfers under display
load, and patterns with out-of-range addresses.

## What the references say

The Hudson manual describes the prefetch, busy and access width rules (official).
Mesen2 approximates latency and access eligibility on a repeating
three-master-clock step and returns the last populated read word for an
unpopulated access (single-source). The HuDK notes describe potentially corrupted
reads from the upper area and dropped writes (single-source). Mednafen services
CPU access through its own event-based wait and tracks a scheduled address
separately (single-source). [HuDK VRAM
documentation](https://blockos.github.io/HuDK/doc/files/docs/vdc-txt.html)
[HuC6270 spec, References][HuC6270 spec]

## How it could be settled

Capture BUSY and the VRAM bus while phase-sweeping MARR and VWR accesses through
BAT, sprite and DMA periods at each divider. Read an unpopulated word after known
CPU, background, sprite and DMA reads separately. Vary simultaneous CR step
changes and read/write order.

## Current implementation choice

Use the pending transaction and open-bus rules of quirks 1 and 5 in the [HuC6270
spec]. Keep geometry board-supplied.

[HuC6270 spec]: ../../crates/top-huc6270/src/lib.rs
