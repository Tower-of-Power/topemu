---
system: neogeo
component: "Z80 command, NMI and reply protocol and the BIOS handshake"
question: "Is the Z80 NMI a level (pending AND enabled) or a one-shot pulse at the 68000 write, what does the 68000 read at 320000 while a command is pending, and which commands..."
impact: high
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2405 — Z80 command, NMI and reply protocol and the BIOS handshake

- System — `neogeo`
- Impact — high
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Is the Z80 NMI a level (pending AND enabled) or a one-shot pulse at the 68000 write, what does the 68000 read at 320000 while a command is pending, and which commands and replies does the BIOS exchange with the Z80 after reset and at its self-test?

## Why it matters

The BIOS stalls at its sound check if the handshake is wrong, and games send sound commands from interrupt handlers where the NMI edge matters.

## What the references say

MAME combines "command pending" and "NMI enabled" with an AND gate: the NMI stays asserted until the Z80 reads or clears the command and fires when NMIs are enabled while a command is pending (`mame@7713cf71:src/mame/snk/neogeo.cpp:885-889,1002-1007,1929-1996`). Geolith pulses the NMI once at the write if NMIs are enabled at that instant (`Geolith@b165a0df:src/geo_z80.c:281-284`). FBNeo does the same, clears bit 7 of the reply while a command is pending, and keeps a status bit (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:1901-1909,2061-2074`). The command codes and reply codes of the BIOS handshake are not recorded by any pinned source and are not guessed.

## How it could be settled

A MAME-for-ai CPU trace on both CPUs from reset to the first game frame, with the Z80 ports and the 68000 reads of 320000 logged and diffed against the other two emulators; a test ROM that sends a command with NMIs disabled and enables them later.

## Current implementation choice

MAME's level-pending-and-enabled model for the NMI (plan D1, board reference); the reply is returned as written, with FBNeo's bit 7 masking recorded as a candidate test.
