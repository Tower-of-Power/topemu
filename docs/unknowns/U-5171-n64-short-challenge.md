---
system: n64
component: PIF
question: "What does the lockout chip answer when a program asks for a challenge with fewer than 15 bytes in one of the two counts?"
impact: low
impact_note: "only software that sets the counts wrongly; no known program does"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5171 — Challenges of fewer than 15 bytes

## What is known

The PIF takes the number of challenge bytes to send from the lower half of byte `0x2E` of its RAM, and the number to receive from byte `0x2F` (disassembly of the PIF firmware, `cicChallengeTransfer`; `doc-verified`). Both counts end at zero. The lockout chip always takes 15 bytes and then sends 15 (N64brew wiki, *CIC-NUS*). With other counts the two chips no longer agree on whose turn it is. The PIF then probably finds an error in the exchange that follows and stops the processor (`derived`), but no source says so, nor what the program reads before that.

## Current code path

`Pif::challenge` in `crates/top-n64/src/pif.rs` always sends 15 bytes and stores as many bytes of the answer as the second count says.

## How to settle

A test program on a console that sets each count to 14 and to 0.
