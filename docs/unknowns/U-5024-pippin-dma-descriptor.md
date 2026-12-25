---
system: pippin
component: "Pippin DMA"
question: "Which parts of the descriptor-based DMA engine does the I/O controller of the console implement?"
impact: medium
impact_note: "SCSI and audio transfers"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5024 — DMA command descriptor

- **Question** — Which parts of the descriptor-based DMA engine does the I/O controller of the console implement?
- **Why it matters** — Every sector and every sound sample goes through this engine.
- **What the references say** — DingusPPC `82aa59be` (`devices/common/dbdma.cpp`, `dbdma.h`) names as its source chapter 5 of Apple's *Macintosh Technology in the Common Hardware Reference Platform* (full book not retrieved; secondary extracts confirm the 16-byte, 16-byte-aligned base descriptor layout with 32-bit physical addresses: `req_count`, `command`, `phy_addr`, `cmd_dep`, `res_count`, `xfer_status`, omitting 64-bit extensions). Commands: output, input, store, load, no operation, stop. DingusPPC transfers only for key 0 and reports the other keys as not implemented, and it has no second address or transfer mode register. Secondary community notes also describe Grand Central as implementing 10 base DBDMA channels (`0..9`), whereas `map::DmaChannel` (from DingusPPC/MAME) models 11 channels (`0..10`), assigning channel 10 (`0x8A00`) to MESH (`ScsiFast`). ClassicMac `980eb68d` connects the DMA engine that QEMU already has for later Power Macintosh machines, without a change for this console.
- **How it could be settled** — Read the chapter named above; log the descriptors that the system software builds.
- **Current implementation choice** — `crates/top-pippin/src/dma.rs` follows the reference and reads the descriptor in one function, `Channel::fetch`. Keys are ignored, a reserved command stops the channel with its dead bit set, and so does a bus error.
