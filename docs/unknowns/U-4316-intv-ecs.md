---
system: intv
component: "Entertainment Computer System"
question: "Which page bits does the ECS decode, which socket feeds each port, and how loud is the second PSG relative to the first?"
impact: medium
impact_note: "cartridge visibility, player order and six-channel audio"
filed_from: "[ECS](../../crates/top-intv/src/ecs.rs) (#2861)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4316 — ECS page selection, hand controllers and sound

- **Question** — Do page numbers 2 through 15 turn off the resident ROM, alias an existing page or leave the latch alone? Which hand controller is wired to port A? What are the two PSG gains?
- **Why it matters** — A cartridge can share a ROM window with the ECS. Extra players and the loudness of music depend on the adapter wiring.
- **Evidence** — References 2 and 3 of the [ECS specification](../../crates/top-intv/src/ecs.rs) agree on the reset page and the three ROM page numbers (consensus). The first accepts a four-bit selection and the second only changes pages for 0 and 1. Neither gives a physical socket measurement or calibrated audio levels. U-4302 and U-4303 cover narrow bus reads and the AY variants.
- **Measurement** — With a probe cartridge, select each page from both visible and hidden states and observe ROM enable. Press one key on each side and read both ports. Record the same steady tone from each chip separately and together at the console output.
- **Current choice** — Follow the four-bit decoder (single-source, plan D2). Use the console's right A and left B convention. Weight all six channels equally, dividing their sum by six before mixing speech.
