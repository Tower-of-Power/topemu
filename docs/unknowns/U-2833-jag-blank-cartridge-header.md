---
system: jag
component: "Cartridge without its boot header"
question: "Which cartridges, distributed without their first 8 KiB, had a header that asks for a bus other than 32 bits or an entry other than `$802000`?"
impact: low
impact_note: "single titles that start with garbage or on the wrong bus"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2833 — Cartridge header fields that a headerless image has lost

- System — `jag`
- Impact — low
- Source keys and contract — [hand-over specification](../specs/jag/cartridge-handoff.md), [open boot ROM](../../firmware/jag-open/README.md), #4457

## Question

An image without its first 8 KiB has lost the ROM configuration word, the entry address and the flags. Which cartridges had values there other than a 32-bit bus and `$802000`?

## Why it matters

Such a cartridge is read at the wrong width or entered at the wrong address, and shows nothing.

## What the references say

Atari requires every program to start at `$802000` and asks for `$FF` in the whole header area of an unencrypted test cartridge (official, *Technical Reference Manual* V10, p. 32). Both Stubulator ROMs have a path that writes `$1865` to `MEMCON1`, 32 bits at the slowest speed, and jumps to `$802000` without reading the header (read in both images). The class of file is known only from Virtual Jaguar and a survey of file sizes ([media identification](../../crates/top-cart/src/jaguar.rs), note 2). No list of the lost fields per cartridge exists.

## How it could be settled

List the longs at `$400` and `$404` over a library of whole images, by hash.

## Current implementation choice

With a header that is `$FF` throughout, the open boot ROM uses the 32-bit bus at the slowest speed, the entry `$802000` and flags 0. The rule has no per-game exception. An image that lost another width reads wrong from its first instruction, and the whole image is the way out.
