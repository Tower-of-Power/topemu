---
system: snes
component: "65C816 interrupts"
question: "Does 5A22 clear bit 4 (B flag) in stacked P on Emulation-mode hardware IRQ/NMI (WDC/ares) vs leaving it set (Mesen2), and what is the exact ABORT rollback boundary?"
impact: medium
impact_note: "Emulation-mode IRQ vs BRK dispatch and SingleStepTests/65816 parity."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1501 — 65C816 emulation-mode hardware interrupt B flag (`P` bit 4) and `ABORT` semantics

- System — `snes`
- Impact — medium
- Source keys and contract — 65C816 CPU specification (`crates/top-w65c816/src/lib.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) Does the Ricoh 5A22 65C816 core match discrete WDC W65C816S silicon in clearing bit 4 (`B` flag) of the stacked status byte `P` on Emulation-mode hardware interrupts (`NMI`/`IRQ`) while setting bit 4 on `BRK`/`COP`, contrary to Mesen2? (2) What is the exact mid-instruction rollback boundary if `ABORTB` is asserted on standalone 65C816 vs 5A22 (where `ABORTB` is tied inactive on retail boards)?

## Why it matters

Emulation-mode interrupt handlers on 6502/65C816 share vector `$00:FFFE–FFFF` between `IRQ` and `BRK` and inspect stacked `P` bit 4 to distinguish them. In addition, `top-w65c816` is tested against `SingleStepTests/65816` and shared with coprocessors (SA-1).

## What the references say

The WDC W65C816S datasheet (official) and `ares` (`f14ca4059b78`: `ares/component/processor/wdc65816/instruction.cpp:7`, `instructions-other.cpp:62`) push `P & ~0x10` (`B = 0`, bit 5 = `1`) for hardware interrupts (`NMI`/`IRQ`/`ABORT`) in Emulation mode and `P | 0x30` (`B = 1`, bit 5 = `1`) for `BRK` and `COP`. MAME's `g65816` agrees. Mesen2 (`20ba206cef5b`: `Core/SNES/SnesCpu.Instructions.h:468–485`) pushes `_state.PS | 0x20` for both hardware and software interrupts without clearing bit 4 when `forHardwareInterrupt` is true (leaving `B = 1` because `IndexMode8` is forced `1` in Emulation mode). Neither Mesen2 nor `ares` wires `ABORTB` on SNES because retail 5A22 boards tie `ABORTB` inactive.

## How it could be settled

Run a short SNES test ROM in Emulation mode that triggers an H/V IRQ or NMI and reads the stacked `P` byte off `$0100–$01FF` on real S-CPU / S-CPU-A / S-CPU-B / S-CPUN A hardware, and confirm `SingleStepTests/65816` `00.e.json` / `02.e.json` expectations.

## Current implementation choice

Follow WDC official datasheet and `ares`: in Emulation mode (`E = 1`), hardware interrupts (`NMI`, `IRQ`, `ABORT`) push `P & ~$10` (`B = 0`), while `BRK`, `COP`, and `PHP` push `P | $30` (`B = 1`). Model `ABORT` rollback per WDC datasheet in `top-w65c816` while tying `abort = false` on the SNES 5A22 board.
