---
system: md
component: "MegaSD MD+ identification, reset and error details"
question: "What are the cartridge's real reset values, failed-command responses, serial order and `$1D` fields, and which hacks fall back to FM?"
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

See the references in `crates/top-cart/src/megasd.rs`: D is [1], S [3], C [4]
and T [5].
D pp. 2–3, 6 (`official`) defines disabled overlay, word-only unlock/command,
ID words `$4241/$5445`, the version layout and high-byte-zero ready test.
The ID prose says RATE despite numeric BATE. The serial starts at `$03F80C`
and is 32 bits but its printed end is `3F800Fh`. D pp. 4–5 (`official`) gives
a `$1D` destination at `+$008`, then prints `3F807h–3F80Bh` as the ROM-offset
bytes. These inconsistencies are not permission to invent lane behavior.
C/S (`single-source`) use open/send/close and do not establish universal
FM fallback; C suppresses original music on its music detour without an ID
check. T's optional probe is for another cart's volume setting.

Genesis Plus GX [7] and PicoDrive [8] agree (`consensus`) that shared u32
parameters are big endian, that the open key port reads `$CD54`, that byte
writes to it do nothing, and that reset stops playback and clears the response.
They differ on failed commands: GPGX keeps the previous response for an absent
track or undefined opcode and answers 0 for `$1C`–`$21`; PicoDrive clears the
response each time. GPGX also clears the shared area on reset. Both report
version 1.04 R07 with a placeholder serial, which says nothing about the real
serial byte order. Neither cites a cartridge measurement. Per-hack FM fallback,
the `$1D` fields and the serial order remain `unknown`.

## How it could be settled

Extend `testroms/megasd` into a RAM-resident probe. Run it on a named MegaSD
with firmware 1.03 and 1.04, from a cold boot and after the console reset
button, and record the firmware build and the serial shown by the cartridge
menu. Write the results to Work RAM and show them on screen.

1. Before opening the overlay, and again after a reset during playback, log the
   ID, key, response and command ports, the first and last shared words, and
   the `$16` answer.
2. With the overlay open, read the key port as a word and as two bytes. Write
   each key byte alone and `$CD54` again, and log whether the overlay stays
   open.
3. Run `$10` and compare its bytes with the menu's version and serial. This
   settles the serial order and whether the version bytes are binary.
4. Seed the response with 1 (`$16` while playing). Then send, one at a time,
   track 0, an absent track, `$17`–`$21`, `$00` and `$FF`. After each, log the
   response, a shared-area checksum and `$16`.
5. Start `$1A` with the parameter bytes in each order on a track whose loop
   point is audible, which settles the parameter byte order.
6. Send a second command in the bus cycle after the first and log which of the
   two took effect.

The fallback question needs each hack's driver source, or a run without the
cartridge.

## Current implementation choice

The device follows the contract in `crates/top-cart/src/megasd.rs`, behaviour
note 3: the manual, then Genesis Plus GX compared with PicoDrive. No hack is
registered; that contract replaced
[HACK-0020](../hacks/HACK-0020-megasd-command-model.md). The serial reads as
zero, so no byte order is claimed. Failed commands also set a diagnostic that
the guest cannot see. Hardware FM fallback is never synthesized, and no other
flash cartridge's reset or error behaviour is borrowed.
