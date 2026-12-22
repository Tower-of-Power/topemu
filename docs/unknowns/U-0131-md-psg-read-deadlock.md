---
system: md
component: "PSG-port reads and bus lockup"
question: "Do ordinary PSG-port reads complete for either CPU, and what drives the bus if they do?"
impact: medium
impact_note: "capture completion and bus drive on each CPU"
---
# U-0131 — PSG-port reads and bus lockup

- System: `md`
- Component: PSG-port reads and bus lockup
- Impact: **medium**

## Question

Do ordinary PSG-port reads complete for either CPU, and what drives the bus if they do?

## Why it matters

A bus lockup and an undriven read are observably different. Debug readback should only appear when its own decode enables it.

## What the references say

- ares@1875ec6ec4 `ares/md/vdp/io.cpp:25–29` returns supplied bus data despite a deadlock comment (`single-source`).
- GPGX@2499cd3e3d `core/mem68k.c:108–134,1362–1454`, `core/membnk.c:65–75,227–275` route both CPU paths to lockup unless force-DTACK is enabled (`single-source`).
- BlastEm@930f80483cee `genesis.c:1180–1222,1250–1286` freezes the 68000 read path and returns `$FF` for direct Z80 PSG reads (`single-source`).
- Nuked-PSG@d15a168c67 `ympsg.c:244–253` packs internal attenuation indices. Nuked-MD@594ca2a494 `vdp.c:552–599,6215–6224,6622–6625` maps related data through test decode (`single-source` lineage). Neither is a demonstration of ordinary CPU readback.

## How it could be settled

Run independent, reset-recoverable byte/word reads with pre/post completion markers. Probe AS, LDS/UDS, DTACK, data and Z80 bus request/wait. Separate ordinary PSG addresses, direct and banked Z80 reads, and debug-selected readback.

## Current implementation choice

The spec proposes 68000 lockup and Z80 direct-read $FF, following the referenced Z80 interim policy. No code change or hack. See [PSG spec](../../crates/top-psg/src/lib.rs) and R42 review.
