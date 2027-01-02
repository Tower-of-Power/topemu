---
system: arcade
component: "Psikyo ROM page decode"
question: "How do sparse sockets, out-of-range test pages and the upper half of the 4 Ever data ROM decode?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6505 — Psikyo ROM page decode

## Question

How do sparse sockets, out-of-range test pages and the upper half of the 4 Ever data ROM
decode?

## Why it matters

The game can read ROM through service windows that do not cover the apparent allocation.

## What the references say

Single-source. S:383–393,533–546,1231–1245 maps a second PS3 aperture and partially
populated PS5V2 boards. W:18 describes 12 bits while D:229–241 uses 13. D:270–271,660–689
maps 2 MiB of a 4 MiB data chip. D:696–729 needs repeated graphics.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Read boundary pages with different preceding bus values. Compare digests of aliases and
trace upper address and chip-enable pins on populated and empty sites. Check U1 while
exercising all PS4 selects.

## Current implementation choice

The PS3-V1 recipes keep complete members at their sockets. The first 32 MiB of graphics in
Sol Divide have no chips and read 0, as in the comparison. The bus of a real board may
return another value there. The PS5 recipes fill every socket, and their data ROM of 512 KiB
is not repeated above its end. The PS5V2 recipes keep the empty graphics sockets of each
game as holes that read 0. G-Taste has graphics only from 4 to 20 MiB. Their sample ROMs of
2 MiB are not repeated.

Hot Debut fills the graphics sockets of PS4 from 0 to 24 MiB and has no data ROM. A page past
the fitted graphics and the empty data socket read 0. The other PS4 sets have no recipe yet.
Preserve their declared aliases. 4 Ever needs a data ROM of 4 MiB behind a window of 2 MiB.
