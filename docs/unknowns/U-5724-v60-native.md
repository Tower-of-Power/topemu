---
system: arcade
component: NEC V60 / V70
question: "Which native bus phases, package differences and exceptional instruction results can be confirmed on each part?"
impact: high
impact_note: "Side-effecting I/O and interrupt latency depend on the exact sequence of strobes."
filed_from: "[V60 specification](../../crates/top-v60/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5724 — V60 and V70 native execution

## Question

How do the three packages fetch instruction fields, split unaligned operands,
sample NMI during long instructions and sequence stack accesses? Does the V70
retain a narrow I/O port? What are the reserved PIR bits and power-on contents
of unspecified registers? Which flags, results and exceptions occur for integer
overflow, integer division or remainder by zero, large shift counts,
floating-point special values, out-of-range conversions and cross-word bit
fields? What do the string work registers hold at stop and at the end of
unequal-length strings? Do descending byte and halfword searches start at
different indices, and how does each report exhaustion in Z?

## Why it matters

A repeated read may remove two FIFO entries. A write to the wrong lanes can
trigger a different device. Stack-bank transitions and the saved status affect
whether execution resumes at the right address. The board-specific clock and
interrupt questions are tracked separately in U-5721 and U-5761.

## What the references say

Single-source, using the [chip reference list](../../crates/top-v60/src/lib.rs).
[3] distinguishes the packages and uses a separate 16-bit I/O space. Its
instruction budget is an average. [5]–[9] describe addressing, execution and
frames but provide no pin traces. [7] leaves HALT and BRK unsettled. [8]
reports a disagreement on the search Z flag. Its prose describes a test
for exhaustion, but the descending operations in `op7a.hxx:488-547`
test the final index against the original length. The byte scan includes
that index. The halfword scan starts one element earlier.
[6] (`op12.hxx:524-685,1222-1323`)
leaves the dividend in place for narrow zero-divisor operations without
establishing a silicon result or exception frame. [7] (`op5.hxx:25-40`)
uses vector 21 for BRKV. This does not establish a divide fault vector.
[9] gives finite binary32 examples without establishing exception delivery
on silicon.

## How it could be settled

Run the same synthetic byte sequences on each package. Capture data, address,
byte enables, space, ready and interrupt pins at each clock. Sweep alignment,
wrap, interrupted string lengths and wait duration. Store the registers before
and after each operation in an independent scratch buffer. Compare the traces
with the NEC native programming and hardware manuals. For descending search
and skip, put distinct sentinels at indices zero, length minus one and
length. Check both widths, including zero length, and record Z, r27 and r28.

## Current implementation choice

Use the single-source native register, I/O, arithmetic and stack behaviour
from the module spec. Expose ordered transfers at the requested field width,
split at each external word, and sample interrupts between instructions.
HALT waits for an eligible interrupt. Treat arithmetic shifts as repeated
one-bit shifts. Use signed fit for product overflow and the software IEEE
library for binary32 results. Stop before writeback on integer DIV or REM
by zero at every width, unsupported field spans and unrepresentable
conversions. Follow the single-source descending scan bounds and Z test
in chip note 6. Stop on unsupported encodings including fill-compare and
binary32 scale. No internal clock counts,
prefetch, paging, protection checks, task switching, simulation or redundant
execution modes are claimed.
