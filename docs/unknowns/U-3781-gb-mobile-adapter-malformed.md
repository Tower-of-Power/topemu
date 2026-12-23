---
system: gb
component: "Mobile Adapter GB: malformed and early packets"
question: "What does the adapter return for a command before the session opens, for a length above 255, and for a wrong device byte in the acknowledge?"
impact: medium
impact_note: "error recovery of drivers; wrong answers could hide a fault in homebrew"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3781 — Mobile Adapter GB: malformed and early packets

- **Question** — What does the adapter return for a command before the session opens, for a length above 255, and for a wrong device byte in the acknowledge?
- **Why it matters** — A driver that starts wrongly either sees silence or an answer. Its recovery depends on that.
- **What the references say** — Dan Docs: no answer before the session, and long packets are discarded (`single-source`). libmobile means to do the same, but its code goes on to receive the packet and answers it. A run confirms this for both cases. A length of exactly 255 is also open: the libmobile buffer holds 255 bytes, so it accepts it, but its transfer limit, and the practice of the Game Boy Color driver, is 254. libmobile also lets only the blue adapter ignore the device byte, and suspects that yellow and red then send their own device byte again.
- **How it could be settled** — Send each case to a real adapter of each colour and record all returned bytes.
- **Current implementation choice** — Return to the search for the magic after the header in the first two cases, and `$D2` after a wrong device byte. Accept a length of 255. See `crates/top-mobile-adapter/src/lib.rs`, notes 6 and 11.
