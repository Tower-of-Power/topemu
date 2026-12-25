---
system: marty
component: "Sprite"
question: "Does the sprite engine use rows 0 and 1 of the work half as its clear pattern, and does it never draw there?"
impact: medium
impact_note: "garbage or missing pixels in the top two rows of the sprite layer"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4702 — The first two rows of the sprite half

**Question** — Does the sprite engine use rows 0 and 1 of the work half as its clear pattern, and does it never draw there?

**Why it matters** — Garbage or missing pixels in the top two rows of the sprite layer.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) copies the first two rows over the rest to clear the half and never draws sprites in them. the *FM TOWNS Technical Databook* (3rd ed.) does not describe how the half is cleared. the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) measures the clear time, not its source. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_sprite.sv`, `towns_vram_ctrl.sv`) does the same: the first two lines replace the rest of the half, and sprite pixels on them are dropped. It cites no measurement for it.

**How it could be settled** — A test that fills rows 0 and 1 with a pattern, runs a transfer and reads the half back.

**Current implementation choice** — Rows 0 and 1 are the clear pattern and are never drawn. The clear pass copies them over the other rows, evenly over its time. See `crates/top-marty/src/sprite.rs`.
