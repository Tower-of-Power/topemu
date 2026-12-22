---
system: gb
component: "Barcode Boy discovery and power"
question: "How does the reader respond to malformed discovery, reset, interrupted connections and later adapters?"
impact: medium
impact_note: "Discovery gates games that require the scanner"
filed_from: "[Barcode Boy](../../crates/top-core/src/gb/barcode.rs) and [Pocket Sonar](../../crates/top-core/src/gb/cart/sonar.rs) specs (issue #821)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2019 — Barcode Boy discovery errors, idle levels and power

- System — `gb`
- Impact — medium
- Source keys and contract — [Barcode Boy spec §1, §2 and §7](../../crates/top-core/src/gb/barcode.rs), #821

## Question

What does the reader drive during malformed discovery, how does it resynchronise, and what changes when the scanner remains powered through a console reset or connects through a later-model adapter?

## Why it matters

The discovery exchange gates entry to mandatory Barcode Boy titles. An incorrect idle level or restart rule can leave a game stuck at the power-on prompt.

## What the references say

Baxter reports a normal `$FF $FF $10 $07` reply, `$00` bytes when connected but switched off, and an occasional `$90 $07` tail without a known cause. Games ignoring the first two reply bytes say little about what the reader validates. GBE+ accepts any first two request bytes and substitutes `$00` for unexpected third/fourth requests at byte completion. The reported failure with MGB-010 and the reported MGB-004 route differ in pin-1 continuity. The unplugged Game Boy input normally reads high. [Baxter, technical notes `4db249fe`, lines 39–84 and 113–116](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Barcode_Boy.txt#L39-L116), [GBE+ `4db249fe`, `sio.cpp:1717–1782`](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/dmg/sio.cpp#L1717-L1782), [Pan Docs `728441ad`, disconnects](https://github.com/gbdev/pandocs/blob/728441ad545534989550d3f6c39782af43800b3b/src/Serial_Data_Transfer_%28Link_Cable%29.md#L88-L95).

## How it could be settled

Alter each request byte in turn and capture both directions, including isolated requests after the second ETX and long gaps within discovery. Compare scanner power cycling, console-only reset, and cable removal during discovery and data. Repeat with the original cable on DMG-01 and through MGB-004 on later models.

## Current implementation choice

Stage 1 specifies position-based simultaneous replies, restart on a bad tail request, ordinary serial idle when detached and rediscovery after reset or a completed scan. No coded intermittent error is assigned.
