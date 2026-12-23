---
system: tdo
component: "Draw list, CEL engine tap"
question: "How should texels that write no dot reach the draw list?"
impact: low
impact_note: "a minified CEL gains sharper edges but not the texels the machine skipped"
filed_from: "[ADR-0044](../adr/0044-draw-list-enhancement-contract.md) (issue #907)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3692 — Texels smaller than a dot are not in the 3DO draw list

## Question

The first producer taps the CEL engine where the board commits a bus beat
(`crates/top-machine-tdo/src/machine.rs`, `commit_cel_beat`). A source texel
whose projected quad covers no top-left dot sample writes nothing, so it
commits no beat and the tap never sees it. The engine skips it inside
`Madam::begin_sample_quad` (`crates/top-madam/src/cel.rs`).

At a higher internal resolution such a texel could cover samples. To show
it, the engine itself has to report the quad, and for a flat quad the code
it would have stored.

The open design question: is that a generic sink parameter through the scan
functions of the chip, or a host-side buffer the chip fills when asked?
Both touch the hottest loop of the 3DO, which the speed work is changing.

## Why it matters

Without it a CEL drawn smaller than its source looks as it does natively,
with sharper edges on the texels that were drawn. That is the visible limit
of the first version of the option.

## What the references say

Nothing: this is about our own tap, not about hardware.

## How to answer

Decide after the 3DO speed work settles the shape of the CEL scan loop.
Measure the cost of the in-chip hook under `Play` before adopting it: it
must fold away.
