---
system: snes
component: "65C816 RMW"
question: "Does 5A22 qualify the Emulation-mode 8-bit RMW intermediate modify cycle as a full external dummy write or suppress it as an internal cycle?"
impact: medium
impact_note: "affects write-sensitive MMIO RMW in Emulation mode and SingleStepTests/65816 pin checks."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1500 — 65C816 emulation-mode RMW dummy write vs internal cycle and 5A22 bus qualification

- System — `snes`
- Impact — medium
- Source keys and contract — 65C816 CPU specification (`crates/top-w65c816/src/lib.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

On Ricoh 5A22 silicon, when the embedded 65C816 executes an 8-bit Read-Modify-Write instruction (`ASL`, `LSR`, `ROL`, `ROR`, `INC`, `DEC`, `TSB`, `TRB`) in Emulation mode (`E = 1`), does the intermediate modify cycle drive a full bus write (updating MMIO/VRAM/WRAM side effects at the target address's access speed of 6/8/12 master clocks) or does the 5A22 suppress external write strobes on `VDA = VPA = 0`?

## Why it matters

Software or hardware tests executing RMW instructions against write-sensitive B-bus / PPU / APU / 5A22 registers in Emulation mode (as well as `SingleStepTests/65816` cycle-by-cycle pin checks) observe both the extra write side effect and the cycle duration (`6` vs `8`/`12` master clocks).

## What the references say

The WDC W65C816S datasheet (Note 17) states that in Emulation mode, `RWB` is driven low during both the modify and write cycles of RMW instructions, which `SingleStepTests/65816` real-chip traces confirm as a dummy write of the unmodified value. Mesen2 (`20ba206cef5b`: `Core/SNES/SnesCpu.cpp:100–110`, `SnesCpu.Instructions.h:301–315,610–675,1010–1040`) emits a `DummyWrite` of the unmodified byte when `E = 1` (paying the target address's bus speed and invoking memory write handlers) and an `Idle()` (`6` master clocks) when `E = 0`. `ares` (`f14ca4059b78`: `ares/component/processor/wdc65816/instructions-modify.cpp:15–73`) always calls `idle()` (`6` master clocks, no dummy write) in both Native and Emulation modes.

## How it could be settled

A real-SNES test ROM executing an Emulation-mode `INC` or `ASL` against a B-bus auto-incrementing register (such as `$2180` `WMDATA` or `$2118` `VMDATAL`) and checking whether `WMADD` / `VMADD` increments once or twice, plus measuring the cycle count against a 12-clock `$4016` or 8-clock WRAM address.

## Current implementation choice

Follow WDC silicon and Mesen2: emit `CycleKind::DummyWrite` with the unmodified byte during Emulation-mode (`E = 1`) 8-bit RMW instructions, and `CycleKind::Internal` (`6` master clocks) in Native mode (`E = 0`).
