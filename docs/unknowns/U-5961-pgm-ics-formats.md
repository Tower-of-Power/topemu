---
system: arcade
component: "PGM ICS2115 sample bus"
question: "What is fetched for formats 2 and 3 and for an interpolated neighbour beyond a loop or bank edge?"
impact: medium
impact_note: "A second byte from the wrong address changes tone and boundary transients."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5961 — PGM ICS2115 sample bus

**Question** — What is fetched for formats 2 and 3 and for an interpolated neighbour beyond a loop or bank edge?

**Why it matters** — A second byte from the wrong address changes tone and boundary transients.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
FO:419–481,493–553 models duplicated lanes on PGM. I:375–419 reads adjacent bytes and treats odd formats as companded. T:699–733 identifies format 3 as noise.

**How it could be settled** — Drive a known alternating pattern on a test sample board. Capture M address, enables and serial samples at fractional positions, reversed loops and bank ends for all four formats.

**Current implementation choice** — No PGM implementation yet.
Use the PGM lane hypothesis for linear 16-bit. Leave the fourth source unverified and never seed noise from host randomness.
