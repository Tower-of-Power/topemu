---
system: n64
component: RSP
question: "Is the signal processor halted after power-up and after a reset, and what does SP_STATUS read then?"
impact: low
impact_note: "the boot code writes the status before it uses the core"
filed_from: "[RSP specification](../../crates/top-rsp/src/lib.rs) (ticket R-SPEC-RSP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5123 — RSP state after power-up

## What is known

The N64brew wiki page *Reality Signal Processor/Interface* (read 2026-12-24,
community documentation) lists zero for every bit of `SP_STATUS` after
power-up, the halted bit included. Zero there would mean that the core runs
from an instruction memory with undefined contents. ares starts with the bit
set.

## Current code path

`Sp::default` in `crates/top-rsp/src/sp.rs` starts halted, all other bits
clear.

## How to settle

A read of `SP_STATUS` on the console before any write to it, which needs code
that runs in place of the PIF boot ROM.
