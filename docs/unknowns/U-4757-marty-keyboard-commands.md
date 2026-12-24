---
system: marty
component: "Input"
question: "What does the keyboard controller answer to a reset without a keyboard, and when is the answer to command A1h short?"
impact: low
impact_note: "the firmware could wait longer at start, or take a missing keyboard for a present one"
filed_from: "[#3806](https://github.com/Tower-of-Power/topemu/issues/3806)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4757 — Answers of the keyboard to a reset

**Question** — Which part answers a reset on ports `0600h` and `0602h`: the controller or the keyboard? What arrives when no keyboard is plugged in? After which commands does `A1h` answer with two bytes instead of four?

**Why it matters** — Most consoles have no keyboard. The firmware resets it at start and acts on the answer.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/input/keyboard.cpp`) and the FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_keyboard.sv`) always have a keyboard. Both answer `A0h` with `B0h`, `7Fh`, `E8h`, `25h`, seen on a computer of the family with a JIS keyboard. In Geartowns `A1h` gives four bytes only right after `A0h`. In the FPGA core it gives two bytes only right after `A1h`.

**How it could be settled** — The command step of the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc4-input-storage/t43_keyboard.c`) on a console, with and without a keyboard, and with other commands before `A1h`. We found no published result.

**Current implementation choice** — The keyboard sends the answer, so without one nothing arrives and the ports read zero. `A1h` is as in Geartowns. See `crates/top-marty/src/keyboard.rs`.
