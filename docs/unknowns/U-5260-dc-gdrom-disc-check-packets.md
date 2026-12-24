---
system: dc
component: "GD-ROM drive"
question: "What do the two packets the boot ROM sends for its disc check ask for, and what does the drive answer for a GD-ROM, a MIL-CD and an ordinary CD?"
impact: high
impact_note: "no disc boots until the check is answered"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5260 — GD-ROM drive: the disc check packets

- **Question** — The parameters and data phases of packet codes `70` and `71`, the reply for each kind of disc, and whether the reply depends on the disc beyond its kind.
- **Why it matters** — The boot ROM refuses to start a disc whose check fails. The plan (decision D12) answers the check at command level.
- **What the references say** — Sega's packet specification (version 1.30, read in full on 2026-12-24) does not list these codes. Public write-ups mention a vendor command pair used at boot without documenting it.
- **How it could be settled** — A research agent describing the reference emulator's reply in our own words (plan ticket R-05); a bus capture from a console.
- **Current implementation choice** — `top-gdrom` decodes both codes as `PacketCommand::DiscCheck` and refuses them as unsupported commands (sense 5, code `20`).
