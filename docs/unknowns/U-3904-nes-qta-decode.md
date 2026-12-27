---
system: nes
component: "Konami VRC5 (QTa, mapper 547)"
question: "Which addresses alias the translation ports, how does console reset affect IRQ, and can the upper pattern window expose font ROM directly?"
impact: low
impact_note: "Diagnostic reads, reset during a countdown and undocumented font access"
filed_from: "[QTa specification](../../crates/top-cart/src/nes/tier2/qta.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3904 — Konami QTa address decode and reset

## Question

Do CPU reads elsewhere in the $DC and $DD pages drive translation results?
Which latches survive console reset? Can a program select the font directly
at PPU $1000 without a preceding background tile fetch?

## Why it matters

Diagnostics could distinguish PRG data from glyph metadata. A retained
counter could also cause an interrupt during restart. No licensed release
is known to require the direct font path.

## What the references say

The [specification](../../crates/top-cart/src/nes/tier2/qta.rs) pins the sources.
NESdev [1] considers page decoding probable. Both puNES [2] and FCEUX [3]
use exact read addresses (consensus). The former retains state across a
soft reset (single-source). The latter reports an additional upper-window
mode without specifying how to enable it (single-source).

## How it could be settled

Use a programmable daughterboard with distinct bytes at adjacent addresses.
Compare both read pages after changing the JIS inputs. Pulse console reset
during a running count and trace M2 and IRQ. Compare CPU-driven pattern
reads against known RAM markers while varying the unused bank bits.

## Current implementation choice

Decode writes by page and reads at $DC00 and $DD00 only. Preserve the IRQ
and banking latches on console reset. Keep the upper sprite and CPU pattern
window on RAM half 1.
