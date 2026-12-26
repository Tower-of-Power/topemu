---
system: arcade
component: "Model 1 Sound board population and decode"
question: "Which program and RAM aliases, sample sockets and analog routes exist by revision?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5790 — Sound board population and decode

## Question

Which program and RAM aliases, sample sockets and analog routes exist by revision?

## Why it matters

Different sound ROM coverage and missing sample banks can affect boot and stereo balance.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 456–555, 1456–1466, 1780–1789] gives a socket survey, an option board and a flagged
NetMerc sample. [A 17–41, 53–84] maps a wider RAM aperture and an upper program alias.

## How it could be settled

Check chip markings, jumpers and independent sample hashes. Compare reads at 020000 and
080000, write distinct RAM patterns 4000 apart, then measure clocks and isolated channel
gains on each board.

## Current implementation choice

No driver yet. Keep aliases distinct from inventory reloads. Preserve two sample regions
and the dump warning.
