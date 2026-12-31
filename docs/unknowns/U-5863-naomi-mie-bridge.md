---
system: arcade
component: "NAOMI 315-6146 MIE"
question: "What does the MIE do with a request longer than its buffer, what raises its other interrupt levels, what clears its reset flag, and what do its flags show after an abandoned reply?"
impact: medium
impact_note: "Uploads to the MIE, and recovery after the host resets the Maple bus"
filed_from: "[NAOMI hardware research](../research/naomi/README.md) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5863 — NAOMI MIE bridge

## Question

Four parts of the Maple engine have no documented behaviour:

1. What reaches the program when a request has more than eight words, the size
   of the buffer at `7004`?
2. Seven interrupt levels exist. Which events request a level other than the one
   that the Maple engine uses?
3. What clears the reset flag (HRES) in the control word at `7000`?
4. A request or a reset pattern can arrive while a part of a reply is on the
   wire. What do the start bits (TXB, CTXB) and the empty flag (EMP) show then?

## Why it matters

A host that uploads a program to the MIE sends long frames. If the engine
interrupts once per eight words and this model interrupts once per frame, the
program loses the rest. A reset flag that never clears can look like a second
reset. A start bit that stays set after an abandoned reply hides the rising edge
that starts the next part.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[I 168–179] copies a whole request into the buffer and requests one interrupt.
It has no path for a request that does not fit, although the control word has an
overflow bit. [I 129–179] requests only the Maple level. The same lines say that
the end of HRES is not known, and clear it when the next request arrives.

[I 90–106] also changes the MIE program at load time so that it skips its RAM
test, because the host does not wait long enough for the test after a reset. The
cause is not known there. It may be the instruction rate (U-5860) or the state
that a reset leaves in this engine.

[I 134–179,375–381] clears TXB when a request or a reset pattern arrives, but
leaves CTXB set. The end of that transfer then also sends the abandoned part. This
looks like a case that the source does not handle, and not like an observation of
the part.

## How it could be settled

On a board, send requests of 8, 9, 16 and 17 words and log the control word, the
length register and the interrupt line of the MIE. Send the reset pattern and
read the control word until the flag clears, with and without a later request.
Do the same while the second part of a long reply is on the wire.
The unmodified MIE program, run on this model, shows which levels it enables and
which vectors it fills.

## Current implementation choice

The first eight words of a request reach the buffer, the length register holds
the whole length, and the overflow bit is set. Only the Maple engine requests an
interrupt. A new request clears HRES. A request and a reset pattern
both clear TXB and CTXB, because no part is on the wire any more, and leave EMP
as it is. The program image is never changed.
