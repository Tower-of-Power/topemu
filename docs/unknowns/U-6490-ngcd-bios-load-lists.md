---
system: ngcd
component: BIOS load attribution
question: "Which load list variants and per-file boundaries can be verified across retail CD firmware?"
impact: low
impact_note: "Diagnostic labels for RAM installations"
filed_from: "[RE-NG-15](../../crates/top-session/src/ngcd/capture/loader.rs) (#4947)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6490 — Neo Geo CD file lists

## Question

Do all retail BIOS revisions accept the same A0 records at $C00552 and
$C00564? What observable event identifies the current file in a batch?

## Why it matters

Several files can share a destination. Naming a whole batch after the first
entry could misidentify every later generation.

## What the references say

The [vector catalogue](../../crates/top-probe/src/neogeo/names.rs) gives
both addresses and flags the second name as tentative (single-source).
[OpenNCD-BIOS, src/bios.s:1060–1123](https://github.com/Imaha486/OpenNCD-BIOS/blob/2d8e8e8db23a6e69705ebae461b07c20186f9ff6/src/bios.s#L1060-L1123)
describes the same list for both calls, with a terminated name, bank and
even-aligned long offset (single-source replacement firmware). This does
not establish a retail per-file progress signal.

## How it could be settled

Run an authored disc on each board with odd and even name lengths, distinct
single-file and two-file requests and a repeated destination. Correlate
the instruction starts, decoder and DMA strobes and final destination
hashes with the requested records, identifying firmware by hash.

## Current implementation choice

Show the original name only for a complete singleton in program RAM at a
witnessed call. Leave ambiguous requests unlabeled. A 68000 exception or
any 68000 `Accept` event (including an interrupt or reset) clears the
active request for subsequent writes. Each qualifying write committed
before the interruption keeps its filename in its overlay receipt.
