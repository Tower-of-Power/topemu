---
system: psx
component: "RAM size register"
question: "What does a read of an enabled RAM bank with no chips behind it return?"
impact: low
impact_note: "only software that changes the RAM size register"
filed_from: "[Memory control specification](../../crates/top-psx/src/memctl.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4581 — RAM bank without chips

- **Question** — What does a read of an enabled RAM bank with no chips behind it return?
- **Why it matters** — Only software that enables the second bank on a retail console sees it.
- **What the references say** — `psx-spx` ("Memory Control") gives the size of both banks and says that an address outside the enabled banks raises an exception. It does not describe an enabled bank without chips (`doc (psx-spx)`).
- **How it could be settled** — A test program that enables the second bank and reads it.
- **Current implementation choice** — `RamBanks` reports the sizes. The board does not exist yet.
