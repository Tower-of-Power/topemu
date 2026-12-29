---
system: arcade
component: "CoJag IDE hard drive identity and commands"
question: "Which ATA commands, IDENTIFY DEVICE words, CHS/LBA modes, and sector transfer latencies do CoJag GUTS and games require?"
impact: medium
impact_note: "top-ata command set and CHD GDDD/GDID admission"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6145 — CoJag IDE drive IDENTIFY DEVICE parameters and ATA command subset

## Question

Which ATA-1/ATA-2 commands (single-sector vs `READ MULTIPLE`, CHS vs LBA28, `SET FEATURES`, `INITIALIZE DEVICE PARAMETERS`, `WRITE SECTORS`), `IDENTIFY DEVICE` fields (model/serial/firmware strings, capabilities, multiple-sector count), and seek/rotational/DRQ timings do CoJag GUTS self-tests and games depend on?

## Why it matters

`top-ata` must serve both the host CPU (during GUTS boot and self-test) and the TOM GPU (during active gameplay streaming) from CHD `GDDD`/`GDID` metadata without relying on MAME's hardcoded drive quirks or breaking drive-identity checks.

## What the references say

M1 191 (`single-source (MAME)`) documents an original Quantum Fireball 1080AT drive (`C/H/S = 2112 / 16 / 63`) on `A053538`. M1 1667 mounts MAME's generic `IDE_HARDDISK` slot with CHD images (`area51`, `area51t`, `maxforce`, `area51mx`, `vcircle`). Whether any set inspects vendor strings or `GDID` beyond geometry—especially in relation to `U-6140`—is undocumented in M1.

## How it could be settled

Log every ATA command, register write, and `IDENTIFY DEVICE` word read by GUTS and each CoJag game during POST, self-test, and gameplay, and verify CHD `GDDD`/`GDID` metadata headers across the five HDD sets.

## Current implementation choice

No driver yet. Plan R1 implements core ATA-1/ATA-2 PIO commands (`IDENTIFY`, `READ/WRITE SECTORS`, `READ/WRITE MULTIPLE`, `SET MULTIPLE`, `SET FEATURES`, `INIT DRIVE PARAMS`, `RECALIBRATE`, `SEEK`, `DIAGNOSTIC`) populated from CHD `GDDD` and optional `GDID`.
