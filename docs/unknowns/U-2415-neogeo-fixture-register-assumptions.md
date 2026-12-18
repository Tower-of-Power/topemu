<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2415 — Register and port assumptions of the synthetic Neo Geo cartridge

- System — `neogeo`
- Impact — low
- Source keys and contract — synthetic cartridge (`testroms/neogeo/`), I-NG-TOOL0 #827, M-NG epic

## Question

Do the fixture's programs run as written on a Neo Geo cartridge system? The
open points are the 68000 register addresses (watchdog at `$300001`, sound
command and reply at `$320000`, LSPC address, data and modulo at
`$3c0000`..`$3c0004`, palette RAM at `$400000`), the Z80 port numbers (command
in at `0x00`, YM2610 address and data at `0x06` and `0x07`, NMI enable at
`0x08`, reply out at `0x0c`), the `NEO-GEO` header at `$100` with the entry
jumps at `$122`..`$134`, and the seven YM2610 ADPCM-A register writes the second
sound command writes.

## Why it matters

Later cuts (I-NG-SYS, I-NG-ORACLE0, I-NG-PREP1) boot this cartridge and read
its mailbox. A wrong assumption turns a correct core into a failing test, or a
wrong core into a passing one.

## What the references say

The addresses and ports come from community developer documentation written
from memory of the public wiki pages. No page was re-read for this entry and
no emulator or hardware ran the cartridge. Confidence: community
documentation, unqualified.

## Oracle result (I-NG-ORACLE0, 2026-12-17)

MAME 0.289 loads the cartridge and the six regions equal the fixture byte for
byte, but neither the MVS nor the AES BIOS starts the program, so no register,
port or header assumption above was exercised. What the BIOS requires of the
header is [U-2449](U-2449-neogeo-bios-cartridge-acceptance.md). This entry stays
open until a fixture header makes the oracle reach the mailbox.

## Oracle result 2 (I-NG-ORACLE1, 2026-12-18)

With the BIOS requirements of [U-2449](U-2449-neogeo-bios-cartridge-acceptance.md) met in a private scratch copy of the fixture (not committed), the cartridge program ran to the end on both boards. The mailbox reached status 1 at stage 4, the work RAM readback and the P word sum passed, and the Z80 answered both commands with `$5B` and `$58`. That qualifies, on MAME 0.289 only, the watchdog write at `$300001`, the sound command and reply port at `$320000`, the Z80 command, NMI and reply path (the YM2610 register writes of command 2 were not read back), and the entry at `$122`. The palette (`$400000`) and LSPC (`$3C0000`..`$3C0004`) writes of stage 3 are not read back by the fixture, so they stay unqualified until a VRAM or frame capture. The entry stays open until the committed fixture, not a scratch copy, reaches the mailbox.

## How it could be settled

S-NG-SYS and S-NG-AV settle each register in their module headers. Running the
cartridge on the oracle chosen by I-NG-ORACLE0 (MAME-for-ai) with a CPU trace
confirms the mailbox reaches status 1, stage 4. Failures narrow to a stage.

## Current implementation choice

The fixture keeps every interrupt masked, uses only these registers, and
reports the first failed stage in the mailbox. The packing format and the
build do not depend on the answer.
