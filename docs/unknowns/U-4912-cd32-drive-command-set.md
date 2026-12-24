---
system: cd32
component: "CD drive commands"
question: "What are the times of the drive, the meaning of command codes 8 to 10, and the exact use of the position command?"
impact: medium
impact_note: "loading times, and titles that depend on them"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4912 — CD drive command set

- **Question** — The packets and the common commands are now taken from emulators. Open are the delay between a command and its reply, seek and spin-up times, the pace of the command ring, what codes 8, 9 and 10 do, whether a read stops at the end position, whether that position is included, and byte 10 bit 2 of the position command.
- **Why it matters** — The firmware talks to the drive before it shows the boot screen, and it waits for well-formed replies.
- **What the references say** — WinUAE and Minimig-AGA agree on the lengths and the checksum, at the revisions of the [reference note](../research/cd32/references.md). WinUAE describes the replies; its text gives the stop command one byte and its length table two. MAME treats code 5 as a table of contents request where WinUAE has the LED command, and reads byte 10 bit 2 as play or seek where WinUAE says it turns subcode off. All times in WinUAE are round numbers.
- **How it could be settled** — A capture of the traffic between Akiko and the drive on a console, or a service document of the drive. The commands the original firmware sends show which reading of code 5 is right.
- **Current implementation choice** — The header of `crates/top-akiko` holds the protocol, with WinUAE binding and its times marked as choices. No drive code exists.
