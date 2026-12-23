---
system: gb
component: "Mobile Adapter GB: bit level"
question: "How does the adapter handle an incomplete byte, the slow clock, and the exact clock edges?"
impact: low
impact_note: "consoles that stop a transfer; homebrew on the slow clock"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3786 — Mobile Adapter GB: bit level

- **Question** — How does the adapter handle an incomplete byte, the slow clock, and the exact clock edges?
- **Why it matters** — Writing `SC` in the middle of a byte leaves the adapter with a partial byte. Without a rule for that, every later byte is shifted.
- **What the references say** — All sources describe whole bytes. libmobile asks its host to restart the serial port every 0.5 s while no session is open, to regain bit alignment. That is its own measure. Dan Docs names only the fast clock (`single-source`).
- **How it could be settled** — Stop a transfer after 1 to 7 bits, then send a normal packet after different pauses. Repeat at 8,192 Hz.
- **Current implementation choice** — Count clock edges only, accept any rate, and drop a partial byte when the sleep timer ends. The timer restarts at each clock edge, not at each complete byte, so a byte that begins just before the limit is not cut. See `crates/top-mobile-adapter/src/lib.rs`, notes 1 and 2.
