---
system: marty
component: "Input"
question: "How are the bytes of the keyboard paced on the line and in the controller, and what does the interrupt port read while the interrupt is off?"
impact: low
impact_note: "a program that reads the second byte of a key without a look at the status could miss it"
filed_from: "[#3806](https://github.com/Tower-of-Power/topemu/issues/3806)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4756 — The line of the keyboard

**Question** — How long does a byte take, and does the keyboard send the next one while the last one was not read? How many bytes can wait? How long does the controller take to accept a command? Does bit 0 of port `0604h` show the cause while the interrupt is off?

**Why it matters** — A program could read the second byte of a key message before it has arrived, or lose keys when it reads rarely.

**What the references say** — The *FM TOWNS Technical Databook* (3rd ed.) gives 9600 bit/s with even parity \[research note, section 10], which makes eleven bits with one stop bit. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/input/keyboard.cpp`, `src/input/keyboard.h`) makes queued bytes readable at once, up to 32, and only spaces the interrupts, 1/1200 s after each read. Its port `0604h` shows the cause also while the interrupt is off. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_keyboard.sv`) sends each byte in ten bit times, also while the last one waits in the controller, queues 16 bytes, keeps status bit 1 set for 40 µs after a command, which it marks as unmeasured, and shows the cause only while the interrupt is on.

**How it could be settled** — The keyboard test of the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc4-input-storage/t43_keyboard.c`) times each byte, fills the queue, times status bit 1 and reads the cause with the interrupt off. We found no published result.

**Current implementation choice** — Each byte takes eleven bits. The keyboard waits while the controller's buffer is full, so a read is followed by the next byte one byte time later, as the interrupts of Geartowns are. The queue has 32 bytes, commands are accepted at once and the cause does not depend on the enable, as in Geartowns. See `crates/top-marty/src/keyboard.rs`.
