---
system: neogeo
component: "Watchdog scope on AES and across reset"
question: "Does the AES have a watchdog, what exactly is the timeout (3,244,030 or 3,244,032 clocks), when does the counter start after power-on, and which state does the..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2407 — Watchdog scope on AES and across reset

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Does the AES have a watchdog, what exactly is the timeout (3,244,030 or 3,244,032 clocks), when does the counter start after power-on, and which state does the watchdog reset keep (work RAM, battery RAM, cartridge protection state, the Z80 and sound chip)?

## Why it matters

Several games rely on the watchdog as a protection and continue into a failed-check path if it never fires; a reset that clears RAM would erase their save-state evidence.

## What the references say

MAME maps the watchdog only for arcade boards (`mame@7713cf71:src/mame/snk/neogeo.cpp:1722-1740,1995`) and states the 3,244,030 figure from a community measurement (`mame@7713cf71:src/mame/snk/neogeo.cpp:500-515`). Geolith runs it for every cartridge board and counts the same figure; its reset keeps work RAM and battery RAM (`Geolith@b165a0df:src/geo.c:482-497,733-756`). FBNeo runs it for every cartridge board with eight fields, 3,244,032 clocks (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:93,4944-4953`).

## How it could be settled

A test ROM that stops kicking and counts frames until the reset on an AES and on an MVS; a ROM that stores a marker in work RAM before the timeout and checks it after.

## Current implementation choice

Active on both boards (two of three references), 3,244,030 clocks, counter starting at power-on, RAM and battery RAM kept, level-3 request not re-raised.
