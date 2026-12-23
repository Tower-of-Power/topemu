---
system: tdo
component: "Firmware handoff"
question: "Which `MCTL` refresh and bus bits and which `SLTIME` value does stock firmware leave at kernel entry?"
impact: medium
impact_note: "the disc system never sets them, so the open firmware must"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3817 — MADAM, CLIO and drive state at handoff

- System — `tdo`
- Impact — medium
- Source and contract — [3DO board specification](../../crates/top-machine-tdo/src/board.rs), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which `MCTL` refresh and bus bits and which `SLTIME` value does stock firmware leave at kernel entry?

## Why it matters

A running watchdog that nobody services resets the machine. A missing timer or bus setting changes speed or stops the CD driver.

## What the references say

§8.1 and §8.2 of the [boot specification](../specs/3do-open-firmware-boot.md) answer the rest (`official (vendor source)`): the kernel clears the abort bits, sets the timer slack, enables the fence and loads its bounds for each task. Interrupt enables are cleared, the watchdog is not running, and the drive is ready at double speed but set up again by the disc's driver. The archive has no cold-reset code. A search of the kernel, graphics folio and operator found no code that sets `SLTIME` in full or the `MCTL` refresh bits, so those values come from the ROM and are not recorded.

## How it could be settled

Record writes to `MCTL` and `SLTIME` with their PC on a stock boot, until kernel entry.

## Current implementation choice

Stock firmware decides.
