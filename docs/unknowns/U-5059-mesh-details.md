---
system: pippin
component: "MESH SCSI controller"
question: "Which commands of the MESH report that they are done, how long do its steps take, and what does its ID register read?"
impact: medium
impact_note: "a driver that waits for a report that never comes, or meets one it does not expect, stops at the first SCSI command"
filed_from: "[MESH specification](../../crates/top-mesh/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5059 — MESH: reports, times and identity

- **Question** — (a) Do the commands for parity and reselection, and the one that empties the FIFO, set the "command done" bit? (b) Does command 0 end the running command or count as an error? (c) How long do a selection and a byte take? (d) What does the ID register read on the separate chip? (e) Does the controller report a bus reset that the program itself asserts? (f) Does a data transfer that is done keep ACK until the next command? (g) Does the reset command clear the interrupt mask?
- **Why it matters** — The driver in the ROM polls or waits for the bits of the interrupt register between the steps of a command.
- **What the references say** — No data sheet is public. The Linux driver (v6.6, `drivers/scsi/mesh.c`), which ran on the hardware, writes "enable reselection" and "disable reselection" one after the other and takes any interrupt after that for a reselection, so these do not report (reference, by inference). It writes command 0 to end a transfer and then clears the interrupts, which fits both answers to (b). MAME `43299ee9` reports all of (a) as done, counts command 0 as an error, and keeps ACK in (f). `DingusPPC` `82aa59be` reports the two commands for reselection and does nothing for command 0. Both read `0xE2` for (d). None states a source for a time other than the 3.6 µs of an arbitration.
- **How it could be settled** — The SCSI driver in the ROM, or a run of a small program on a machine with the chip.
- **Current implementation choice** — `crates/top-mesh`: (a) no report; (b) it ends the command without a report; (c) 2 µs and 200 ns; (d) `0xE2`, given by the owner; (e) no; (f) yes; (g) yes, as in both emulators. The Linux driver writes the mask again after each reset.
