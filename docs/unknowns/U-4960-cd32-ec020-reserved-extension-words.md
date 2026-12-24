---
system: cd32
component: "68EC020 effective addresses"
question: "What does the processor do with a full extension word whose fields hold reserved values?"
impact: low
impact_note: "only software errors or protection code would use them"
filed_from: "[68EC020 extension words](../../crates/top-m68020/src/ext.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4960 — Reserved full extension words

- **Question** — The manuals mark three encodings as reserved: base displacement size 0, bit 3 set, and four values of the index and indirect field. They do not say whether the processor raises an exception or computes some address.
- **Why it matters** — An emulator has to do something; 68000 software that sets bit 8 of a brief extension word by accident reaches these encodings on this console.
- **What the references say** — Reserved [M68000 Family Programmer's Reference Manual, section 2.1 and table 2-2] (official). No behaviour is given.
- **How it could be settled** — A test program on real hardware that runs each reserved value, or the results of a processor tester that was compared with hardware (ticket T-1).
- **Current implementation choice** — `Extension::decode` returns `None`; the address sequencer marks the mode unsupported and computes no address.
