---
system: md
component: "MegaSD MD+ identification, reset and error details"
question: "Which owner hacks detect MegaSD and fall back to FM without it? What are the shipping reset values, byte-read lane behavior, command-write behavior while busy, unknown-opcode/invalid-track/missing-media responses, version encoding (binary vs display conventions), serial byte order, and multi-byte parameter endianness? How should the malformed serial endpoint and `$1D` destination byte-range text in the vendor manual be interpreted? What do other values of the `$1D` destination-type byte at `$03F808` mean? D defines only `$00` (\"Transfer to ROM\")."
impact: medium
impact_note: device probing, firmware identity and malformed requests
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0531 — MegaSD MD+ identification, reset and error details

- System: `md`
- Component: MegaSD MD+ cartridge profile
- Impact: **medium** — device probing, firmware identity and malformed requests

## Question

Which owner hacks detect MegaSD and fall back to FM without it? What are the
shipping reset values, byte-read lane behavior, command-write behavior while
busy, unknown-opcode/invalid-track/missing-media responses, version encoding
(binary vs display conventions), serial byte order, and multi-byte parameter
endianness? How should the malformed serial endpoint and `$1D` destination
byte-range text in the vendor manual be interpreted?
What do other values of the `$1D` destination-type byte at `$03F808` mean? D
defines only `$00` ("Transfer to ROM").

## Why it matters

A fabricated fallback can conceal a driver compatibility problem. Incorrect
reset, field order or errors can make software believe an operation succeeded.

## What the references say

See `crates/top-cart/src/megasd.rs` source keys D/C/S/T.
D pp. 2–3, 6 (`official`) defines disabled overlay, word-only unlock/command,
ID words `$4241/$5445`, the version layout and high-byte-zero ready test.
The ID prose says RATE despite numeric BATE. The serial starts at `$03F80C`
and is 32 bits but its printed end is `3F800Fh`. D pp. 4–5 (`official`) gives
a `$1D` destination at `+$008`, then prints `3F807h–3F80Bh` as the ROM-offset
bytes. These inconsistencies are not permission to invent lane behavior.
C/S (`single-source`) use open/send/close and do not establish universal
FM fallback; C suppresses original music on its music detour without an ID
check. T's optional probe is for another cart's volume setting. Other listed
behaviors remain `unknown`.

## How it could be settled

Run a self-written probe on named MegaSD firmware, capturing byte/word/long
reads, reset, invalid parameters, repeated/busy submissions and field patterns.
Use known version/serial UI values to establish encoding/order. Inspect each
exact owner hack's author driver and absent-device hardware behavior.

## Current implementation choice

No implementation added by this docs task. Future code must not infer hardware
FM fallback or borrow another flashcart's reset/error behavior. No hack registered.

P2 implements explicit firmware 1.03/1.04 identities with a zero serial. Undefined
and unsupported commands preserve shared bytes and audio intent and record a
sticky capability bit. Unsupported `$1C`–`$1F` return their documented error
value 0; all other unsupported opcodes retain the previous response as a
least-assuming policy, not hardware evidence. Reset and error/readback choices are
provisional [HACK-0020](../hacks/HACK-0020-megasd-command-model.md), prior discussion;
these are not new hardware findings. The authored ROM covers the numeric BATE
IDs; no corpus or absent-device fallback behavior was inspected in P2.
