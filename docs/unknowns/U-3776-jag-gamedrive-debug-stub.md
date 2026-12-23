---
system: jag
component: "GameDrive debug stub"
question: "How does the console-side debug stub of the GameDrive receive uploads, which DRAM does it use, and what machine state does a started program find?"
impact: low
impact_note: "exact state after an upload"
filed_from: "[GameDrive](../../crates/top-cart/src/gamedrive.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3776 — GameDrive debug stub

- **Question** — How does the console-side debug stub of the GameDrive receive uploads, which DRAM does it use, and what machine state does a started program find?
- **Why it matters** — A program that works after an upload to a real board can depend on what the stub set up.
- **What the references say** — The host tool says that uploads need the stub and that DRAM from `$2000` is allowed (`official`). The stub is part of the cartridge firmware and is not published.
- **How it could be settled** — Documentation from the maker, or a program on a real board that records registers at its start.
- **Current implementation choice** — None yet. Plan: no stub. The existing development sideload places the file and defines the start state.
