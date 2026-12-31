---
system: arcade
component: "X76F100 contents of NAOMI cartridges"
question: "What does the X76F100 of each NAOMI cartridge hold, and which programs check it?"
impact: medium
impact_note: "A cartridge that the firmware or the game refuses with a generic image"
filed_from: "[NAOMI hardware research](../research/naomi/README.md) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5847 — Contents of the NAOMI cartridge serial memory

## Question

Mask ROM boards have an `X76F100` serial memory with the identity of the
cartridge. The image in the arcade sets is generic. It is not a dump of the
cartridge that a set describes.

1. What do the real parts hold: passwords, a game code, a serial number?
2. Does the firmware check the contents, or only that a part answers?
3. Which games check them, and when?

## Why it matters

If a program compares the contents with its own data, the generic image gives a
different result from the real cartridge. A failure would look like an error of
the serial protocol or of the ROM decode.

## What the references say

`single-source`: in MAME, at the revision of the
[pinned references](../research/naomi/README.md#references), the image is a file
of the motherboard firmware set that all boards of this type share
(`src/mame/sega/naomi.cpp:3788–3789`). Its comment says that the same default
works for all games. That says nothing about the contents of a real part.

## How it could be settled

Read the part of an original cartridge with its passwords, or capture the lines
of the part while the firmware and the game start. Compare each command, each
password and each byte with the generic image.

## Current implementation choice

The recipe names the generic file by its hash, and the user supplies it. A set
with this part and without the file is refused by name. Nothing changes the
image, no default contents are in the source, and no program is changed to skip
a check. A write by the program goes to the save of the cartridge.
