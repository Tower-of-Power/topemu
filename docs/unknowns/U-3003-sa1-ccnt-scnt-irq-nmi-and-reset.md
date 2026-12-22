---
system: snes
component: "SA-1 interrupts and reset"
question: "Does writing `0` to `CCNT`/`SCNT` IRQ/NMI bits clear the latch, how does NMI re-arm, do overrides apply in emulation mode, and what resets on `CCNT.5` (`1 -> 0`)?"
impact: high
impact_note: "every SA-1 inter-CPU handshake, vector switch, and reset sequence"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3003 — CCNT/SCNT write-zero semantics, NMI re-arming, emulation-mode vectors, and CCNT.5 reset scope

- System — `snes`
- Impact — high
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

On real SA-1 silicon: (1) does writing `0` to `CCNT.7`, `CCNT.4`, or `SCNT.7` clear the pending IRQ/NMI latch or leave it latched until `CIC`/`SIC` clears it? (2) Does SA-1 NMI trigger only on a rising request/enable edge or re-trigger on unrelated interrupt-register writes while `SA1-NMIFL` remains set? (3) Do `CNV`/`CIV` and `SNV`/`SIV` override emulation-mode vectors (`$FFFA`/`$FFFE`) or only native vectors (`$FFEA`/`$FFEE`)? (4) What exact SA-1 CPU registers and internal MMIO latches reset on a `CCNT.5` (`1 -> 0`) release?

## Why it matters

Every SA-1 title coordinates S-CPU and SA-1 work through `CCNT`/`SCNT` handshakes and re-entrant reset/vector switching; wrong latch or reset semantics cause dropped or spurious interrupts and boot hangs.

## What the references say

ares (`f14ca4059b`: `io.cpp:99–130,210–248`, `sa1.cpp:91–116`), bsnes v115 (`8e80d2f8a4`), and MAME 0.289 (`sa1.cpp:587–619,691–707`) agree that writing `1` to `CCNT.7`/`CCNT.4`/`SCNT.7` sets the latch while writing `0` leaves it set until cleared by `CIC`/`SIC`. Mesen2 (`20ba206cef`: `Sa1.cpp:83–89,297–313,477–479`) instead assigns the request flags directly from the written bit (clearing on `0`) and re-asserts SA-1 NMI inside `ProcessInterrupts()` whenever `Sa1NmiRequested && Sa1NmiEnabled` is true. On SA-1 reset (`CCNT.5` `1 -> 0`), Mesen2 (`Sa1.cpp:299–304`) and MAME (`sa1.cpp:600–605`) perform a full 65C816 CPU reset plus `CIWP = 0`, whereas ares (`io.cpp:99–111`) resets only `PC`, `DBR`, `STP`, and `CIWP` (leaving a `TODO` for full CPU reset) and bsnes v115 reloads only `PC` (`io.cpp:110–113`). On emulation-mode vectors, Mesen2 replaces only `$FFEA`/`$FFFC`/`$FFEE` on SA-1 (`Sa1Cpu.cpp:41–48`, `Sa1.cpp:892–903`), while ares/bsnes force `CNV`/`CIV` regardless of emulation mode (`sa1.cpp:91–116`); all four references override only native `$00:FFEA`/`$00:FFEE` on the S-CPU side.

## How it could be settled

Run an inter-CPU probe ROM on real SA-1 hardware that writes `CCNT = $80` then `CCNT = $00` (checking `CFR.7` before `CIC`), repeats for `SCNT`/`SFR`, triggers SA-1 NMI/IRQ in emulation mode (`E = 1`), and snapshots SA-1 registers (`S`, `D`, `P`, `E`, `X`, `Y`, `CIWP`, MMIO) across a `CCNT.5` reset pulse.

## Current implementation choice

Follow Mesen2's full 65C816 reset on `CCNT.5` (`1 -> 0`) and native-only vector override while recording the `CCNT`/`SCNT` write-zero and NMI-edge divergences between Mesen2 and ares/bsnes/MAME (`crates/top-core/src/snes/chips/sa1.rs`, notes 9–10).
