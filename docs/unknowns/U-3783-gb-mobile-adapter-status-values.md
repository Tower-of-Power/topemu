---
system: gb
component: "Mobile Adapter GB: call type and status values"
question: "What do the first data byte of `$12` and bytes 1 and 2 of the `$17` reply mean, and which values does each adapter accept or return?"
impact: low
impact_note: "games that depend on one value"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3783 — Mobile Adapter GB: call type and status values

- **Question** — What do the first data byte of `$12` and bytes 1 and 2 of the `$17` reply mean, and which values does each adapter accept or return?
- **Why it matters** — The call type can make a dial fail. One known game changes a limit when byte 2 is `$F0`.
- **What the references say** — Games send call type 0, 1 or 2 by adapter (`consensus` with the vendor library). Dan Docs adds 16 for blue and 9 for red; libmobile refuses 16 on blue. Byte 1 is `$4D` or `$48`, byte 2 normally 0 (`single-source`). No source explains them, and none gives byte 1 for the green adapter.
- **How it could be settled** — Sweep the call type on each adapter, and read `$17` with different phones.
- **Current implementation choice** — Accept what Dan Docs lists, return `$4D` for blue and `$48` for the others, and 0 in byte 2. With no phone, bytes 1 and 2 are the same. See `crates/top-mobile-adapter/src/lib.rs`.
