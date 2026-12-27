---
system: pippin
component: "ADB keyboard and mouse"
question: "How do particular ADB keyboards and mice buffer changes, reset and identify themselves?"
impact: medium
impact_note: "short key and button presses, multi-device enumeration and fast motion"
filed_from: "[ADB keyboard](../../crates/top-adb/src/keyboard.rs) and [mouse](../../crates/top-adb/src/mouse.rs) (#2815 B-14)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5067 — ADB keyboard and mouse variants

- **Question** — How many changes can wait for a poll? Which survive Flush
  or reset? Which contact is the activator for Listen 3 FD? Which mice use
  the full negative range? Which keyboard variants distinguish right
  modifiers, latch Caps Lock or connect the power switch separately?
- **Why it matters** — A missed release leaves a key down. Rapid clicks and
  motion can fall between polls. The activator can determine which of two
  keyboards moves to a new address.
- **What the references say** — Linux v6.12
  (`drivers/macintosh/adbhid.c:277-291,488-497,958-977`) and TMK
  `99c12879` (`tmk_core/protocol/adb.c:509-549`,
  `converter/adb_usb/matrix.c:121-138,158-170,615-640`) agree on the
  keyboard event format, mouse axis order and signed fields. These host
  drivers do not establish device storage limits. The contact bits in
  register 2 are single-source (TMK). The converter notes describe several
  kinds of lock switch (`converter/adb_usb/README.md:83-86,113-115`).
- **How it could be settled** — Capture register 0, 2 and 3 transactions
  for identified keyboards and mice on a passive adapter. Hold a modifier
  through Flush and reset, delay a poll across a tap, alternate key edges
  until overflow, then repeat with two devices and the FD address command.
- **Current implementation choice** — The keyboard stores up to 128
  transitions, admits whole samples and replays held keys after reset.
  Flush keeps levels. It exposes one contact per modifier in handlers 2 and
  3 and takes Caps Lock as a contact. Command is its activator. Power only
  sends key data. The handler 1 mouse uses its button as activator, samples
  its level, and takes -64 to +63 counts per axis per report. Flush drops
  motion and acknowledges the button. Reset reports a held button again.
