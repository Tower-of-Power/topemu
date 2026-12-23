---
system: gb
component: "Mobile Adapter GB: reply data and error codes"
question: "How long are the replies to `$1A` and to a closed connection, and which error codes do `$11`, `$16`, `$21`, `$22`, `$24`, `$25` and `$26` really return?"
impact: low
impact_note: "drivers that check reply lengths or exact codes"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3784 — Mobile Adapter GB: reply data and error codes

- **Question** — How long are the replies to `$1A` and to a closed connection, and which error codes do `$11`, `$16`, `$21`, `$22`, `$24`, `$25` and `$26` really return?
- **Why it matters** — A driver can check the length of a reply or show the error code to the player.
- **What the references say** — Dan Docs: the `$1A` reply has 1 byte and the `$9F` reply none; `$22` fails with 0 or 1. libmobile: 2 bytes, 1 byte, and always 1. Dan Docs marks several codes with a question mark, and libmobile has no UDP. All `single-source`.
- **How it could be settled** — Run each command in each wrong state on a real adapter and record the reply packets.
- **Current implementation choice** — Follow Dan Docs, and never produce the codes that it marks as doubtful. The one exception is `$21`: a login that a service refuses, or that is malformed, returns 2. A second login in the same call is accepted. See `crates/top-mobile-adapter/src/lib.rs`.
