---
system: pico
component: "Keyboard Pico"
question: "How does the Storyware connector map to the nibble register, and which regional sets shipped?"
impact: low
impact_note: "Pico typing software"
filed_from: "MD keyboard survey on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0596 — Keyboard Pico connector and cartridge interface

- **Question** — What signals and timing appear at the cartridge connector,
  how do they map to the host-visible `$200001` interface, and what drives
  the unused packet slots? Which releases shipped outside Japan, including
  the Korean layout and any Tec Toy set?
- **Why it matters** — Keyboard Pico Storyware has its own probe and typing
  input. Plug shape and a Saturn-like packet are insufficient to establish
  interchangeable accessories.
- **What the references say** — [qufb's Pico research](https://qufb.gitlab.io/writeups/pico#keyboard-pico)
  documents the software-visible nibble poll, AT and XT tables and a Korean
  variant (single-source). [Retro School](https://retro.school/en/catalog/sega/pico/accessory/pico-acc-keyboard-pico/)
  describes the Japanese sets and cartridge connector (catalog lead).
  [Brazilian Pico coverage](https://www.vgdb.com.br/consoles/pico/) confirms
  the console and leaves local keyboard distribution open.
- **How it could be settled** — Compare the Japanese and Korean units and
  cartridge boards. Trace the connector and capture the bus and socket
  during the built-in diagnostic, typing, and unplug/replug. Look for an
  attributed Brazilian SKU, advert or manual.
- **Current implementation choice** — Keep this in the Pico machine profile
  when added. No plain MD attachment or hack.
