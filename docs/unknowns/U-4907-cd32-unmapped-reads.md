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
- **What the references say** — The Amiga Hardware Reference Manual documents the register map and says write-only registers cannot be read (official); it does not say what the bus returns. WinUAE, at the revision of the [reference note](../research/cd32/references.md), returns 0 for an address with no unit, as a setting of its CD32 model, and repeats units at the ranges listed in the header of `crates/top-cd32`. MAME returns ones for all Amigas and repeats only the custom registers. A read of a write-only custom register also writes it in WinUAE: with the AGA chipset it writes 0, and it returns a value left on the chip bus.
- **How it could be settled** — A project test program on real hardware that reads the ranges of the table and the write-only registers.
- **Current implementation choice** — `decode` in `crates/top-cd32/src/map.rs` follows the ranges of WinUAE and reports `Region::Unmapped` for the rest. `Region::answers` names the ranges without a unit and `UNANSWERED` in the same file is their value, 0. The machine in `crates/top-machine-cd32` gives 0 for a write-only custom register too, and a read of one writes nothing; only a strobe register acts on a read.
