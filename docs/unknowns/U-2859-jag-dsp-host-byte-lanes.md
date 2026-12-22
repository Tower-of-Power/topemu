---
system: jaguar
component: "Jerry DSP host byte writes"
question: "How do individual byte lanes affect the DSP host halfword latch and SRAM or control word?"
impact: low
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2859 — Jerry DSP host byte writes

- System — `jaguar`
- Impact — low — software changing an individual byte of DSP RAM or control
- Source keys and contract — `crates/top-jerry/src/lib.rs`, notes 1–3

## Question

How do byte writes modify the DSP's 16-bit host latch and the SRAM or
control word it feeds?

## What the references say

The Technical Reference Manual rev. 8, p. 100, describes the two
16-bit transfers of a long access. The RISC spec defines which half
latches and which commits. Neither specifies a byte-write sequence.

## How it could be settled

Write a unique long sentinel through the 68000, then write each byte
lane in isolation and read back the word through the DSP. Repeat on a
control register and with both BIG_IO settings.

## Current implementation choice

Apply full 16-bit host writes through the DSP's halfword latch. Ignore
partial writes to the DSP control and RAM windows.
