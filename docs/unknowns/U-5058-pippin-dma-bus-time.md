---
system: pippin
component: "I/O controller, DMA channels"
question: "How long does a DMA channel hold the memory bus for a descriptor and for data, and which channel goes first?"
impact: low
impact_note: "a program that polls the end of a DMA command sees it a few clocks early, and the processor is not slowed down"
filed_from: "[Apple Pippin machine](../../crates/top-machine-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5058 — Time that DMA takes from the processor

- **Question** — How long does a DMA channel hold the memory bus for a descriptor and for data, how soon does it start after a write to its control register, and which channel goes first when several want the bus?
- **Why it matters** — The speed of the processor during disc and sound transfers, and the clock at which a DMA interrupt arrives.
- **What the references say** — Neither MAME `43299ee9` (`src/mame/apple/dbdma.cpp`) nor DingusPPC `82aa59be` (`devices/common/dbdma.cpp`) takes time from the processor for DMA. No document with bus cycles of this I/O controller was found.
- **How it could be settled** — A timed loop on a console while a channel runs a list of "store" and "no operation" commands.
- **Current implementation choice** — `crates/top-machine-pippin` lets each active channel do one step before each part of an instruction, from channel 0 to 10, and charges no clock for it.
