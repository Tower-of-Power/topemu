---
system: marty
component: "Memory"
question: "Did a 4 MB configuration of the console exist, and how is it reported?"
impact: low
impact_note: "an optional machine setting"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4711 — Expansion RAM for the console

**Question** — Did a 4 MB configuration of the console exist, and how is it reported?

**Why it matters** — An optional machine setting.

**What the references say** — MAME and Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) offer 4 MB and describe an expansion card; the second reports the size at port 05E8h only when the card is present. An encyclopedia article says the console cannot be expanded.

**How it could be settled** — A period catalogue, or a photograph of the card.

**Current implementation choice** — The standard console has 2 MiB. RAM1 offers
the 4 MiB configuration of the two references as an explicit launch choice.
An [aftermarket report](U-4764-marty-ram-card-decode.md) supports the existence
of expanded consoles but leaves Fujitsu's involvement unresolved.
