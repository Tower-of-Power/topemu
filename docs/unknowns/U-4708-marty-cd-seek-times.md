---
system: marty
component: "CD"
question: "What are the seek time by distance, the spin-up time and the read latency of the console's drive?"
impact: medium
impact_note: "loading times, and titles that race the drive"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4708 — CD seek, spin-up and stop times

**Question** — What are the seek time by distance, the spin-up time and the read latency of the console's drive?

**Why it matters** — Loading times, and titles that race the drive.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) fits a model to measurements of one Marty 2, whose drive its author reports as misreading. the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) publishes ranges for the end of a stop, pause and read, not a seek curve.

**How it could be settled** — The CD timing test of the public discs on more consoles.

**Current implementation choice** — The reference emulator's model, with every constant in one table. Until the seek command exists, `crates/top-marty/src/cd.rs` has fixed times of that model in its place: 96 ms to the first sector, the shortest one, and 129 ms for a turn of the disc. A stop takes 850 ms, or 150 ms if the disc already stands, and a pause 77 ms. After a stop the first sector comes after 1.9 s, the first audio after 2.2 s, and the table of contents after 2.89 s with 40 ms between its entries.
