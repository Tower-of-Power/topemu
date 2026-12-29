---
system: arcade
component: "Taito SROM Yamaha variant"
question: "Which SROM revisions populate the six-FM-channel YM2610B?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6003 — Taito SROM Yamaha variant

- **Question** — Which SROM revisions populate the six-FM-channel YM2610B?
- **Why it matters** — A four-channel model can silently lose two FM voices.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 775–805 labels a YM2610. Z 924–944 selects YM2610B. The distinction is described in [TopEmu OPNB](../../crates/top-opnb/src/lib.rs#L212-L225).
- **How it could be settled** — Photograph the marking and run isolated key-ons for all six slot codes with the sample engines muted. Check both outputs for each revision.
- **Current implementation choice** — No driver yet. Use the B variant as the provisional SROM target. Require a six-slot witness before treating the existing four-channel engine as sufficient.
