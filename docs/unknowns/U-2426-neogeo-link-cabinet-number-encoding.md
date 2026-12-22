---
system: neogeo
component: "Link cabinet-number encoding"
question: "Which setting of hard DIP switches 4 and 5 is cabinet 2 and which is cabinet 3 in the link-play modes of Riding Hero, League Bowling and Thrash Rally? Encoding settled by game trace 2026-12-18 (#1064): identifier = switch 4 on + 2 × switch 5 on, MAME's input-port order; the printed cabinet number is not seen"
impact: low
impact_note: link play with two or more cabinets
filed_from: "link-cable section of the [Neo Geo MVS specification](../../crates/top-neogeo/src/mvs.rs) (issue #974) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2426 — Link cabinet-number encoding (MVS DIP switches 4 and 5)

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/mvs.rs` quirk 23, issue #974, M-NG plan

## Question

Which setting of hard DIP switches 4 and 5 (bits 3 and 4 of `300001`) is cabinet 2 and which is cabinet 3 in the link-play modes of Riding Hero, League Bowling and Thrash Rally?

**Trace answer, 2026-12-18 (#1064).** The encoding is settled by the game: Riding Hero reads the DIP byte, inverts it and sends bits 4 and 3 shifted down as a 2-bit cabinet identifier (`single-source (game trace)`, all four settings run under the MAME oracle). Switch 4 on and switch 5 off (bits 4,3 = 1,0) is identifier 1; switch 4 off and switch 5 on (bits 4,3 = 0,1) is identifier 2; both off is 0 and both on is 3. League Bowling's start-up routine computes the same value from its copy of the DIP byte (read from the routine, flow not reached). This is MAME's input-port order if the cabinet number is the identifier plus one, so MAME's prose note has cabinets 2 and 3 swapped. What stays open is only the printed cabinet number: no game screen showed one in a no-partner run, so "cabinet = identifier + 1" is an assumption, and Thrash Rally's handshake routine reads no DIP switch, so its identifier path was not traced.

## Why it matters

A two-cabinet link needs distinct numbers. A swapped order only changes which switch positions the user is told to set, but a wrong order would also break any saved configuration or movie that names a cabinet number.

## What the references say

- MAME's multi-play note lists switches 4, 5 and 6 per cabinet: cabinet 1 off/off/on, cabinet 2 off/on/on, cabinet 3 on/off/on, cabinet 4 on/on/on (`mame@7713cf71:src/mame/snk/neogeo.cpp:2942-2947`).
- MAME's own DIP port (switch 4 is bit 3 and switch 5 is bit 4, the lowest location first) gives the opposite order for the middle two: value `10` is cabinet 2 and value `08` is cabinet 3, with a clear bit meaning the switch is on (`mame@7713cf71:src/mame/snk/neogeo.cpp:1824-1828`). The note and the port disagree on cabinets 2 and 3.
- **Game trace (#1064, `single-source (game trace)`).** The identifier sent by Riding Hero for bits 4,3 = 00, 01, 10, 11 (DIP byte `00`, `08`, `10`, `18` in those bits) is 3, 2, 1, 0. See `crates/top-neogeo/src/mvs.rs` quirk 23 and reference 15.
- FBNeo only says the machine ID is the inverted bits 3 and 4, without a numbering order (`FBNeo@c6e0c699:src/burn/drv/neogeo/d_neogeo.cpp:2764`). Geolith calls bits 3 and 4 the communication ID code (`Geolith@b165a0df:src/geo_m68k.c:816-817`).

## How it could be settled

The encoding is settled. For the printed number: a run with a partner (a model of the MCU, or two real cartridges) that reaches the multi-play screen and shows the cabinet number for each switch setting; or a cabinet manual. A Thrash Rally trace with a partner for its identifier path.

## Current implementation choice

The wire identifier is `((~dip) >> 3) & 3` as measured; cabinet numbers shown to the user are the identifier plus one, which follows MAME's input port (identifier 1 = bits 4,3 = 1,0 = cabinet 2). No behaviour depends on the numbering until two cabinets are linked.
