---
system: marty
component: "Sprite"
question: "When two sprites overlap, does the entry with the higher or the lower index stay visible?"
impact: high
impact_note: "overlapping sprites drawn in the wrong order"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4701 — Which sprite entry ends on top

**Question** — When two sprites overlap, does the entry with the higher or the lower index stay visible?

**Why it matters** — Overlapping sprites drawn in the wrong order.

**What the references say** — the *FM TOWNS Technical Databook* (3rd ed.) contradicts itself: pages 119–120 and page 127 describe the processing order differently. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`), `src/video/sprite.cpp`, walks from the first index to 1023, so the highest index is drawn last and stays on top. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_sprite.sv`) also ends at index 1023 and lets later entries overwrite earlier ones. Neither implementation cites a measurement for the order.

**How it could be settled** — A test program that overlaps two opaque sprites and reads the drawn half back.

**Current implementation choice** — Entries are drawn from the first index to 1023 and later entries overwrite earlier ones. See `crates/top-marty/src/sprite.rs`.
