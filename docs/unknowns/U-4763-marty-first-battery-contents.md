---
system: marty
component: "Settings and backup memory"
question: "What do the settings and the backup memory hold in a console that was never used, and what does the system ROM make of it?"
impact: medium
impact_note: "the first start can show a set-up screen, or fail, where a console does not"
filed_from: "[#4234](https://github.com/Tower-of-Power/topemu/issues/4234)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4763 — First contents of the battery-backed memories

**Question** — What do the settings memory and the backup memory hold when a console starts for the first time, or after its battery was empty? Does the system ROM bring them into order by itself?

**Why it matters** — The host has no file at the first start. If the system ROM trusts bytes that it did not write, the first start goes wrong.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/system/memory.cpp`) starts both memories with zeros and then puts records of the system software into the settings memory. It adds fewer of them on the console than on the computers. By its comments the system ROM checks a sum and a mark in the first 2 KiB and clears the records there if they do not match. MAME (`ref: mame@938df4c2bfd607a4632619e2fa91a1e5145cda25`, `src/mame/fujitsu/fmtowns.cpp`) starts the settings memory with zeros. Neither says what a real console holds.

**How it could be settled** — Start the system ROM with several fills of both memories, and compare what it leaves there and what it shows. A dump of a console whose battery was changed would tell the fill itself.

**Current implementation choice** — Both memories start with the fill that the launch asks for, as all other memories do, and no record is put there. See `top_marty::memory`.
