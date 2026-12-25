---
system: dc
component: "Tile accelerator"
question: "Why do tile lists miss entries when one list mixes user clip modes?"
impact: low
impact_note: "lists that change the user clip mode between polygons"
filed_from: "[Tile accelerator output](../../crates/top-holly/src/ta_bin.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5234 — Tile lists with several user clip modes

- **Question** — A list holds polygons without a user clip, with "inside" and with "outside". Which object entries does the chip write into the tiles?
- **Why it matters** — If the chip really loses entries, a program that mixes the modes shows missing objects on the console and not here.
- **What the references say** — The lxdream test data (<https://github.com/lxdream/lxdream>, `test/testta6.data`) lists the expected parameters and tile lists for such streams. The parameters agree with the documented clip. In the tile lists the entry of the last polygon before the first clipped one is missing, as if the next entry replaced it, and some later entries are missing too. The emulator of the same author does not reproduce these lists either, and it is not stated whether they were captured on a console (low).
- **How it could be settled** — A test program on hardware that sends two polygons with different clip modes over one tile and reads the object list back.
- **Current implementation choice** — Every polygon enters all tiles that its own clip mode leaves.
