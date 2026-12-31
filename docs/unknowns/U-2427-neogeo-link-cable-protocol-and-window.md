---
system: neogeo
component: "Link cable protocol and the 68000 window"
question: "What are the exact timing and clock of the communications MCU, and what does Thrash Rally's command set mean? The bus and the protocol of Riding Hero and League Bowling are known from public documentation (#1065, 2026-12-30)"
impact: medium
impact_note: "Thrash Rally cannot be linked; Riding Hero and League Bowling use counted timing"
filed_from: "link-cable section of the [Neo Geo MVS specification](../../crates/top-neogeo/src/mvs.rs) (issue #974) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2427 — Link cable protocol and the 68000 window

- System — `neogeo`
- Impact — medium
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/mvs.rs` quirks 24, 25 and 28, issue #974, M-NG plan

## Question

What does the communicator cable carry between two linked cartridges (conductors, levels, speed, framing, chain or point-to-point), and what is the full command and status protocol the 68000 uses with the cartridge's communications MCU through the bytes at `200000` and `200001`?

**Trace answer, 2026-12-18 (#1064), 68000 side only.** The three games were run under the MAME oracle with link play enabled and every 68000 access to the two bytes was recorded (`single-source (game trace)`). The 68000 side is now described in `crates/top-neogeo/src/mvs.rs` quirk 25: a transaction is "read the status byte, write a command to `200001`, wait for status bit 3 (Thrash Rally: any change in the low nibble) to change within 4,097 reads, then read the answer from `200001`"; Riding Hero and League Bowling exchange a per-frame packet byte by byte, Riding Hero checks status bits 1 and 2 at its end, and the three games use three different command sets. What stays open: the cable (conductors, levels, speed, framing, topology), the MCU's side of every command, the partner-side byte values, the meaning of status bits 1 and 2 beyond "both set for a valid packet", and the Thrash Rally set-up commands. No trace can show those: they live in the MCU and the cable.

**Answer from public documentation, 2026-12-30 (#1065), for Riding Hero and League Bowling.** The neogeodev wiki gives the cable: one RS-485 pair, a half-duplex bus shared by all cartridges, 62,500 baud, one start bit, eight data bits, one stop bit (`single-source (wiki)`). An annotated listing of the prototype Riding Hero MCU program gives the commands, the status bits, the 14-byte packet and the turn order (`single-source (disassembly)`). The specification is the header of `crates/top-neogeo/src/comm.rs`. It agrees with the 68000 side traced in #1064. What stays open:

- the exact length of a pass of the MCU program and of its start-up. The model counts them by hand from the listing and rounds them;
- where the MCU clock comes from. The baud rate needs an E clock of 1 MHz; the model derives it from the 24 MHz clock of the console;
- what the bus reads when two cartridges drive opposite levels, and the delay of the cable;
- whether a console reset resets the MCU, and what the window shows during the start-up of the MCU;
- the whole Thrash Rally command set, which another MCU program serves (U-2429).

## Why it matters

Two-cabinet play needs the protocol, and linked Thrash Rally still waits for it. Single-cabinet play (the no-partner stub, U-2428) only needs the first two bytes of it.

## What the references say

- MAME describes the cable as a stereo headphone lead with a plug at each end, daisy-chained between cartridges, four MVS or two AES, with a report that an MVS and an AES can link (`mame@7713cf71:src/mame/snk/neogeo.cpp:2930-2941`). It says nothing about the signals.
- FBNeo's comments mark a status byte at `200000` and a result byte at `200001`, each with a question mark, and list command high nibbles `00`, `10`, `20`, `40`, `50`, `70`, `B0` and `C0` and above, with only three guessed meanings (`FBNeo@c6e0c699:src/burn/drv/neogeo/d_neogeo.cpp:2766-2810`). Geolith repeats the two bytes, names FBNeo as its basis and says more research is required (`Geolith@b165a0df:src/geo_m68k.c:218-249`).
- **Game traces (#1064, `single-source (game trace)`).** The two bytes are the status byte (even) and the command and answer byte (odd) for all three games; the transaction, the 4,097-read limit, the per-frame packets and the three command sets are in quirk 25 and reference 15. A partner or MCU is never seen.
- The neogeodev wiki, pages `HD6301V1` (revision of 2019-03-02) and `Multiplayer`, documents the pins, the bus and the framing. `neogeodev/COM-HD6301@716d3e79:RHCOM.ASM` is an annotated listing of the program in a prototype Riding Hero cartridge. Neither was cited in #974 or #1064.
- The description of MAME pull request 16497 (closed without a merge) reports linked play of Riding Hero with that program in its author's build. Not verified here, and its code was not read.
- No reference pinned by this project implements the MCU or the cable; MAME declares the MCU region and wires nothing (`mame@7713cf71:src/mame/snk/neogeo.cpp:3288-3295,11911-11912`).

## How it could be settled

The 68000-side trace and routine reading are done (#1064). The rest needs hardware or firmware evidence: a logic-analyser capture of two real cartridges on the cable together with the 68000 bus (so the partner-side values and the cable framing are seen); or a user-supplied MCU image run in a model of the part (U-2429), which would answer the commands directly. A partner-side trace under the oracle is impossible while MAME wires no MCU. For Riding Hero and League Bowling the capture now only has to give the timing listed above.

## Current implementation choice

For Riding Hero and League Bowling, `top_neogeo::comm::CommMcu` models the MCU at its pins, and `top_neogeo::link_cable::LinkCable` joins two to four MVS cabinets or two AES consoles, on the bench through `top_runtime::bench::neogeo_link_cable` (I-NG-LINK2, #1065). Low wins on the bus, a level takes one E cycle to cross the cable (1 µs on an MVS, about 0.993 µs on an AES), the MCU resets with the console, and its start-up shows `F` in the driven status bits and `FF` as the answer. The tests use synthetic 68000 programs; no game was run on the link. Without a cable, and always for Thrash Rally, the no-partner stub (U-2428) answers the two bytes and ignores the commands.
