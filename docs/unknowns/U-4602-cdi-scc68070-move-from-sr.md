---
system: cdi
component: "SCC68070 instruction set"
question: "Is `MOVE` from SR privileged on the SCC68070, as on the MC68010, or unprivileged, as on the MC68000?"
impact: low
impact_note: "user-mode code that reads SR"
filed_from: "[SCC68070 overview](../../crates/top-scc68070/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4602 — Privilege of MOVE from SR

## Question

Is `MOVE` from SR privileged on the SCC68070, as on the MC68010, or unprivileged, as on the
MC68000?

## Why it matters

A user-mode program that reads SR either works or takes a privilege violation. Software written
for the MC68000 does it freely.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Table 22 lists `MOVE` from
SR as an ordinary instruction with its time and no privilege note; the chip claims MC68000
object code compatibility (official, by omission). The frame format follows the MC68010, where
the instruction is privileged, which is why the question is open.

## Current behaviour

Not modelled here. The machine's processor is `top-m68000`, where the instruction is
unprivileged, as the datasheet implies.

## How to resolve

Run the instruction in user mode on a real player; or the reference emulator's behaviour.
