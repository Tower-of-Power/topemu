# U-1302 — TLCS-900/H repeat restart

## Question

Which accesses and saved PC occur around an interrupted or zero-count repeat?

## Why it matters

An extra I/O read can acknowledge a device. Restarting at the wrong PC can skip or duplicate a transfer.

## What the references say

Official CPU900H pp.94,97 require transfer polls. Pages 64,66 omit a compare poll rule. ares [8] raises the possibility of a duplicate read but omits it. Mednafen [11] and ares finish loops in one dispatch. MAME [10] and RACE [12] rewind the PC between elements.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Trace a read-counting source with BC=0,1,2. Force an IRQ on each element of LDIR and CPIR. Record stacked PC, BC, V and address sequence. Add a bounded XBC-alias case with a guaranteed early match.

## Current implementation choice

CPU2 (#329). Poll once per completed element, restart at the opcode on continuation, omit an extra read. Follow §5 pointer order and allow BC to alias the address register.
