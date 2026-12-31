---
system: arcade
component: "NAOMI 837-13551 Type 1 I/O board"
question: "What does the program of the TMP90PH44 on the Type 1 I/O board do beyond the JVS commands that this model answers?"
impact: medium
impact_note: "Reply timing, input sampling and error recovery on the JVS line"
filed_from: "[NAOMI hardware research](../research/naomi/README.md) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5864 — NAOMI Type 1 I/O board program

## Question

The 837-13551 has a TMP90PH44 microcontroller. Its program samples the
switches, the coin contacts and the analog inputs, and it answers the JVS line.
This model does not run that program. What does the program do that the model
does not?

1. How long after the end of a request does each reply start?
2. When does it sample the inputs, and does it filter the contacts?
3. What does it do with a bad check byte, a request that stops in the middle or
   a command it does not know?

## Why it matters

The MIE waits for the answer of this board, and the host waits for the MIE. A
reply that starts too early or too late can hide or cause a timeout. A contact
filter decides how short a coin pulse can be before the board misses it.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 902–945] and [IO 27–53,105–153] describe the inputs of the board and list
dumps of its program. [IO] places the microcontroller with a clock marked as
unknown, but its JVS answers come from a protocol model. So no reference shows
what the program itself does.

## How it could be settled

Log the RS-485 line of a board with a known program revision during reset,
address assignment, a switch poll and a damaged packet. Then run the same
program on a TMP90PH44 model and compare the edges.

## Current implementation choice

A JVS node at protocol level stands in for the board. Its reply starts 200 µs
after the last byte of a request and has the state of the controls when the MIE
releases the line. The program of the board is not executed, and no set asks for
it. Tests with
this node do not qualify the board itself.
