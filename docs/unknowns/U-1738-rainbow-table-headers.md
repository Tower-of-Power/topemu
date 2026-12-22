---
system: pcfx
component: "HuC6271 (RAINBOW)"
question: "Does a header of type FF with a zero or negative size (for example 0x8FFF) load the 128 bytes that follow as quantiser tables, and do rescale codes after column 15 take effect for the next strip?"
impact: medium
impact_note: one known title each
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1738 — Table-only headers and trailing rescale codes

- **Question** — Does a header of type FF with a zero or negative size (for example 0x8FFF) load the 128 bytes that follow as quantiser tables, and do rescale codes after column 15 take effect for the next strip?
- **Why it matters** — A wrong answer leaves stale quantisers and visibly wrong contrast in the affected titles.
- **What the references say** — The reference discards the 128 bytes and ignores anything after column 15 (ref). The second emulator loads the tables when size bit 15 is set and applies trailing rescale codes, citing one retail title for each (game, reported). Pinned citations are in the [HuC6271 specification](../../crates/top-huc6271/src/lib.rs).
- **How it could be settled** — Run a stream with a table-only header holding distinctive tables, and one with a trailing rescale code, on a console.
- **Current implementation choice** — Follow the reference: discard the table bytes and ignore trailing codes.
