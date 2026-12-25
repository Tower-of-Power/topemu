---
system: psx
component: "Controllers and memory cards"
question: "When does a memory card report a write error, and what does it send after an unknown command?"
impact: low
impact_note: "card test programs; games use the documented commands"
filed_from: "[Memory card specification](../../crates/top-psx/src/card.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4553 — Memory card errors

- **Question** — When does a memory card report a write error, and what does it send after an unknown command?
- **Why it matters** — Software that looks at bit 2 of the flag byte after a failed write would behave differently.
- **What the references say** — `psx-spx` ("Memory Card Read/Write Commands") says that bit 2 seems to mean a write error, that the failing command itself never shows it, and that it may appear on the next one. It also says that an unknown command ends the exchange, but sometimes only after one more byte (`doc (psx-spx)`). Mednafen never sets bit 2 and ends at once (`single-source (Mednafen)`).
- **How it could be settled** — Send wrong checksums, frame numbers past the end and unknown commands to several original cards, and log the answers of the following commands.
- **Current implementation choice** — As in Mednafen: bit 2 stays clear, and the exchange ends at the unknown command.
