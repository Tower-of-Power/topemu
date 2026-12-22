---
system: pce
component: "HuC6280 remote debugging"
question: "Which 65xx debugger client accepts the HuC6280 RSP target description and banked code?"
impact: medium
impact_note: "packet clients have a documented layout, source debugging remains unqualified."
---
# U-1611 — HuC6280 remote debugger client

## Question

Which public 65xx debugger client accepts the HuC6280 RSP target description,
register numbering and widths, and can debug a HuC6280 program across MPR changes?

## Why it matters

A 6502 client may assume a built-in register layout or flat memory. Either
assumption can produce misleading displays and source breakpoints for banked
HuC6280 code.

## What the references say

LLVM-MOS documents an LLDB workflow for MOS 6502 programs and defines MOS
DWARF numbers. The GDB and LLDB manuals describe RSP and target descriptions.
These documents do not establish HuC6280 client interoperability. See the
[sources and wire layout](../tools/gdb-stub.md#pc-engine-huc6280). Confidence
is high for the documented 6502 workflow and RSP format. HuC6280 client
interoperability is unverified.

## How it could be settled

Use a named debugger build against a synthetic HuC6280 program with symbols.
Capture target-description negotiation, register reads, a breakpoint at a
logical address after an MPR remap, stepping, and an admitted RAM write.

## Current implementation choice

Serve an explicit HuC6280 target description. Use the live logical CPU view
for memory, breakpoints and watchpoints, and leave client qualification open.
