---
system: cdi
component: "MCD212 undefined inputs"
question: "What does the MCD212 do with inputs the datasheet forbids or leaves out: run length 1, reserved register codes, a register loaded by the channel that does not own it, unused transparency and matte codes, mattes out of horizontal order, misaligned ICA jumps, STOP inside the DCA?"
impact: low
impact_note: "malformed pictures and control programs; no known title depends on them yet"
filed_from: "[MCD212 control program](../../crates/top-mcd212/src/program.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4624 — Behaviour on forbidden, reserved and out-of-order inputs

## Question

What does the MCD212 do with inputs the datasheet forbids or leaves out: run length 1, reserved
register codes, a register loaded by the channel that does not own it, unused transparency and
matte codes, mattes out of horizontal order, misaligned ICA jumps, STOP inside the DCA?

## Why it matters

Correct discs avoid these, but a decoder must still do something deterministic, and a title that
relies on one by accident would show a difference.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995: run length 1 is
forbidden (§6.2); codes `C5`, `C8`, `CC` and `DD`–`FF` are reserved (§5.4.4); each register
lists its loading channel; transparency codes 7 and F are unused (§8); matte positions must
ascend (§8); ICA jump targets must be 8-byte aligned (§5.4); the DCA table repeats the ICA
wording for STOP. None of these says what happens otherwise (official text, no behaviour).

## Current behaviour

Reserved codes and loads from the non-owning channel are ignored (`Mcd212::write_register`).
`coding::RunLength::Forbidden`, `coding::Transparency::from_code` and
`program::MatteOp::from_code` return an explicit marker or `None` so that the renderer must
choose and cite this unknown. STOP in the DCA is read as a stop for the line.

## How to resolve

Synthetic pictures and control programs run on a real player; otherwise the reference emulator's
behaviour, case by case.
