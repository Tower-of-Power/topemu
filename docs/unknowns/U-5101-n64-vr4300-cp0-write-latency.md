---
system: n64
component: VR4300 CP0
question: "How many instructions after a move to CP0 does each register's new value take effect, as software observes it?"
impact: medium
impact_note: "interrupt enable and address-space changes one instruction early or late; optional test-ROM sets probe it"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5101 — CP0 write latency

## What is known

NEC's manual (chapter 19, read) says that CP0 registers and the translation
buffer are not interlocked. Table 19-1 gives the pipeline stages in which each
operation reads and writes them, and from that the number of instructions a
program must put between two operations: two between `MTC0` and `MFC0`. The
table is a rule for programs. It does not say what a program that breaks the
rule reads, and several entries are ranges.

One case is measured. In n64-systemtest (commit
`196f5421173220eb2f63a7a99c64795dc0ea0698`, test `Random (read early)`) a write
to `Wired` sets `Random` to 31 one instruction late: the instruction after the
write still reads the old sequence.

## Current code path

`Cp0::write` takes effect at once, except that `Random` returns to 31 one
instruction after a write to `Wired`.

## How to settle

A test ROM that reads or uses each register zero, one and two instructions after
the write, on a console.
