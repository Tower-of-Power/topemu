---
system: gb
component: "Mobile Adapter GB: reply latency"
question: "How long does each adapter take to prepare a reply, what is the shortest byte gap it accepts, and when exactly does it report `$F2`?"
impact: medium
impact_note: "time that games spend waiting; retry paths"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3782 — Mobile Adapter GB: reply latency

- **Question** — How long does each adapter take to prepare a reply, what is the shortest byte gap it accepts, and when exactly does it report `$F2`?
- **Why it matters** — The console waits with `$4B` until the reply starts. Too fast a reply is unlikely to break a driver, but it changes timing. A real adapter may lose bytes that come too close together.
- **What the references say** — The vendor library leaves 0.2 ms between bytes and 0.4 ms for the blue adapter. It also has delays of 40, 200 and 250 ms for TCP that depend on the adapter. libmobile gives two causes for `$F2` in a comment (`single-source`), but no code in it raises that error. Nobody publishes measured latencies.
- **How it could be settled** — Capture commands with no network part, such as `$17` and `$19`, for each colour. Then reduce the byte gap until errors appear.
- **Current implementation choice** — One fixed latency of 16,384 ticks (about 1 ms) for every local command, at least one `$D2` before the reply, and no minimum gap. `$F2` is never reported. See `crates/top-mobile-adapter/src/lib.rs`.
