---
system: psx
component: "CD-ROM controller commands"
question: "Which commands fail with error 0x80 when there is no disc?"
impact: low
impact_note: "firmware menus and programs that set up the drive before a disc is in"
filed_from: "[CD-ROM controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4546 — CD-ROM commands without a disc

- **Question** — Which commands fail with error 0x80 when there is no disc?
- **Why it matters** — A program can send the mute or the position command before it knows whether a disc is present. An error in place of an acknowledge takes another path.
- **What the references say** — The community hardware specification lists `02` to `09`, `0B` to `0D`, `10` to `16`, `1A`, `1B` and `1D`, but its table for `1A` shows an acknowledge with an empty drive (`doc (psx-spx)`). Mednafen fails only the commands that read the disc, and `1A` too (`single-source`).
- **How it could be settled** — A hardware test that sends every command with an empty drive, with the lid closed and open.
- **Current implementation choice** — The commands that need disc data fail. Setloc, mute, demute, setfilter, stop and pause are accepted. `1A` follows the table of the specification.
