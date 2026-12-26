---
system: arcade
component: CPS-1 M6 conversion board
question: "Which signals address the 64 KiB device at U133 and where do its outputs go?"
impact: low
impact_note: "The M6 board alone may have additional priority logic."
filed_from: "[S9263B sockets](../../crates/top-arcade/src/romset/cps1/conversions.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5605 — M6 conversion device

The M6 board has an extra socket whose connection to the video circuit is
unclear. MAME at `ec9abd86c6c9029f67e9cf4908ef5426b78d3eab` identifies the
device separately in `src/mame/capcom/cps1.cpp:11308-11309` and uses the
usual B-21 and S9263B decoding in `cps1_v.cpp:1922` (single-source).
The inventory is known. Its use for priority is conjectural.

Trace U133's address, data and enable pins on an M6 PCB and compare them
with layer and object activity during overlapping opaque pixels. Meanwhile
retain the socket in the verified set and its identity without routing
unverified signals into the compositor.
