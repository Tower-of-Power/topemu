---
system: md
component: "MegaNet keyboard"
question: "Which keyboard, if any, does the owner's MegaNet cartridge use?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0553 — Which keyboard, if any, does the owner's MegaNet cartridge use?

- **Question:** Does the Brazilian Tec Toy MegaNet menu support a physical
  keyboard in a reachable mode, and what device and connector does it require?
- **Why it matters:** The owner supplied `meganet.zip` as a keyboard test.
  Treating a Saturn passive adapter as a generic “Mega Drive keyboard” would
  claim compatibility without a matching protocol.
- **Evidence inspected:** Owner-supplied 262,144-byte cartridge, SHA-256
  `da604b5d4dd0bbb3c5f0a9242213bc0914ab0446af64785c3f64d606599701ed`.
  Static inspection of its I/O initialization at PC `$014FA0`, pad reads at
  `$014FD6`, and peripheral routine `$015366–$01552E`, called with port indexes
  0 and 1 from `$015070`. Confidence: `single-source` for this cartridge's
  software transactions; these do not measure physical hardware.
- **What it polls:** Control `$60`, idle Data `$60`, requiring raw idle nibble
  `0`; select with `$20`, then alternate `$00/$20`, using TL (bit 4) as the
  acknowledgment. It collects two header nibbles, flags/buttons, X high/low
  and Y high/low, then ends with `$60`. That is the Sega/Mega Mouse packet
  layout in [nibble peripherals](../../crates/top-io/src/nibble.rs), whose selected
  header is `B,F,F`. This routine does not use the folded two-sample ID; its
  initial raw `0` test rejects the Saturn adapter's idle `1` before entering
  the transaction. Saturn would instead send `1,3,4,...`. The two pad routines
  separately configure Control `$40` and sample TH low/high.
- **What this does not establish:** No physical-keyboard ID, key nibble sequence,
  or connector was identified in the routines above. Later menus, network
  content, another regional cartridge, modem hardware, or an on-screen keyboard
  may account for the reported keyboard support. Do not infer a new keyboard
  protocol from the cartridge's title or from the mouse routine.
- **How to settle it:** Reach and identify the owner's text-entry screen,
  capture its I/O traffic with the actual expected accessory or independently
  research that accessory into a separate cited spec. Check the exact cartridge
  hash against any other MegaNet distribution.
- **Current implementation choice:** Expose the documented Saturn passive
  adapter explicitly, and Sega/Mega Mouse separately. Do not implement a
  “Meganet keyboard” or spoof mouse identification for a keyboard. No hack.

## Headless comparison, 2026-12-10

Two fresh 360-field runs of this hash used the normal MD profile, with the
attachment on port 2 and a pad on port 1. Selected fields captured CPU bus
reads with `Inspect::trace` / Fast; other fields used Play. With Mega Mouse,
the reads at `$0153B8`, `$0153D0`, `$0153F8` and `$015414` showed raw nibbles
`0,B,F,F` on port 2. Subsequent payload reads followed the mouse flags,
buttons, X and Y layout. Scripted X motion +40 at field 240 and −20 at 300
changed the cartridge's software cursor X from 256 to 276 by field 301, and
its mouse-present flag was set for port 2. This is an application-level
response to the existing mouse model, not a hardware timing measurement
(`single-source`).

With SaturnKeyboard instead, the raw idle read at `$0153B8` was `1`; the
`TST/BNE` gate at `$0153C0–$0153C2` rejected the transaction before any keyboard
packet. An A make/break at fields 240/241 did not set the mouse-present flag
or move the software cursor. Both variants produced title-screen PNGs at
fields 239 and 301, kept outside the repository as requested. No typing
compatibility is claimed. This investigation found no keyboard ID or keyboard
nibble poll in the inspected boot/title path; the unresolved part stops here.

## Whole-image follow-up, 2026-12-11

archived project notes's Mega Net protocol topic
§11 (Desk revision `9dcd8e0ad65052bf6294e4ddeda2b132c55e9327`)
found only pad and mouse input throughout this image, including on-screen
typing (single-source software analysis). The 262,144-byte catalog image
was checked against both the Desk's SHA-1 and the SHA-256 above. It is the
original Mega Net cartridge. Its raw idle `0` check and cursor payload
differ from the XBAND `3,C,6,9` discovery and typed scan-code packet
described in the keyboard survey.
The owner's image question is settled. The original Tec Toy accessory and
the software revisions that accept it remain [U-0593](U-0593-md-tectoy-mega-net-keyboard.md).
