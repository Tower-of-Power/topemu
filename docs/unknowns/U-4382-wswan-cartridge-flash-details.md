---
system: wswan
component: "MBM29DL400TC flash"
question: "What does the development cartridge's flash do when a one is programmed over a zero, what does it read at odd addresses in the code mode, and how long does a suspend take?"
impact: low
impact_note: "only the development cartridge, and only programs that misuse or identify the part"
filed_from: "[top-wswan](../../crates/top-wswan/src/flash.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4382 — Details of the cartridge flash

**Question** — What does the development cartridge's flash do when a one is programmed over a zero, what does it read at odd addresses in the code mode, and how long does a suspend take?

**Why it matters** — A program that waits for bit 5 of the status, or reads the codes as words, would take another path.

**What the references say** — The data sheet of the part (Fujitsu, MBM29DL400TC/BC, official) allows two outcomes for a one over a zero: the part hangs with bit 5 set, or reports success and keeps the zero. Its code table for the byte mode covers even addresses. A suspend takes at most 20 us. The real durations of a program and an erase vary; the sheet gives typical and maximum values.

**What the reference emulator does** — Mesen2 b9fa69dd has no flash for this system.

**How it could be settled** — Run the three cases on a development cartridge.

**Current implementation choice** — Success, with the zero kept, so bit 5 never sets. An odd address reads the same code as the even one before it. A suspend acts at once. Programs and erases take the typical time.
