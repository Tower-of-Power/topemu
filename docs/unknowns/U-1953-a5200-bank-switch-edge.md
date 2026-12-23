---
system: a5200
component: "5200 Bounty Bob and SuperCart bus edges"
question: "What does a Bounty Bob hotspot put on D0–D7 during the selecting access, and which SuperCart accesses can set the latch on the original PCB before and after the first boot read?"
impact: low
impact_note: "the bytes read during a bank switch only"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1953 — 5200 Bounty Bob and SuperCart bus edges

## Question

What does a Bounty Bob hotspot put on D0–D7 during the selecting access, and which
SuperCart accesses can set the latch on the original PCB before and after the first boot
read?

## Why it matters

CPU execution, debugger probes and diagnostic carts can observe differences hidden by
ordinary BIOS boot.

## What the references say

Altirra 4.40
(`src/Altirra/source/cartridge.cpp:446-453,594-618,992-1035,2170-2199,2705-2751`) uses
the old Bounty Bob bank byte and SuperCart bank 0 on cold reset, with read/write
switching. Its type 159 hotspot path indexes the type 7 layout while normal windows use
the alternate offsets. Atari800 at c85992c (`src/cartridge.c:1329-1428`) switches before
returning Bounty Bob data. MAME at 83e7f7b
(`src/devices/bus/a800/cart/bbsb.cpp:118-136`, `a5200_supercart.cpp:29-74`) supplies FF
during the Bounty Bob access, and resets SuperCart to the last bank with read-only
banking.

## How it could be settled

Capture the cartridge bus across power-on and controlled CPU reads and writes to each
hotspot on identified boards with distinguishable bank data.

## Current implementation choice

Return the old logical Bounty Bob bank byte and select the new bank on real access
regardless of dump order. Initialize SuperCart to bank 0 and use the post-switch bank on
reads. Allow write selection under the Altirra baseline.
