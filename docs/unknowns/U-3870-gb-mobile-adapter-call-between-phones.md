---
system: gb
component: "Mobile Adapter GB: call between two phones"
question: "How long do data and the set-up of a call between two phones take, and what happens to a call that comes when the adapter cannot ring?"
impact: low
impact_note: "calls between two adapters"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/call.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3870 — Mobile Adapter GB: call between two phones

- **Question** — How long do data and the set-up of a call between two phones take, and what happens to a call that comes when the adapter cannot ring?
- **Why it matters** — A game that plays over the telephone sees the delay of each transfer, and both sides must meet.
- **What the references say** — The specification of the adapter gives no delay of the telephone network and no rule for a call that comes without a session (`none`). The time limits of the commands are in U-3788.
- **How it could be settled** — Two adapters with phones or a phone-line simulator, and timed captures of both consoles.
- **Current implementation choice** — Each word on the line takes 2^18 ticks, about 16 ms. Any number reaches the other phone. A phone that cannot ring is tried again each second for 60 s, and then the dial fails with error 3. At most 4,096 bytes wait for one side, and later ones are lost. See the header of `crates/top-mobile-adapter/src/call.rs`.
