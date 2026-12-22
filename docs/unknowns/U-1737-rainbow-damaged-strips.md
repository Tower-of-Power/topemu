---
system: pcfx
component: "HuC6271 (RAINBOW)"
question: "How does the chip treat a block that runs short, contains a header, finds no header or arrives late: how far does it search, how often does it restart in one strip, does an RLE block react to a marker, and what do unwritten RLE pixels hold?"
impact: medium
impact_note: broken or demo streams
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1737 — Damaged, short and late Rainbow strips

- **Question** — How does the chip treat a block that runs short, contains a header, finds no header or arrives late: how far does it search, how often does it restart in one strip, does an RLE block react to a marker, and what do unwritten RLE pixels hold?
- **Why it matters** — Some titles and homebrew ship streams with wrong sizes, and what shows depends on these rules.
- **What the references say** — The second emulator fits console captures: a short block is transparent, a header inside a block restarts the decode, and the search reaches at least 2824 bytes of padding (console, reported). The one-restart-per-strip rule is fitted to a single capture; its mechanism is unknown. The reference reads zero bits after the data, never restarts, searches 512 bytes and leaves old bytes in unwritten RLE pixels (ref). Pinned citations are in the [HuC6271 specification](../../crates/top-huc6271/src/lib.rs).
- **How it could be settled** — Extend the console test streams with each damage case for both block families and film the result.
- **Current implementation choice** — Console-backed rules of the specification (quirks 3 to 5 and 8); no marker restart in RLE blocks; unwritten RLE pixels transparent.
