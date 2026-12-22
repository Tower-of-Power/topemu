---
system: gb
component: "Barcode Boy reader clock"
question: "What is the reader's clock period and how do byte gaps, rearm and abort interact?"
impact: high
impact_note: "Reception depends on SC.7 and interrupt timing"
filed_from: "[Barcode Boy](../../crates/top-core/src/gb/barcode.rs) and [Pocket Sonar](../../crates/top-core/src/gb/cart/sonar.rs) specs (issue #821)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2018 — Barcode Boy reader clock and byte spacing

- System — `gb`
- Impact — high
- Source keys and contract — [Barcode Boy spec §1 and §4](../../crates/top-core/src/gb/barcode.rs), #821

## Question

What are the reader-driven clock period, duty cycle, swipe-to-first-edge latency, byte and frame gaps, and responses to a late, missing or aborted external arm?

## Why it matters

Clock timing determines which bits reach SB while SC.7 is set, and whether a game can rearm between interrupts. A title can lose a byte when the clock is faster than its ISR.

## What the references say

Baxter's DMG capture establishes the scanner as the clock source during card delivery (hw-measured), with no published waveform. GBE+ uses the nominal monochrome console period, gates progress on SC.7 and fills SB at byte completion (single-source emulator behaviour). Pan Docs permits irregular external edges. [Baxter, Barcode Boy](https://shonumi.github.io/articles/art7.html), [GBE+ `4db249fe`, `core.cpp:483–554`](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/dmg/core.cpp#L483-L554), [Pan Docs `728441ad`, serial timing](https://github.com/gbdev/pandocs/blob/728441ad545534989550d3f6c39782af43800b3b/src/Serial_Data_Transfer_%28Link_Cable%29.md#L67-L86).

## How it could be settled

Capture SCK, SO and SI with a DMG-01 and the supplied cable through discovery and two scans. Compare bit intervals, starts of both frames, and guest rearm delays using a probe program that can defer or clear SC.7 during each byte. Try a brief return to internal clock between bytes.

## Current implementation choice

Stage 1 defines a provisional 2,048-GB-tick bit period and starts each byte after the guest arms external mode. The normal serial endpoint owns SB shifts and IF.3.
