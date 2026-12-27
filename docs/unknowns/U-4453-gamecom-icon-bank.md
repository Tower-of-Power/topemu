---
system: gamecom
component: "Cartridge icon"
question: "Which external bank does the launcher read for an icon on a mirrored or partial Game.com cartridge?"
impact: low
impact_note: "An image preview may differ from the launcher's icon."
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs) (issue #2907)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4453 — Icon bank numbering

- **Question** — Does the launcher pass the header's bank unchanged to the copy unit or translate it first?
- **Why it matters** — Even with a full 2 MiB image, banks 00h through 0Fh select system ROM. The first byte of a 1.75 MiB image appears at external address 40000h. On a smaller mirrored ROM, several external banks can refer to the same image bank.
- **What the references say** — The homebrew kit counts 16 KiB banks from the start of the file (`single-source`, board reference 15). The board selects system ROM below 40000h and maps a partial image above it (`single-source (MAME)`, board reference 11). Neither describes the launcher's handling of the bank byte.
- **How it could be settled** — Give the banks of a test cartridge distinct patterns. Compare the icon on the console with the header and the bank selected during the copy, for each wiring.
- **Current implementation choice** — Image inspection follows the kit and declines a missing bank. The running firmware reads the existing external bus, including mirroring and the system ROM.
