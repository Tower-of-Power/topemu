---
system: pippin
component: "Pippin board memory map"
question: "What is the physical memory map of the Pippin: the I/O base, the offset of each device, and the mirrors of RAM and ROM?"
impact: high
impact_note: "bus decode; nothing past the first ROM instructions runs without it"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5021 — Memory map

- **Question** — What is the physical memory map of the Pippin: the I/O base, the offset of each device, and the mirrors of RAM and ROM?
- **Why it matters** — Bus decode; nothing past the first ROM instructions runs without it.
- **What the references say** — Community write-ups name the ASICs. No document read in the research session gives addresses.
- **How it could be settled** — Research ticket R-MAP: the Apple developer notes for the Pippin and for the PCI Power Macintosh I/O controller; otherwise the reference emulator, read by a research agent.
- **Current implementation choice** — `map::decode` knows RAM from 0 and the 4 MiB ROM at the top of the address space. Every other address is `Region::Unknown` and ends the transfer with an error.
