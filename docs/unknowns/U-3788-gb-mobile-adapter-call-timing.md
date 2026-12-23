---
system: gb
component: "Mobile Adapter GB: call timing"
question: "How long do `$12`, `$14`, `$15`, `$21`, `$23` and `$28` wait before they fail, and how does an incoming call show before it is answered?"
impact: medium
impact_note: "calls between two adapters; error paths of online software"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3788 — Mobile Adapter GB: call timing

- **Question** — How long do `$12`, `$14`, `$15`, `$21`, `$23` and `$28` wait before they fail, and how does an incoming call show before it is answered?
- **Why it matters** — A console polls `$14` and `$17` while it waits for a call. The time limits decide whether both sides meet.
- **What the references say** — Dan Docs: `$14` fails at once with no call, `$15` waits up to 1 s when it has nothing to send, status 1 means ringing. libmobile: `$14` waits 1 s, dial and connect 60 s, a DNS server 3 s, sending 10 s, and it never reports ringing. Some of these carry a note that they need checking (`single-source`). The vendor library allows 90 s for a dial and 30 s for most commands.
- **How it could be settled** — Two adapters with phones or a phone-line simulator, and timed captures of both consoles.
- **Current implementation choice** — `$14` fails at once, `$15` waits 1 s of emulated time, and offline dials fail with the normal reply latency. The other commands have no time limit of their own. A dial while a call rings fails with error 1. See `crates/top-mobile-adapter/src/lib.rs`.
