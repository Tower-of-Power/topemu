---
system: a7800
component: "XM 128 KiB RAM"
question: "What does XM RAM hold at power-on, and is any of it retained?"
impact: low
impact_note: "inspect the board for a backup cell."
filed_from: "[HSC and XM specification](../../crates/top-core/src/a7800/expansion.rs) (issue #594) on 2026-12-21"
---
# U-1852 — XM RAM power-on contents and retention

- System: `a7800`
- Component: XM 128 KiB RAM
- Impact: **low**

## Question

What does the 128 KiB hold at power-on, and is any of it retained by a battery or supercapacitor?

## Why it matters

Software that reads before writing would differ; retention would add a second durable store.

## What the references say

- A7800@4dbf85ea `a78_slot.cpp:524–529` allocates it zeroed and battery-loads only the 2 KiB region (`single-source`, medium).
- MAME@492ba87b `hash/a7800.xml:2909–2925` lists a volatile RAM area beside the NVRAM area.
- js7800@2c1b9146 `Xm.js:65–68` zeroes it on reset.

## How it could be settled

Inspect the board for a backup cell. Fill the RAM, power-cycle and read it back.

## Current implementation choice

Volatile, all zero at power-on.
