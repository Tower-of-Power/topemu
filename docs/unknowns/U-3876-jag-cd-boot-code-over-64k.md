---
system: jag
component: "Jaguar CD boot"
question: "What does the CD ROM load when the boot track states a length above 64 KB?"
impact: medium
impact_note: "at least one disc has a longer boot executable"
filed_from: "[Jaguar CD boot specification](../specs/jag/cd-boot.md) (issue #791)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3876 — CD boot code longer than 64 KB

## Question

What does the CD ROM load when the boot track states a length above 64 KB?

## Why it matters

A loader that stops at 64 KB leaves such a title incomplete. One that loads everything may overwrite memory
that the stock ROM leaves alone.

## What the references say

Atari's CD manual says that the boot ROM loads at most 64 KB and that the rest is the title's job (official,
*Jaguar CD-ROM*, p. 7). Virtual Jaguar's source describes a disc whose boot executable is `$65290` bytes,
loaded at `$4400` (single-source, `src/cd/jagcd_bios.c:157-166`), but that emulator loads the code itself and does
not show what the ROM would do.

## How it could be settled

On a stock boot of that disc, identified by hash, watch the writes above the load address until the
title's first instruction. Or use a synthetic disc with a stated length of 65 KB on the developer CD ROM.

## Current implementation choice

None. The stock CD ROM decides.
