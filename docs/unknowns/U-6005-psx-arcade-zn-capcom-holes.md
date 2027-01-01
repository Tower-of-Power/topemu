---
system: arcade
component: "Capcom ZN game board decoder"
question: "What do empty sockets, unused pages and addresses that nothing decodes return?"
impact: low
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6005 — Capcom ZN empty sockets and holes

- **Question** — What do empty sockets, unused pages and addresses that nothing decodes return? Do the one-byte registers repeat across their window?
- **Why it matters** — A ROM check of a game, or of the vendor BIOS, can read past the last ROM and compare the result.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 475–521,604–651 gives sixteen pages and one address for each register. It does not say what an empty page returns, and some of its images are smaller than the pages.
- **How it could be settled** — Read each page of a board with a known population, then the addresses next to `1FB00000`, `1FB40010` and `1FB60000`, and compare the words with the last value on the bus.
- **Current implementation choice** — A page without a ROM reads as ones. Each register answers at its own address only. The board gives no value elsewhere, so that the motherboard decides. See [the decoder](../../crates/top-arcade-psx/src/capcom.rs).
