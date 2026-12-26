---
system: arcade
component: "Model 1 TGP program identity"
question: "Which 315-5711 and 315-5724 program hashes correspond to working silicon?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5770 — TGP program identity

## Question

Which 315-5711 and 315-5724 program hashes correspond to working silicon?

## Why it matters

Four titles depend on these masks. The two racing sets provide a control.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 1306–1307, 1453–1454, 1558–1559, 1777–1778] flags both programs. [D0 1359–1360] reports
a different flagged 5711 identity.

## How it could be settled

Compare independent reads by chip marking and hash. On matching boards compare arithmetic,
collision and FIFO result traces against both program revisions.

## Current implementation choice

No driver yet. Require the pinned hash and preserve bad-dump status. Never substitute a
different program or repair bytes by guesswork.
