---
system: tdo
component: "FMV cartridge, Woody bridge"
question: "What does each FMVCNTL bit do, and when does the bridge raise and drop its four DMA request lines?"
impact: medium
impact_note: "transfer pacing, reset and flush behaviour"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3743 — Control bits and DMA requests of the FMV cartridge

## Question

What are the exact effects and power-on defaults of the `FMVCNTL` bits known only by name (`C13`,
`SBOF`, `GPIO`, `NAD`, `REX`, `SIZE`), what is the reset polarity of the three reset bits, what do
reads of `FMVCNTL_S`/`FMVCNTL_C` return across all bits (including `GPIO` pin inputs), does
`UNC_SYSBITS` discard nonzero writes, how does `FMVSTAT` bit 0 behave when masked or written with 0,
does `FMVCNTL` bit 0 gate CL450 interrupts, and at which FIFO levels do `UNCREQW`, `UNCREQR`,
`EXTREQW` and `EXTREQR` change?

## Why it matters

Request levels decide the burst size on the console bus and what is lost or kept when software stops
a transfer.

## What the references say

- Survey §8 (`official (vendor source)`): bit positions and names.
- Portfolio OS (`trapexit/portfolio_os` at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`,
  `src/drivers/fmv/Woody.c:12-14,139-157,214,292-293`, `FMVDriver.c:262`, `CL450.c:986`,
  `FMVVideoDriver.c:552-623,666-668`, `src/app/oper/ramdevice.c:260`, `official (vendor source)`):
  `SBOF` (bit 20) is set after reset and cleared during init; Portfolio reads `GPIO1` from both
  `FMVCNTL_S` and `FMVCNTL_C` (pin-level input on hardware), writes 0 to `UNC_SYSBITS` during boot,
  enables/checks/clears Woody's vertical sync interrupt via `FMVCNTL` bit 0 and `FMVSTAT` bit 0, and
  services CL450 video interrupts on `INT_PD` without setting `FMVCNTL` bit 0.
- FZ-1 Technical Guide p. 4-12 (`official`): request and acknowledge pairs, active high.
- CL450 manual §8.3.1 (`official`): the chip asks for data while its 16-word FIFO has room.
- U-1077 asks for the same thresholds as part of the survey.

## How it could be settled

Logic capture of the connector during a transfer, and hardware register probes covering reset
defaults, `FMVCNTL_S`/`C` readback with `GPIO` inputs, `UNC_SYSBITS` nonzero writes, and `FMVSTAT`
bit 0 / `FMVCNTL` bit 0 interaction with CL450 interrupts.

## Current implementation choice

The standalone Woody bridge (`crates/top-tdo/src/fmv/bridge.rs`) takes the initial `FMVCNTL` value
from the caller, latches written bits via set/clear without hardware side effects, returns the
latched word on both `FMVCNTL_S` and `FMVCNTL_C`, discards writes to `UNC_SYSBITS` (always reading
0), latches `FMVSTAT` bit 0 while masked with write-1-to-clear, and combines enabled vertical sync
with the CL450 pin on `interrupt_asserted`. No machine connects the bridge yet, so the console
window still behaves as an empty slot.
