---
system: saturn
component: "CD block drive model"
question: "How long do seeks, the first sector after a play command and each CD block command take?"
impact: high
impact_note: "streaming video and audio, loading loops with timeouts"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4860 — CD block seek and command timing

- **Question** — What is the seek time as a function of the distance in frame addresses, the delay between a play command and the first sector, the time from the last command word to the command-ready flag for each command, and the behaviour when a command arrives while another runs?
- **Why it matters** — Streaming code sizes its buffers and its polling to the real drive. Too fast or too slow a model stalls or overruns it.
- **What the references say** — The CD Communication Interface manual defines the commands, the status codes and the flags and gives no timing (official for the interface, unknown for timing). The firmware of the block is not documented.
- **How it could be settled** — Plan ticket R-10: the reference emulator's timing model; later, measurements on a console with a program that timestamps each flag against the SH-2 timers, or the low-level block.
- **Current implementation choice** — The crate has the registers, the command codes and the selector state and runs no command yet (plan tickets CDB-02, CDB-05).
