---
system: pcfx
component: "Instruction fetch bursts and cache-off timing"
question: "How many words are fetched, and on which bus clocks, for a cache miss or uncached instruction in each memory region and width?"
impact: high
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1701 — Instruction fetch bursts and cache-off timing

- System — `pcfx`
- Impact — high
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

How many words are fetched, and on which bus clocks, for a cache miss or uncached instruction in each memory region and width?

## Why it matters

Boot, handler and self-modifying code can observe both fetch traffic and retained sub-blocks.

## What the references say

NEC Architecture §7 specifies tags and sub-block validity (official). Mednafen fills one word on demand (single-source); DIAG12 K16 found a shared refill cost, and later FE_game hwtest5 page 1 and hwtest6 page 5 observed warmed bursts after cold RAM targets (hw-measured). The 11-clock first arrival and uncached queue rules are fitted.

## How it could be settled

Dump tag and data RAM after each cold target while logging memory strobes. Sweep both halfword alignments, boundary crossings, ROM, RAM and external holds.

## Current implementation choice

Use the reference demand-fill, separate validity, branch alignment and uncached halfword timing in §§4–5.
