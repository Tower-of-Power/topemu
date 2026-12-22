---
system: ngp
component: "Bus transfers"
question: "How do TLCS accesses split at board decode boundaries and when does internal I/O add a state?"
impact: medium
impact_note: homebrew boundary probes and cycle traces
---
# U-1324 — Bus transfers

## Question

How do TLCS accesses split at board decode boundaries and when does internal I/O add a state?

## Why it matters

Raster writes and memory/IO instrumentation depend on the exact transfer time and which device sees each byte.

## What the references say

SNK documents 16-bit zero-wait ROM and work RAM and 8-bit zero-wait cartridge access. The Toshiba data sheet §3.1 and §3.6 plus the bus timing diagrams describe dynamic bus sizing, but cannot resolve console-specific I/O decode. ares `cpu/memory.cpp:28–137,286–339` uses starting-address decode for a multi-byte operation, and `cpu/cpu.cpp:253–281` assigns both sound RAM and KxGE 16-bit zero-wait access and low I/O zero extra states. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Trace aligned and odd byte/word/long accesses and micro-DMA across each boundary, including $007FFF/$008000 and $FFFFFF/$000000. Capture the individual bus strobes and cycle lengths.

## Current implementation choice

Use the specified region timings and the ares transfer cost where the board timing has no independent confirmation.
