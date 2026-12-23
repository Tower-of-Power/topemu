---
system: cd32
component: "processor bus decode"
question: "What does a read of an unmapped address, a write-only custom register or a mirror of the custom and Akiko blocks return on the CD32?"
impact: medium
impact_note: "software that probes for expansion hardware or reads write-only registers"
filed_from: "[CD32 board specification](../../crates/top-cd32/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4907 — Unmapped reads and mirrors

- **Question** — On a 32-bit data bus with no pull resistors documented, what value does the processor read from an address no unit answers, from a write-only or reserved custom register, and how far are the custom register block (`$DFF000`) and Akiko (`$B80000`) mirrored below and above their documented ranges?
- **Why it matters** — Start-up code probes for memory and expansion hardware by reading such addresses, and some software reads write-only registers by mistake and depends on what comes back.
- **What the references say** — The Amiga Hardware Reference Manual documents the register map and says write-only registers cannot be read (official); it does not say what the bus returns. Behaviour of the earlier machines (the last value on the data bus) is community knowledge for the 68000 bus and may not carry over to the 68EC020.
- **How it could be settled** — A research-only pass over the reference emulator's CD32 bus model (plan ticket R-7), then a project test program on real hardware.
- **Current implementation choice** — `decode` in `crates/top-cd32/src/map.rs` reports `Region::Unmapped` and decodes only the documented ranges; no value is produced yet.
