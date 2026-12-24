---
system: psx
component: "CD-ROM controller commands"
question: "Which controllers obey the unlock sequence, and what does its first command do in the middle of a sequence?"
impact: low
impact_note: "programs that unlock the drive to read a disc without the licence of the console"
filed_from: "[CD-ROM controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4549 — Edges of the unlock sequence

- **Question** — Which controllers obey the unlock sequence, and what does its first command do in the middle of a sequence?
- **Why it matters** — A program that sends the sequence twice, or on an early controller, reads its disc or does not.
- **What the references say** — `psx-spx` says that the sequence works from version `0xc1` on in America and Europe and not in Japan. The same section also says that all versions seem to have it. A command out of order, or with other words, locks the drive (`doc (psx-spx)`). It does not say whether `0x50` out of order also counts as the first command of a new sequence.
- **How it could be settled** — A program that sends the sequence once, twice, and after a broken one, on one console of each controller version, and tries to read a disc without a licence each time.
- **Current implementation choice** — Version `0xc0` and Japanese controllers ignore the sequence. `0x50` always locks the drive and starts a new sequence.
