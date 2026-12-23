---
system: a8
component: "SIO wire sampling"
question: "Which value is captured when an SIO receiver sample coincides with a wire transition?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit computer family ADR](../adr/0039-atari-8-bit-family.md) (issue #1816)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3331 — Coincident SIO pin changes and receiver samples

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — What happens at a drive's sample aperture when DATA OUT or
COMMAND changes, or at the POKEY receive aperture when an attached unit
changes DATA IN?

**Why it matters** — The last command bit, drive admission and the first
bit of a reply can depend on that ordering at unusual divisors or across
a subcycle offset.

**What the references say** — The SIO specification
gives the wire protocol and bit sampling. Altirra 4.40's receiver processes
bytes and their observed timing in `siomanager.cpp:885–964,1674–1760`.
It does not establish a physical setup/hold interval. See U-3321 for
the rate window and U-1943 for POKEY's own serial edge handling.

**How it could be settled** — Sweep relative phase while capturing the
command release, last data cell and reply start on a named computer and
drive. Compare guest receive flags on both sides of the boundary.

**Current implementation choice** — Follow the deterministic phase order
and tie matrix in the Atari 8-bit family ADR. A due device output edge
precedes the POKEY clock. The drive samples SOD after POKEY and the
computer bus strobe, and admits a final data cell before simultaneous
COMMAND release.
