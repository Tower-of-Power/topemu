---
system: arcade
component: "Midway Zeus — C32 interrupt entry"
question: "On the fitted C32 revision, when does interrupt acknowledgement take effect relative to a preceding ST or IF load?"
impact: medium
filed_from: "[C32 pipeline](../../crates/top-tms320c3x/src/cpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6345 — C32 interrupt entry and older register writes

## Question

Which value of GIE reaches the first handler instruction when the CPU
recognizes an interrupt during decode of a status load? Does a wait on
the vector read change the result or consume a subsequent edge?

## Why it matters

An enabled second interrupt can nest before the first handler saves its
registers. Repeating the acknowledgement can also lose a pending edge.

## What the references say

Texas Instruments, [TMS320C3x User’s Guide, SPRU031F](https://www.ti.com/lit/pdf/spru031f)
(official), §7.7 and tables 7-8 and 7-10, distinguishes simultaneous writes
from consecutive ones. The interrupt wins a simultaneous GIE change.
In table 7-10 the interrupt clears GIE one cycle before an older load
sets it again, so the handler starts with GIE set. Section 7.6.5 gives an
IF load priority over a simultaneous interrupt flag update.

## How it could be settled

On an identified C32, enable two edge inputs. Sweep INT0 across an ST load
that sets GIE and pulse INT1 at handler entry. Record ST, IF and stack depth
in both handlers. Repeat with an IF load, then vary vector wait states and
pulse INT0 again during the wait.

## Current implementation choice

The model acknowledges once at issue after older writes retire and before
the vector read. For the staggered load in table 7-10 this leaves GIE clear,
which differs from the manual. The synthetic regression tests specify this
ordering and preserve a second edge across a stalled vector read and restore.
