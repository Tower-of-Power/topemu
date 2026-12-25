---
system: marty
component: "Firmware"
question: "Does the system ROM of the Free FM Towns Project load a disc's first sector on the console's memory map?"
impact: medium
impact_note: "decides whether a console build of the free firmware is worth making"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4717 — Free firmware on the console configuration

**Question** — Does the system ROM of the Free FM Towns Project load a disc's first sector on the console's memory map?

The wider question was whether that project's ROMs can boot software on the console. Their sources answer it: not as published.

**Why it matters** — Without a free replacement the console needs the original firmware.

**What the references say** — The project (`ref: TOWNSROM@7c0aa28be7a75d632564dc356cc5672cc16e7f20`) replaces the computers' system, operating system, dictionary and font ROMs. Read from its sources (`single-source (TOWNSROM)`), against the console's map (research note, sections 4 and 5):

- Its own start fits. Code, icons and logo lie in the top 256 KiB below 4 GiB, which the 24-bit bus brings to `FC0000h`–`FFFFFFh`. The planar window, the font window, the stack and the settings ports it uses exist on the console.
- It tells the software that the processor is not a 386SX (`3C22h` = 0) and gives the machine identification of a computer.
- The disc's system file reads the operating system ROM at physical address `C2014800h`. On the console that wraps to `014800h`, main RAM. The ROM is at `600000h`.
- It takes the memory size from `05E8h`. That port is open on a 2 MB console and reads `FFh`, so it records 127 MB.
- It always records that SCSI is present. When no disc and no floppy boots, it tries a hard disk. The status port `0C32h` is open there, and `FFh` keeps its command loop in the message phase for ever (`inferred`).
- It never touches the 2 MiB extension ROM, and the project has no replacement for it.

**How it could be settled** — Start the project's system ROM, built by the user, on the machine with a disc made for this project. The test passes when the disc's first sector is at `B0000h` and the far call into it happens. If it does, a console build has to change the points above.

**Current implementation choice** — The original firmware is required.
