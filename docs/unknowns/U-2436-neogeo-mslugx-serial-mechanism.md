---
system: neogeo
component: "Metal Slug X serial protection mechanism"
question: "How does the Metal Slug X PROG board compute the answer that all references serve by reading 68000 work RAM, and what do byte reads and a reset do?"
impact: medium
impact_note: "Metal Slug X; MAME plus a registered hack"
filed_from: "[Neo Geo protection spec](../../crates/top-cart/src/neogeo/protection.rs) (issue #843) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2436 — Metal Slug X serial protection mechanism

- System — `neogeo`
- Impact — medium
- Source keys and contract — protection.rs quirks 44-47; S-NG-PROT #843, M-NG epic

## Question

How does the Metal Slug X PROG board compute the answer for the command that all three references serve by reading 68000 work RAM at `$10F00A`, what do byte reads and reads in other states return, and what does a reset clear?

## Why it matters

A cartridge chip cannot see work RAM, so the shared shortcut is a hack and must be registered. A model of the real mechanism would remove the hack and could change behaviour in states the game reaches rarely.

## What the references say

MAME, `FBNeo` and Geolith return the same bits from the stream at `$0DEDD2`, and all three read work RAM for the `$0FFF` command. `FBNeo` decodes only `$2FFFE8` and keeps the command at `$2FFFEA`.

## How it could be settled

A logic analyser trace of the PROG board, or a program read of the EPM7128 if its security bit is clear. Short of that, a test ROM that issues the commands on a real cartridge.

## Current implementation choice

MAME, with the work-RAM read registered as a hack in `docs/process/HACKS.md` by I-NG-PROT1.
