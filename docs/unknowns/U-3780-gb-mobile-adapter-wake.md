---
system: gb
component: "Mobile Adapter GB: wake-up and sleep"
question: "What does the adapter return while it wakes up, how long does that take, when exactly does it sleep, and what powers it?"
impact: low
impact_note: "programs that skip the documented wait"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3780 — Mobile Adapter GB: wake-up and sleep

- **Question** — What does the adapter return while it wakes up, how long does that take, when exactly does it sleep, and what powers it?
- **Why it matters** — Known drivers send one byte, wait and discard the answer. A driver that does not wait would show the difference.
- **What the references say** — Dan Docs: the first byte is garbage, about 100 ms are needed, sleep comes after 3 s. libmobile: a clean `$D2` from the first byte, and a comment that the 3 s were verified on hardware, with no log. The vendor library waits 120 ms. All `single-source` for the adapter. None says which side powers it or what a console reset does.
- **How it could be settled** — Logic-analyser capture of the first 200 ms after different pauses, and a sweep of the pause around 3 s, for each colour.
- **Current implementation choice** — Return `$D2` at once, sleep after exactly 3 s of emulated time, and keep the adapter's state through a console reset. See `crates/top-mobile-adapter/src/lib.rs`, note 2.
