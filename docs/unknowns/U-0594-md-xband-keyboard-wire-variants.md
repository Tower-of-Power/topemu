---
system: md
component: "XBAND keyboard"
question: "Which devices and client revisions use each discovery ID order, and what are the real command and queue semantics?"
impact: medium
impact_note: "XBAND text input"
filed_from: "MD keyboard survey on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0594 — Which XBAND keyboard IDs do retail clients accept?

- **Question** — Which expected ID is loaded by the named USA and Brazilian
  clients? Does any retail keyboard actually drive `3,C,6,9`? What are
  the acknowledgment timing, queue limits and partial-transfer behavior on
  retail units?
- **Why it matters** — The client compares all four discovery nibbles
  before accepting a device.
- **Evidence** — Catapult's protocol description and both archived Genesis
  keyboard firmwares agree on `C,3,6,9` (`official (vendor source)`).
  BlastEm agrees (`single-source`). The SpritesMind analysis reports the
  reverse order for the first two nibbles (`single-source`). The vendor
  client loads its expected ID from the keymap. See the
  [XBAND keyboard spec](../../crates/top-io/src/xband.rs).
- **USA client observation** — In a cold Tower run of the private
  [USA XBAND and Mortal Kombat pair](../../crates/top-cart/src/xband.rs) (behaviour note 14),
  the client sampled `C,3,6,9`, then read a type-`00` packet carrying
  an injected `1C` and wrote `FF` back on port 2
  (`single-source`, emulator observation).
- **How to settle it** — Read the expected ID in named US and BR clients
  directly. Capture TH, TR, TL and D0–D3 on physical keyboards from
  both regions, including multi-byte, partial and aborted transactions
  and the LED write.
- **Current implementation** — Tower uses `C,3,6,9` and the archived port-2
  protocol. It allows about two microseconds per TR acknowledgment and
  buffers 16 complete Set 2 transitions, preserving transition boundaries
  when forming read packets. Discovery and count-only reads retain staged
  data. Raising TH once the guest requests the first payload nibble drops
  the staged packet and preserves later events. Retail timing and queue
  limits remain open. The model handles the reviewed Genesis client's reset
  and LED writes. The Dih Shin firmware's `E1`, `E5` and `EA` commands and
  their arguments are outside that client path (`official (vendor source)`,
  `ref: Keyboard.zip Keyboard/Genesis/GenesisDihShin/catakybd.SRC`,
  `ref: catapult.tar.gz Catapult/Box-16bit-Feb96/Box/Genesis/Hardware/controls.c`).
  Tower decodes each following byte as a new command, so an `ED` argument
  to any of those unsupported commands would arm the LED write.

See the keyboard survey.
