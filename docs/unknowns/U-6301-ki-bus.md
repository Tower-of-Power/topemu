---
system: arcade
component: "Killer Instinct SysAD waits and lane decode"
question: "How does the glue logic arbitrate SRAM, DRAM, U98 and scanout, and which byte enables and aliases reach each peripheral?"
impact: high
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6301 — SysAD waits and lane decode

## Question

How does the glue logic arbitrate SRAM, DRAM, U98 and scanout, and which byte enables
and aliases reach each peripheral?

## Why it matters

A wrong wide read can consume two disk words. A wrong SRAM grant changes code
visibility and tearing.

## What the references say

R pp. 6–9,11 (official) describes 64-bit transactions, buffering and handshakes. K
17–22,392–413,505–538 and M mips3.h:797–802 (single-source) describe a 32-bit view
with a boot delay. They do not measure grant or return edges.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Capture SysCmd, ready, valid and memory strobes during isolated reads, dirty fills,
polling and video fetch. Exercise each lane and +4 aliases with synthetic data.
Repeat in blanking and during active lines.

## Current implementation choice

No driver yet. Represent requests and responses separately. Use K's word map for
comparison, log uncovered widths and leave cycle qualification open. Do not copy the
fixed boot delay.
