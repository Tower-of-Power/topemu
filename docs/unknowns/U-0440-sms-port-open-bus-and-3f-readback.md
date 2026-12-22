---
system: sms
component: "Open bus"
question: "Which byte does an unclaimed SMS1 I/O read supply for immediate, register-indirect and block input instructions?"
impact: medium
impact_note: port probes
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0440 — Unclaimed port reads and $3F readback

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which byte does an unclaimed SMS1 I/O read supply for immediate, register-indirect and block input instructions? Do low odd ports expose the control latch on any export ASIC?

## Why it matters

Software can distinguish a pulled-up bus, a previous fetch and an echoed control byte.

## What the references say

MacDonald reports the instruction's last byte on the tested SMS1 immediate read and $FF on SMS2. His separate interrupt-acknowledge observation is a different bus cycle. [Hardware notes §3–4](https://www.smspower.org/uploads/Development/smstech-20021112.txt) (hw-measured for tested form). ares returns the control latch on low odd ports of an export CRT SMS with controller I/O enabled. `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:99-116` (single-source).

## How it could be settled

Vary the previous bus byte, instruction form, control latch and I/O enable independently on 315-5216 and 315-5237. Record the value with the board and bus cycle.

## Current implementation choice

PROFILES1 seeds the export SMS1 latch with $FF and updates it on every opcode fetch and memory read, including operands. Unclaimed port reads and disabled pad reads return this byte. Writes and I/O reads preserve it. For indirect and block input this is a project extrapolation from the immediate-form observation. Other PROFILES1 boards use $FF on unclaimed port reads. The FM-absent disagreement at $F2 is also tracked in [U-0449].

[U-0449]: U-0449-sms-fm-unit-f2-readback-and-mute-routing.md
