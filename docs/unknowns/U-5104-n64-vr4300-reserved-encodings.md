---
system: n64
component: VR4300
question: "What do the coprocessor 2 load and store forms do when `Status.CU2` is set, and what do the `CACHE` codes without a documented operation do?"
impact: low
impact_note: "test ROMs probe these; no retail title is known to depend on them"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5104 — VR4300 reserved encodings

## What is known

Settled: a coprocessor 1 branch with condition bits above 3 raises the
reserved-instruction exception (NEC's manual, figure 16-1, read). A read of an
unused CP0 register returns the last value written to any CP0 register. With
`Status.CU2` set, the coprocessor 2 moves share one 64-bit latch whatever the
register number, and the control moves of the doubleword kind raise the
reserved-instruction exception (n64-systemtest (commit `196f5421173220eb2f63a7a99c64795dc0ea0698`)).

Open: the load and store forms (`LWC2`, `LDC2`, `SWC2`, `SDC2`). The same suite
covers them only in part and marks its own test as poorly understood: a store
from a different register number than the last load gives a value its authors
could not explain.

Also open: the operation codes 3 and 7 of `CACHE` for the instruction cache,
code 7 for the data cache, and the two reserved cache numbers. The manual lists
no operation for them.

## Current code path

`top-vr4300` decodes every coprocessor 2 form as `Op::Cop2` and does not execute
any of them. The `CACHE` codes have no effect.

## How to settle

More hardware tests with the register number varied. No released software is
known to use these forms.
