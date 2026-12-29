---
system: arcade
component: "PGM Cave PGM single boards"
question: "What ARM-side interface and reset sequence correspond to each Cave production PCB and the location test?"
impact: high
impact_note: "A common command address assumption misroutes boot reads and falsely implies production protection coverage."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5975 — PGM Cave PGM single boards

**Question** — What ARM-side interface and reset sequence correspond to each Cave production PCB and the location test?

**Why it matters** — A common command address assumption misroutes boot reads and falsely implies production protection coverage.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
A1:16–28,181–235,1834–1855 models a type 1 style host interface on later parts. D:4784–4808,5154–5162,5207–5240,5316–5342,5669 distinguishes local boot layouts and lacks production internal firmware.

**How it could be settled** — Document PCB markings, populated sockets and reset and host select timing on original production and location-test hardware. Compare boot and service mode separately.

**Current implementation choice** — No PGM implementation yet.
Treat the production maps as host-side evidence only. Keep the location test separate and report unavailable internal firmware for production.
