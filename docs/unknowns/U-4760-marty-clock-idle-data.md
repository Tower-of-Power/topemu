---
system: marty
component: "Clock chip"
question: "What do bits 3 to 0 of port 0070h read while the clock chip drives nothing?"
impact: low
impact_note: "a program that reads the port without the read strobe gets another value"
filed_from: "[#3996](https://github.com/Tower-of-Power/topemu/issues/3996)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4760 — Data bits of an idle clock chip

**Question** — What do bits 3 to 0 of port `0070h` read while the clock chip is not selected or its READ pin is low?

**Why it matters** — A program that waits for the ready bit reads the port in that condition. It normally looks at bit 7 alone.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/system/msm58321.cpp`) reads zeros. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/marty_mainboard.sv`) reads ones. MAME (`ref: mame@938df4c2bfd607a4632619e2fa91a1e5145cda25`, `src/mame/fujitsu/fmtowns.cpp`) shows the last levels that its model of the chip reported; we did not check what that model reports when the chip is deselected. The outputs of the chip are open drain, so ones are what pull-ups would give, unless the board's own data latch drives the lines. The hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc1-cpu-board/t15_rtc.c`) read the port only with READ high.

**How it could be settled** — On a console, write `00h` and then `0Fh` to port `0070h`, and after each read the port with `00h`, `04h` and `80h` in port `0080h`.

**Current implementation choice** — The bits read zero, as in Geartowns. See quirk 90 in `crates/top-marty/src/lib.rs`.
