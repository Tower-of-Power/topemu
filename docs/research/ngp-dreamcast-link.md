<!-- SPDX-License-Identifier: MPL-2.0 -->
# NGPC to Dreamcast link cable

- **Date:** 2026-12-18
- **Tracking:** GitHub [#311](https://github.com/Tower-of-Power/topemu/issues/311), epic [#350](https://github.com/Tower-of-Power/topemu/issues/350)
- **Status:** research note. Recommendation below. Implementation is [#1194](https://github.com/Tower-of-Power/topemu/issues/1194).
- **Policy:** [CLEAN-ROOM.md](../process/CLEAN-ROOM.md). Public manuals, press and community hardware write-ups only. No emulator source was opened. No ROM, BIOS or dump was downloaded.

**Recommendation: model it as a black-box link endpoint.**

The handheld end is the serial port the board already has. SNK's 1998 serial manual defines that port as 19,200 bit/s, 8 data bits, no parity, one stop bit, with CTS and RTS handshake, reached through the BIOS communication calls. A 2004 hardware write-up that opened a retail Dreamcast lead found line drivers in the mid-cable box and used that lead's Dreamcast plug as the console's 3.3 V serial connector. Game manuals and later catalogs describe short data uploads between paired titles, not a second machine inside the Pocket. TopEmu should expose SIO0 TX, RX, RTS and CTS, plus the existing link-sense bit, as one ordered peer on emulated time. The guest owns the bytes. A Dreamcast composition, a Maple bus and per-title unlock parsers stay out of `top-core`.

[#1194](https://github.com/Tower-of-Power/topemu/issues/1194) is the implementation sub-issue of #350. It is blocked by this ticket and by [#310](https://github.com/Tower-of-Power/topemu/issues/310), because the two-console cable uses the same pins. Open questions are recorded on [U-1320](../unknowns/U-1320-ngp-inputs.md), the serial-port unknown. U-1356 is already the stock-BIOS boot-audio entry. U-1357..U-1359 stay reserved for link cables and have no files. This note does not take one of those numbers.

Confidence on each claim below is `official`, `consensus`, `single-source` or `unknown`, as in the clean-room policy. Nothing in this pass was measured on a Pocket or a Dreamcast by us, so `hw-measured` is not used.

## Product

| Fact | Evidence | Confidence |
| --- | --- | --- |
| Sold separately from the two-console lead. The PAL *Match of the Millennium* manual calls it the Neo Geo Pocket/Dreamcast link cable, and calls the other lead the Neo Geo Pocket link cable. | [M1] | `official` |
| Collector catalogs number the Dreamcast lead NEOP-22020 (also written NEOP22020) and the two-console lead NEOP-10021. | [J1] [V1] [N1] | `consensus` on the Dreamcast number across three catalogs; the two-console number is `single-source` ([J1]) |
| A small box sits in the middle of the lead. One catalog says the box is labelled with which end is which. Opening that box shows a circuit board with line drivers, resistors, transistors and a diode, and a connector the author calls CON1. | [N1] [C1] | Direction label `single-source` ([N1]). Board contents `single-source` ([C1], firsthand teardown) |
| The Dreamcast plug mates with the serial port on the rear of the console. The handheld plug mates with the Ext. connector on top of the Pocket. | [J1] [C1] | `single-source` each; they agree on the Dreamcast serial jack |
| The Dreamcast serial port uses 3.3 V CMOS levels. | [C1] | `single-source` (builder who shipped a working PC adaptor from this plug) |
| Release window 1999. One database row says 1999-06-10 and "Japan only"; another catalog says Japan and the United States, under the US name "Neo Geo Pocket-Sega Dreamcast Communication Connector Cable". | [V1] [N1] | Year `consensus`. Day, regions and the US trade name `single-source` |

The manual requires a Dreamcast memory card in the host console for both of its Dreamcast transfers [M1]. That requirement belongs to the Dreamcast session, not to the Pocket endpoint.

## Supported games

A pair is listed as supported only where a manual or two independent catalogs agree. Conflicting secondary lists are in the next section. Titles are the names the sources use. No cartridge hash is implied.

| Pocket title | Dreamcast title | What the public record says moves | Evidence |
| --- | --- | --- | --- |
| *SNK vs. Capcom: Match of the Millennium* | The manual's "Dreamcast SNK vs. Capcom" (tentative). Later catalogs and a player report identify *Capcom vs. SNK: Millennium Fight 2000*. | Upload of game-result data. The Pocket menu is DC COM. The manual requires that GD-ROM and a memory card. A 2024 player report says VS points arrive on the Dreamcast and the first accepted link unlocks the Pocket's secret characters. | Manual `official` for the tentative title and the upload [M1]. Retail name and the unlock `single-source` each, agreeing: [W1] [S1] [D1] [G1] |
| *SNK vs. Capcom: Match of the Millennium* | *The King of Fighters: Dream Match 1999* | Both directions. Pocket menu KOF LINK: upload game-result data (the manual says this reveals hidden visuals on Dreamcast) or download character data chosen on the Dreamcast (bonuses on the Pocket). Dreamcast side is "Neo Geo Pocket mode", then Upload or Download. | `official` [M1]. Catalogs agree [W1] [D1] [N1] |
| *King of Fighters R-2* | *The King of Fighters: Dream Match 1999* | Catalogs pair them. One catalog says Making Mode attributes travel one way and points the other. R-2's own manual was not opened. | `consensus` of catalogs for the pair [W1] [D1] [N1]. Payload sentence `single-source` [N1] |
| *King of Fighters: Battle de Paradise* | *The King of Fighters '99: Evolution* | Catalogs pair them. One catalog says ability points trade for striker data and levels, and marks the Dreamcast title as the Japanese version. | Pair `consensus` [W1] [D1] [N1]. Payload and Japan-only mark `single-source` [N1] [D1] |
| *SNK vs. Capcom: Card Fighters 2 Expand Edition* | *Capcom vs. SNK 2: Millionaire Fighting 2001* | Catalogs pair them. One catalog says finishing the Pocket game opens everything on Dreamcast. | Pair `consensus` [W1] [D1] [N1]. Payload `single-source` [N1] |
| *Cool Cool Jam* | *Cool Cool Toon* | Catalogs pair them. No public description of the payload was found in this pass. | Pair `consensus` [W1] [D1] [N1] |
| *Bikkuriman 2000 Viva! Pocket Festival* | *Bikkuriman 2000 Viva! Festival!* | Catalogs pair them. No public description of the payload was found in this pass. | Pair `consensus` [W1] [D1] [N1] |

The *Match of the Millennium* manual also has a CARD item that receives album data from *Card Fighters' Clash*. That item tells the player to put the card cartridge in another Pocket, and it names the Pocket link cable [M1]. It is a two-console transfer (#310), not a Dreamcast pair.

### Lists that disagree

A 2015 article, citing Racketboy, pairs *Match of the Millennium* with *Capcom vs. SNK 2*, *Card Fighters' Clash* with *King of Fighters Evolution*, *Card Fighters 2* with *Capcom vs. SNK 2*, and *King of Fighters R-2* with both Dream Match 1999 and Evolution [J1]. Giant Bomb prints a similar set and adds *Cool Cool Jam* with *Cool Cool Toon* [B1].

Those Pocket-to-Dreamcast assignments for *Match of the Millennium* and for the 1999 *Card Fighters' Clash* contradict the Pocket manual [M1] and the catalog table above. The 2015 author connected a cable and could not tell whether *Card Fighters' Clash* and Evolution exchanged anything [J1]. This note does not treat that list as supported games.

The same article recalls a magazine claim that *Sonic Pocket Adventure* would link with *Sonic Adventure 2*, and says that link did not ship [J1]. The magazine page was not opened. It is not a supported pair.

A 2015 player report says NTSC-J and NTSC-U *King of Fighters* discs completed a link from a Japanese Pocket through a PAL Dreamcast started with a boot disc [J1]. Which Dreamcast SKU of Evolution contains the menu remains `unknown`. The Pocket cartridge side is region-free in that report (`single-source`).

## Protocol as far as public evidence goes

Three layers are documented. They are not one specification.

### Handheld port (`official`)

SNK, *Serial Communication Reference Manual*, rel 1.0, 1998-12-09 [S2]:

- 19,200 bit/s, 8-bit characters, no parity, one stop bit.
- Flow control by CTS and RTS. `VECT_COMONRTS` drives RTS low to let the peer send. `VECT_COMOFFRTS` drives RTS high to stop the peer.
- The BIOS keeps a 64-byte ring. Calls cover init, start transmit, start receive, push or pull one byte, push or pull a block, and read status (count, buffer overflow, framing, parity, overrun). Receive-status reads clear the error flags.
- Transfers run from interrupts. The manual tells the programmer to drop RTS across a long interrupt such as vertical blank, and warns that a receive call during that blank can overrun the ring.
- The same manual says the communication speed depends on the clock gear. It does not give the gear table.
- Enabling receive while the other unit is off can deliver garbage and extra interrupts. The manual marks that caution as subject to later change.

This edition is dated before the Dreamcast lead and describes the Pocket port. It does not define Dreamcast frames. The vector names and the 19,200 bit/s setup are already in the system and MCU specifications (`crates/top-core/src/ngp/mod.rs`, `crates/top-core/src/ngp/mcu.rs`). Gear coupling is already [U-1320](../unknowns/U-1320-ngp-inputs.md).

### Cable (`single-source`)

Marcus Comstedt's serial-adaptor notes, page last modified 2004-10-31 [C1]:

- He cut the handheld end off a retail Dreamcast–Neo Geo lead and kept the Dreamcast plug, because that plug fits the rear serial connector.
- The mid-cable board already contains line drivers. He describes that as reducing the chance of damaging the Dreamcast while he experimented.
- CON1 on that board carries the serial signals. The 3.3 V rail his RS-232 chip needed was a via on the board, not a wire he found in the handheld-side cable.
- The PC adaptor he then built speaks RTS and CTS. That is his adaptor, not a trace of a retail game.

No pin table or wire-color table is in the HTML of that page. The blueprint is a figure. Whether the retail drivers invert, only buffer, or change voltage between the Pocket and the Dreamcast is `unknown` (U-1320).

A separate browser project documents a peer-to-peer Pocket-to-Pocket session at the same nominal UART settings and assigns byte classes `F0`–`FF` to that session [L1]. Those classes belong to two identical Pocket peers. The Dreamcast captures below use a different framing. This note does not import the `F0`–`FF` state machine.

### Bytes on a Dreamcast upload (`single-source`)

A 2026 community capture log records emulated *Match of the Millennium* talking to emulated *Millennium Fight 2000*, and emulated *Match of the Millennium* and *King of Fighters R-2* talking to emulated *Dream Match 1999* [P1]. The author captured the retail Dreamcast games in an emulator. A physical Dreamcast in that project ran a homebrew stand-in, not the retail GD-ROM. The note quotes a disassembly listing; this research does not use that listing, its addresses, or its instructions.

What the capture itself reports, in the author's words where he marks a hypothesis:

- While the Pocket VS menu is up, *Match of the Millennium* repeats a single probe byte `0x92`. *Millennium Fight 2000* does not answer it. An echo of `0x92` starts a different, Pocket-to-Pocket stream.
- *King of Fighters R-2* uses `0x91` in that probe role. Its upload request and announce toward *Dream Match 1999* match *Match of the Millennium* byte for byte. The following data record is shorter.
- A Dreamcast upload is a short exchange of records delimited by `0xFF`. The author says the records do not contain `0xFF` in the middle. The opening request he prints begins `FF 00 31 31` and is 18 bytes including both delimiters. The Dreamcast acknowledgement is 23 bytes and differs in four positions between *Millennium Fight 2000* and *Dream Match 1999*. A data record follows; *Millennium Fight 2000* echoes it. The author treats several interior fields, including a checksum and a point count, as hypotheses.
- The whole *Millennium Fight 2000* upload he timed took about 270 ms. A gap in the middle of a record could make the Pocket game abandon the read. He describes a real UART as delivering that record back to back, and he coalesced bytes in his bridge only because the Dreamcast emulator handed them over on frame boundaries.

A 2024 player report of the same *Match of the Millennium* / *Millennium Fight 2000* pair on hardware says the first successful link unlocks the Pocket's secret characters and that VS points show up on the Dreamcast [S1]. That agrees with the capture's user-visible outcome. It does not confirm the byte layout.

No public capture in this pass covers *Capcom vs. SNK 2*, *Cool Cool Toon*, *Cool Cool Jam*, either *Bikkuriman* title, *Battle de Paradise* or *Evolution*.

The two-console project's overview also says some titles, including *King of Fighters R-2*, drive SIO0 from their own interrupt handler, while most titles stay on the BIOS calls [L1]. The Dreamcast capture says the uploads it completed went through the BIOS calls [P1]. Which path each retail Dreamcast menu uses is `unknown`. The endpoint therefore sits on the pins, where both paths are visible.

## What the model is

One peer, attached to the SIO0 channel the MCU specification already wires to the link partner:

- Bytes leave in the order the guest transmits them, and arrive in the order the peer supplies them, on emulated time.
- RTS and CTS are levels the guest and the peer can observe. The BIOS contract above is the meaning SNK documents.
- Link sense stays the bit the system specification already defines. Choosing a level for "Dreamcast attached" would be a guess. U-1320 keeps that question.
- The core does not parse `0xFF` records, point totals or unlock flags. Those are guest and peer behaviour.
- There is no Dreamcast CPU, no GD-ROM and no Maple transaction in this family.
- A test peer is synthetic. It does not need a cartridge or a BIOS image.
- Frame coalescing, as described in [P1], is a workaround for a peer that pauses inside a record. It is not a property of the cable. A faithful UART does not insert those pauses. If a coarse peer must, the coalescing belongs to that peer.

The same pins serve [#310](https://github.com/Tower-of-Power/topemu/issues/310). [#1194](https://github.com/Tower-of-Power/topemu/issues/1194) is one endpoint, not a Dreamcast-only device.

## Open questions

All of these extend [U-1320](../unknowns/U-1320-ngp-inputs.md). The link-cable block U-1356..U-1359 is reserved, and U-1356 is already occupied by boot audio, so these questions stay on the serial unknown.

- Handheld-side voltage, and whether the mid-cable drivers invert, buffer or translate levels.
- Pinout and wire colors at both plugs.
- Link-sense level with no cable, with this cable and the Dreamcast off, and with the Dreamcast on.
- Whether retail Dreamcast menus use CTS/RTS or only TX/RX.
- Which clock gear each title holds during a transfer, given the manual's statement that speed follows the gear.
- Whether a monochrome Pocket, as opposed to a Color unit, completes any of these menus. The *Match of the Millennium* cartridge is marked supported by Pocket Color [M1]. No monochrome title appears in the table above.
- Byte layouts for every pair except the two captured Dreamcast fighters, and the undecoded fields inside those captures.
- Which Evolution SKUs contain the link menu.

## Sources

Accessed 2026-12-18 unless noted.

| Id | Source |
| --- | --- |
| [M1] | SNK, *SNK vs. Capcom: The Match of the Millennium* user's manual, PAL, catalog NEOP0069. Scan hosted by Gaming Alexandria: <https://www.gamingalexandria.com/highquality/ngpc/SNK%20vs.%20Capcom%20-%20The%20Match%20of%20the%20Millennium/SNK%20vs.%20Capcom%20-%20The%20Match%20of%20the%20Millennium%20%5bPAL%5d%20-%20Manual.pdf>. VS mode, DC COM and KOF LINK. |
| [S2] | SNK, *Serial Communication Reference Manual*, rel 1.0, 1998-12-09. Transcription: <https://neogeopocket.es/articles/desarrollo-docs/serial-communication/>. |
| [C1] | Marcus Comstedt, "Dreamcast Programming — PC Serial Adaptor", page last modified 2004-10-31. <http://mc.pp.se/dc/serifc.html>. |
| [W1] | dreamcast.wiki, "Neo Geo Pocket Color link cable". <https://www.dreamcast.wiki/Neo_Geo_Pocket_Color_link_cable>. |
| [D1] | SEGA-Dreamcast.com, "Dreamcast to Neo Geo Pocket Color". <https://www.sega-dreamcast.com/softdc2ngp.htm>. |
| [N1] | NostalgiaBIT, "Dreamcast Link Cable". <https://www.nostalgiabit.com/accessories/ngpc-dreamcast-cable>. |
| [V1] | VideoGameGeek, hardware entry 106069, "Dreamcast Neo Geo Pocket Link Cable". <https://videogamegeek.com/videogamehardware/106069/dreamcast-neo-geo-pocket-link-cable>. |
| [J1] | Tom Charnock, "A Quick Look At The NeoGeo Pocket Link Cable", *The Dreamcast Junkyard*, 2015-11-17. <https://www.thedreamcastjunkyard.co.uk/2015/11/a-quick-look-at-neogeo-pocket-link-cable.html>. |
| [B1] | Giant Bomb, "Neo Geo Pocket Color" platform article, accessories section. <https://giantbomb.com/wiki/Platforms/Neo_Geo_Pocket_Color>. |
| [S1] | SquallSnake, "Dreamcast to Neogeo Pocket LINK — Capcom Vs SNK Millennium Fight 2000", 2024-11-07. <https://squallsnake.com/dreamcast-to-neogeo-pocket-link-capcom-vs-snk-millennium-fight-2000/>. |
| [P1] | vs-sr-dev, "The retail protocol", `docs/PROTOCOL.md` in `ngpc-dreamcast-link-cable`. <https://github.com/vs-sr-dev/ngpc-dreamcast-link-cable/blob/main/docs/PROTOCOL.md>. Community capture. Contains a disassembly listing that this note does not use. |
| [L1] | Caio Luder, "Protocol overview", NGP Link. <https://lude.rs/ngp-link/docs/protocol/overview/>. Pocket-to-Pocket session, cited here so its byte classes are not reused for the Dreamcast lead. |
| [G1] | Hiryu_no_Ken, *Match of the Millennium* guide, GameFAQs, updated 2024-11-20. <https://gamefaqs.gamespot.com/ngpc/198682-snk-vs-capcom-match-of-the-millennium/faqs/79104/extra-modes-and-options>. Secondary restatement of the manual's partners, with the tentative Dreamcast title identified as *Millennium Fight 2000*. |

## Provenance

Research role only. Opened the pages in the source table, the existing Pocket serial text in [U-1320](../unknowns/U-1320-ngp-inputs.md), and the `//!` serial sections of `crates/top-core/src/ngp/mod.rs` and `crates/top-core/src/ngp/mcu.rs`. Did not open ares, MAME, Mednafen, RACE, Flycast, beetle or any other emulator tree. [P1] quotes a disassembly; those lines were not copied and were not used as evidence. No implementation of this component in this session.
