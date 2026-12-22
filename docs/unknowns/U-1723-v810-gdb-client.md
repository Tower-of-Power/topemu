---
system: pcfx
component: "V810 GDB client"
question: "Does a GDB build with a V810 target exist, what layout does it use, and does the V810 LLDB behave as its sources suggest?"
impact: low
impact_note: "external debugging only."
filed_from: "V810 GDB client (T-FX-GDB #773)"
---
# U-1723 — V810 GDB client

## Question

Does any GDB build with a V810 target exist, and what register numbering, `g` packet layout and breakpoint kind does it use? Does the V810 LLDB behave as its sources suggest against the stub?

## Why it matters

The stub serves one register layout. A client with a built-in layout that ignores `target.xml` would misread registers, including `PC`.

## What the references say

Upstream GDB 16.3 has v850 targets only, with 66 registers and `PC` at number 64. The public V810 toolchain patches cover binutils and GCC, not GDB. A V810 port of LLDB defines 46 registers with `PC` at number 45 and no trap opcode. Sources and versions are in [the GDB stub document](../tools/gdb-stub.md#pc-fx-v810). Confidence: medium; no client has been run.

## How it could be settled

Run the V810 LLDB against the stub (register read, breakpoint, step, watchpoint, memory write). Ask the homebrew communities for a patched GDB and read its V810 register table.

## Current implementation choice

Serve the LLDB layout through `target.xml`; accept breakpoint kinds 0 and 2.
