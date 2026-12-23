---
system: a8
component: "Printer response timing"
question: "How fast does a printer answer, and does it NAK unknown commands?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3330 — Printer response timing and unsupported commands

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — How long does a printer take to answer a command and to finish a line, and does it NAK a command it does not know?

**Why it matters** — A printer driver with its own timeouts, or a bus scan, can tell the difference.

**What the references say** — References are numbered in the SIO specification. The generic printer of Altirra 4.40 answers with no delay, completes a write without waiting for any mechanism and ignores other commands (single-source, `printer.cpp:253-292`). The Hardware Reference Manual says real printers print before sending Complete (chapter 9).

**How it could be settled** — Capture COMMAND and DATA IN on a real 820, 1025 and 1029.

**Current implementation choice** — The reference behaviour: ACK at the end of the command frame, Complete 450 cycles after the previous slot, silence for other commands. The captured line is handed to the host when its data frame passes the checksum, before the data `ACK`.
