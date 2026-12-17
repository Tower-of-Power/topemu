<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2426 — Link cabinet-number encoding (MVS DIP switches 4 and 5)

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `crates/top-core/src/neogeo/mvs.rs` quirk 23, issue #974, M-NG plan

## Question

Which setting of hard DIP switches 4 and 5 (bits 3 and 4 of `300001`) is cabinet 2 and which is cabinet 3 in the link-play modes of Riding Hero, League Bowling and Thrash Rally?

## Why it matters

A two-cabinet link needs distinct numbers. A swapped order only changes which switch positions the user is told to set, but a wrong order would also break any saved configuration or movie that names a cabinet number.

## What the references say

- MAME's multi-play note lists switches 4, 5 and 6 per cabinet: cabinet 1 off/off/on, cabinet 2 off/on/on, cabinet 3 on/off/on, cabinet 4 on/on/on (`mame@7713cf71:src/mame/snk/neogeo.cpp:2942-2947`).
- MAME's own DIP port (switch 4 is bit 3 and switch 5 is bit 4, the lowest location first) gives the opposite order for the middle two: value `10` is cabinet 2 and value `08` is cabinet 3, with a clear bit meaning the switch is on (`mame@7713cf71:src/mame/snk/neogeo.cpp:1824-1828`). The note and the port disagree on cabinets 2 and 3.
- FBNeo only says the machine ID is the inverted bits 3 and 4, without a numbering order (`FBNeo@c6e0c699:src/burn/drv/neogeo/d_neogeo.cpp:2764`). Geolith calls bits 3 and 4 the communication ID code (`Geolith@b165a0df:src/geo_m68k.c:816-817`).

## How it could be settled

The cabinet number the game reports on screen for each switch setting, read from a trace of the game's reads of the DIP byte and its use of the value; or a cabinet manual.

## Current implementation choice

Cabinet 1 (both switches off) and cabinet 4 (both on) are used as stated by both MAME sources. Cabinets 2 and 3 follow MAME's input port; the spec records the disagreement and no behaviour depends on it until two cabinets are linked.
