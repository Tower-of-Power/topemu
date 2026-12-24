---
system: dc
component: "Tile accelerator"
question: "How are object pointer blocks taken from the overflow area when the lists use different block sizes?"
impact: low
impact_note: "frames that overflow a tile list whose block size differs from the opaque list"
filed_from: "[Tile accelerator output](../../crates/top-holly/src/ta_bin.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5233 — Overflow blocks of different sizes

- **Question** — `TA_ALLOC_CTRL` gives each list type its own block size. When a tile of a list other than the opaque one needs a second block, by how much does `TA_NEXT_OPB` move, and where does the block start with downward growth? What does `TA_NEXT_OPB` hold after `TA_LIST_INIT` when the opaque list has no blocks? The same doubt holds when `TA_ALLOC_CTRL` changes the opaque size before `TA_LIST_CONT`.
- **Why it matters** — A wrong distance makes blocks overlap, and objects disappear from tiles.
- **What the references say** — The lxdream test data (<https://github.com/lxdream/lxdream>, `test/testta4.data`) covers overflow only with blocks of 8 words in every list. It also shows that with downward growth `TA_NEXT_OPB` starts below `TA_NEXT_OPB_INIT` by the block size of the opaque list, with sizes 32, 16 and 0 in the other lists (measured by its author, medium).
- **How it could be settled** — A test program on hardware that overflows a translucent list with larger and smaller blocks than the opaque list, in both directions, and reads `TA_NEXT_OPB` and the links.
- **Current implementation choice** — The pointer moves by the block size of the open list. With downward growth it stays one opaque block below the free area, so blocks do not overlap. The size is the one in the register at that moment. If a program with downward growth changes it between two passes, the first new block of the second pass can overlap or leave a gap.
