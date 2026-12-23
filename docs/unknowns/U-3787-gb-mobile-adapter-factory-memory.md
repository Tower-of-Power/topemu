---
system: gb
component: "Mobile Adapter GB: factory configuration memory"
question: "What does the configuration memory of a new adapter contain, what is byte `$03`, and does anything use `$C0`–`$FF`?"
impact: low
impact_note: "first start without the setup program"
filed_from: "[Mobile Adapter GB](../../crates/top-mobile-adapter/src/lib.rs) (issue #842)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3787 — Mobile Adapter GB: factory configuration memory

- **Question** — What does the configuration memory of a new adapter contain, what is byte `$03`, and does anything use `$C0`–`$FF`?
- **Why it matters** — Software refuses to connect when the header or checksum is wrong, so a new adapter only affects the message shown.
- **What the references say** — Dan Docs gives the content after the setup program ran. libmobile fills an invalid memory with zeros, and keeps its own settings outside the 256 bytes. Neither names a factory state (`single-source`).
- **How it could be settled** — Read a new or reset adapter with `$19`. Only a hash and the description would be published, because the content can be personal.
- **Current implementation choice** — Start with 256 zero bytes and never change them except by `$1A`. See `crates/top-mobile-adapter/src/lib.rs`.
