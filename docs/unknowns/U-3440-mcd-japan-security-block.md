---
system: mcd
component: "Mega-CD disc security block"
question: "What does the security block of a Japanese disc look like, and can a disc's block and its header territory disagree?"
impact: low
impact_note: "decides only which console the automatic Region setting picks for a disc"
filed_from: "[automatic console region](../../crates/top-content/src/region.rs) (issue #2123)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3440 — Japanese Mega-CD security block

**Question** — What is the length and opening of the security block at offset
`$200` of a Japanese disc, and does any published disc declare one region in
its block and another in its header territory field?

**Why it matters** — The automatic Region setting recognises USA and Europe
discs by the length of the block, which the console's boot ROM compares. It
cannot recognise a Japanese block, so a Japanese disc is placed by its header.
A Japanese disc with an empty or wrong header starts on the USA console, whose
boot ROM refuses it, until the player chooses the region.

**What the references say**

- Own reading of catalogued boot ROM images, by SHA-1: `f4f315ad…` (USA) and
  `f891e0ea…` (Europe) hold an uncompressed reference block and the loop that
  compares it with the disc. `4846f448…` (Japan) holds neither in that form.
  Confidence: `verified` for these images.
- The Japanese image has compressed data that may expand to a shorter block,
  about `$156` bytes. Confidence: `unverified`.
- No official document found so far gives any of the three lengths.

**How it could be settled** — Trace the disc check of a Japanese boot ROM and
record how many words it compares. Then survey the first data sector of discs
of all three regions, noting only the block length and the territory field.

**Current implementation choice** — USA or Europe when the block has that
region's length; otherwise the header territory, with the order USA, Japan,
Europe; otherwise the USA console.
