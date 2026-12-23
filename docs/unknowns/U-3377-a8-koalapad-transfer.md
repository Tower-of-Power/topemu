---
system: a8
component: "KoalaPad tablet"
question: "What are the physical position curves and no-contact POT drives across Atari KoalaPad revisions?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Controller peripherals](../../crates/top-a8/src/controller_peripherals.rs) (issue #1837)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3377 — KoalaPad tablet response

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — What are the physical position curves and no-contact POT drives across Atari KoalaPad revisions?

**Why it matters** — Software that samples the controller's raw inputs can
observe differences from the compatibility profile.

**What the references say** — The KoalaPad Book pp. 100–103 reports decreasing counts from top/left and high counts off the surface. Altirra 4.40 uses an increasing linear mapping and requests minimum drive on pen-up. The physical transfer over the full surface is uncharacterized.
See the numbered references in the controller specification.

**How it could be settled** — Record POT completion, voltage and contact levels at a grid of known positions and on release, with different tablet and motherboard revisions.

**Current implementation choice** — Use Altirra’s axis and contact mapping. On renewed contact, an axis
keeps its pen-up drive until its calibrated count changes.
