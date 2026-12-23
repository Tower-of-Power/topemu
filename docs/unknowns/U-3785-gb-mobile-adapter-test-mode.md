---
system: gb
component: "Mobile Adapter GB: firmware version command"
question: "What exactly does command `$3F` do on the serial side, and what state does it leave?"
impact: low
impact_note: "no known program uses it"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3785 — Mobile Adapter GB: firmware version command

- **Question** — What exactly does command `$3F` do on the serial side, and what state does it leave?
- **Why it matters** — Only a diagnostic program would send it.
- **What the references say** — Dan Docs: the version goes out on the phone side and only `$16`, and `$11` on blue, work afterwards. It also says the command is refused while the line is in use, without a code. libmobile answers with error 1. Both `single-source`.
- **How it could be settled** — Send it to a real adapter, record both connectors, then try every command.
- **Current implementation choice** — Enter a state that ignores every command except those two; error 1 while in a call. See `crates/top-mobile-adapter/src/lib.rs`.
