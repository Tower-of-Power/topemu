<!-- SPDX-License-Identifier: MPL-2.0 -->
# NGP wireless unit (NEOP21020)

- Issue: [#312](https://github.com/Tower-of-Power/topemu/issues/312)
- Date: 2026-12-18
- Recommendation: **needs hardware lab**
- Scope: the retail radio accessory sold for the Neo Geo Pocket and Pocket Color. The wired link cable is [#310](https://github.com/Tower-of-Power/topemu/issues/310). The Dreamcast cable is [#311](https://github.com/Tower-of-Power/topemu/issues/311).

No follow-up implementation issue was opened. The radio framing, station addressing and console-side byte contract are not in the public record, so there is nothing an implementation can follow without guessing. Open questions extend [U-1320](../unknowns/U-1320-ngp-inputs.md). The U-1300..U-1359 range has no free number.

`docs/research/` on this branch had no earlier research note to copy. This file follows the citation and confidence rules in [CLEAN-ROOM.md](../process/CLEAN-ROOM.md).

## What shipped

SNK sold a radio accessory, the 無線ユニット, for both the monochrome Pocket and the Pocket Color.

The preserved Japanese product page says the unit was on sale, worked with either console, and cost ¥2,980 before tax. It quotes a maximum range of about 10 m, depending on the room, and about 15 hours from one alkaline AAA cell (単4). It says play is by radio within that range, and that several people can play together, where the cable is one peer to one peer. It names *Dive Alert* as the first supported game. Confidence: `official` (preserved SNK product page [1]).

The preserved NEW Pocket Color hardware page sells the same accessory at ¥2,980, next to the wired cable at ¥1,500. Its feature text says a separate wireless unit allows several people to play, with a range of about 10 m, a maximum of 64 stations, and with more than one game sharing the radio. The page's external-terminal line names one communication connector: a 5-pin plug for the wired cable. Confidence: `official` (SNK hardware page [2]).

A current Japanese retailer catalogue lists model **NEOP21020**, JAN 4964808600274, release 1999-08-19, maker SNK, copyright 1999. The catalogue's set list is one unit, one AAA cell and an instruction leaflet. The shop page itself warns that the box and leaflet may be missing. Confidence: `single-source` retailer record [3], agreed on the model number by a later owner who read NEOP21020 off a unit [7].

Takashi Hatono, who was at ADK from 1986 to 2001, says SNK asked ADK to design the unit, and that he does not know whether that was because SNK's hardware group lacked the radio skill or because that group was already busy. He says a telescopic rod was nearly chosen because it looked better, and the dangling antenna was chosen because it reached farther. Confidence: `single-source` developer interview [6]. The Japanese Wikipedia summary of *Dengeki Oh* (1 October 1999, p. 154) describes the same change: announcement photos showed a telescopic antenna, and the unit that was sold has a short cord with a small radiator at the end. That summary also says the unit plugs into the 5-pin connector and is fixed on the top of the shell, that it is neither a cable nor infrared, that the range is a radius of about 10 m, that 64 people is a theoretical maximum, and that fighting games which need a quick reply cannot use it. The magazine page was not re-read for this note. Confidence: `single-source` secondary summary [4].

An owner who opened two units in 2014 read "for use in Japan only" on the box. The preserved marketing is on the Japanese SNK site. No SNK US product page for the unit was found. Confidence: `single-source` for the box legend [7].

The unit is a real, sold accessory. It is not a cancelled prototype.

## Supported games

SNK's own software index is the release evidence. "無線対応" on an on-sale row is a shipped claim. "無線対応予定" is an announcement. A later database tag, with no manual and no SNK row, does not add a title.

| Title | Publisher evidence | Verdict |
|---|---|---|
| *Dive Alert* (バーン編 and レベッカ編), Saknos, ¥3,800 | SNK index dated 1999-10-26 and again 2000-01-21: on sale, "通信ケーブル対応／無線対応". Product page [1] names it as the first wireless title. | Supported. `official` [1][8][9] |
| *Party Mail* (パーティーメール), ADK, ¥3,200 | SNK index: "無線対応予定", release then undated (1999-10-26) and later "22 December" (2000-01-21 page, still marked planned). Hatono says Party Mail was the only ADK game planned for the unit. | Announced by SNK and identified by its developer. No on-sale SNK row was found that drops 予定. `official` for the plan [8][9]; `single-source` for the developer's identification [6] |
| *Neo Twenty-One* (ネオ・トゥエンティワン), Dyna, ¥3,800 | SNK index: "無線対応予定" on the same two pages. | Announced. Not confirmed after release. `official` announcement [8][9] |
| *Gekitotsu Card Fighters* (激突カードファイターズ), SNK, ¥3,800 | SNK index: "無線対応予定" while the row already says on sale, on both the 1999-10-26 and 2000-01-21 pages. The same rows also mark a planned link with the fighting-game edition (格闘版と連動予定). | Announced, including after the game was already on sale. Not confirmed as shipped. `official` announcement [8][9] |
| *Neo Baccarat* (ネオ・バカラ), Dyna | No SNK index row found. A fan catalogue marks it wireless [12]. | Not established. |
| *Card Fighters 2 Expand Edition*, SNK, 2001 | The preserved SNK product text offers versus play and card trade over the separate wired cable, and a Dreamcast transfer over the Dreamcast cable. It does not name the wireless unit. The page says its text and pictures were still in development. A game database later tags the title as wireless-compatible [13]. | Not established. The publisher text that survives names the two cables. `official` for those two cables [10]; the wireless tag is `single-source` and conflicts with that text. |

Hatono reports that a wireless match in *Dive Alert* could judge both players the winner, and that adding wireless support produced bugs and extra schedule. That is a development anecdote about a mode SNK had already marked as present. Confidence: `single-source` [6].

The same SNK index marks *King of Fighters R-2*, *Fatal Fury: First Contact*, *Samurai Shodown! 2* and *Neo Pocket Pro Baseball* as wired-cable games and does not mark them wireless. That matches the magazine summary that the radio was a poor fit for a game that needs a quick reply [4]. Those titles are wired-cable games in this evidence.

One forum recollection says the US *Dive Alert* cartridges dropped the radio mode and that the Japanese cartridges kept it [7]. That recollection is not a manual. Non-Japanese editions stay an open question.

No game manual was found online to quote. The instruction leaflet listed in the retailer set was not read.

## Protocol, as far as public evidence goes

Two different layers get mixed in secondary write-ups. Only one of them is published.

### Wired serial contract (1998)

SNK's *Serial Communication Reference Manual*, release 1.0, dated 1998-12-09, is the game-facing contract for the Pocket's serial BIOS [5]. It is older than the on-sale wireless page. It does not mention a radio unit.

In our own words, that manual specifies:

- 19,200 bit/s, 8 data bits, no parity, 1 stop bit.
- Flow control by CTS and RTS. One call drives RTS low so the other unit may send. Another drives RTS high to stop it.
- A 64-byte ring in system memory. One call appends a byte, one drains a byte, and two calls move a block. A start call begins transmission of what is already queued. A start call begins reception.
- Status returns a count and error flags. Reception status includes buffer overflow, framing, parity and overrun, and reading it clears the error flags.
- The manual says the serial speed depends on the CPU clock gear. It still prints 19,200 bit/s, and it does not say which gear produces that rate or how the baud divider is programmed. That gap is already [U-1320](../unknowns/U-1320-ngp-inputs.md).
- Reception is interrupt-driven. The sample notes warn that enabling reception while the other unit is off accepts garbage.

This is the wired two-party pipe. The Pocket system specification already records the same BIOS calls. Nothing in the manual says the radio unit speaks this pipe, hides behind it, or replaces it.

### Radio unit

What is public about the unit itself:

- It is a radio, with its own cell, sold separately from the cable [1][2].
- SNK's color hardware page claims about 10 m, up to 64 stations, and more than one game on the radio at once [2]. The product page claims about 10 m and more than a single pair, and does not repeat 64 or mixed games [1].
- The color hardware page assigns the shell's 5-pin communication connector to the wired cable [2]. The *Dengeki Oh* summary says the wireless unit uses that connector [4]. No pin list, voltage, or signal name for the unit was found.
- One opened pair of units [7] shows a Hitachi 6433, described there as an H8/300, a Toko 14583 demodulator, a local oscillator at 310 MHz and a 10.7 MHz intermediate frequency, and FM. The same post first reads the carrier as 320.7 MHz. A follow-up, citing Kyocera documents for the parts, reads 320.65 MHz and asks whether the deviation is wide FSK of at most 50 kHz. The frequencies are fixed: that owner saw no per-console channel. He writes that he does not know the anti-collision rule, the address assignment, or the command set. A reply on the same thread suggests CSMA as something that *could* be used on a shared channel. That suggestion is not a measurement.

The opened-unit notes are `single-source`. The 50 kHz deviation is the author's question, not a result. The AAA cell on SNK's page and in the retailer set disagrees with that owner's "AA". Both stay on the record; neither is promoted to the battery fact.

No public source gives a frame format, an address width, a checksum, a retry rule, a scan of the five pins, or a capture that shows whether a game uses the 1998 BIOS calls when the unit is fitted.

## Recommendation

**Needs hardware lab.**

The accessory shipped, and at least *Dive Alert* was sold with wireless support marked by SNK. The published serial manual describes the wired pipe only. The radio's framing, how a station is addressed, how collisions are handled, and which games besides the SNK *Dive Alert* row actually enable the mode are unmeasured. A model written from the marketing limits would invent that contract.

A hardware capture can settle it. Use two Pocket or Pocket Color consoles, two Japanese *Dive Alert* cartridges (either edition), and two NEOP21020 units. Record the five connector lines through a match start, then again with a third unit in range, and record the carrier near 320.7 MHz with a receiver. Repeat one session with the wired cable on the same pins. Compare link-sense at the console with the unit fitted and with the connector empty. Publish the trace description and the timings. Leave the cartridge bytes out of the repository.

Until that capture exists, the console keeps the current no-peer serial choice in U-1320. The family does not grow a radio endpoint from this note.

## Open questions

All of these extend [U-1320](../unknowns/U-1320-ngp-inputs.md):

1. Does the unit's plug use the wired 5-pin UART, RTS and CTS, or a different electrical contract?
2. What bytes does a Japanese *Dive Alert* session send, and where do addresses and collision recovery live, in the game or in the unit?
3. Did any shipped game address more than one peer, or use the "64 stations" and "mixed games" claims on the hardware page?
4. Which editions actually enable the mode: *Party Mail*, *Neo Twenty-One*, *Gekitotsu Card Fighters*, *Neo Baccarat*, *Card Fighters 2*, and the non-Japanese *Dive Alert* cartridges?
5. What carrier, deviation and cell does a measured unit use? The public figures disagree (320.7 MHz and 320.65 MHz; AAA and AA).
6. Does fitting the unit, with no second unit transmitting, change link sense on the console?

## Sources

1. SNK, Neo Geo Pocket wireless-unit product page, preserved at the Internet Archive, [2010-05-25 snapshot](https://web.archive.org/web/20100525023025/http://neogeo.freeplaytech.com/np/top/top990806/top990806.html) and [2021-01-17 snapshot](https://web.archive.org/web/20210117020609/http://neogeo.freeplaytech.com/np/top/top990806/top990806.html). The page is the Japanese marketing text (range, battery, price, *Dive Alert*). `official`. Accessed 2026-12-18.
2. SNK, "これがＮＥＷ！ネオジオポケットカラーだ！", preserved at the Internet Archive, [2010-05-23 snapshot](https://web.archive.org/web/20100523153248/http://neogeo.freeplaytech.com/np/hard2/under2.html). Footer: Copyright 1998 SNK. Feature bullet for the wireless unit, accessory price, and the 5-pin wired-cable terminal. `official`. Accessed 2026-12-18.
3. Media World product 12012234003, [ネオジオポケット専用 無線ユニット NEOP21020](https://mediaworld.co.jp/products/12012234003). Model, JAN, 1999-08-19, AAA cell, leaflet. Retailer catalogue, not an SNK page. `single-source`. Accessed 2026-12-18.
4. Japanese Wikipedia, [ネオジオポケット](https://ja.wikipedia.org/wiki/%E3%83%8D%E3%82%AA%E3%82%B8%E3%82%AA%E3%83%9D%E3%82%B1%E3%83%83%E3%83%88), section 周辺機器, citing 『電撃王』, MediaWorks, 1999-10-01, p. 154. The magazine page was not re-read. `single-source` (secondary). Accessed 2026-12-18.
5. SNK, *Serial Communication Reference Manual*, release 1.0, 1998-12-09. Curated text: [Neo Geo Pocket España](https://neogeopocket.es/articles/desarrollo-docs/serial-communication/). Wired BIOS contract. `official`. The sample program in that manual is not reproduced here. Accessed 2026-12-18.
6. Takashi Hatono, interview in BEEP, "ネオジオポケット無線ユニットの開発秘話", 2025-06-09. [Archived 2025-07-18](https://web.archive.org/web/20250718101736/https://www.beep-shop.com/column_entry/72185/). Who designed the unit, why the antenna hangs, Party Mail, and the *Dive Alert* double-winner bug. `single-source`. Accessed 2026-12-18.
7. furrtek, "Wireless communication unit", yAronet, 2014-06-16, with the 2014-06-17 follow-up, [thread](http://www.yaronet.com/topics/165562-wireless-communication-unit). Opened-unit parts, frequencies, Japan-only box legend, and the statement that addressing and collision are unknown. Nhut's reply on that thread is the US *Dive Alert* recollection. `single-source`. Accessed 2026-12-18.
8. SNK software index, page dated 1999-10-26, [archived 1999-11-15](https://web.archive.org/web/19991115033333/http://www2.neogeo.co.jp/soft/index.html). `official`. Accessed 2026-12-18.
9. SNK software index, page dated 2000-01-21, [archived 2000-02-29](https://web.archive.org/web/20000229235332/http://www2.neogeo.co.jp/soft/index.html). `official`. Accessed 2026-12-18.
10. SNK, *Gekitotsu Card Fighters 2* product page, preserved [2012-03-21](https://web.archive.org/web/20120321214154/http://neogeo.freeplaytech.com/np/soft/c-capcom-2/index.html). Wired cable and Dreamcast cable. The page says its pictures and text were in development. `official` for the cables it names. Accessed 2026-12-18.
11. English Wikipedia, "Neo Geo Pocket Color", [archived 2006-09-13](https://web.archive.org/web/20060913000000/http://en.wikipedia.org/wiki/Neo_Geo_Pocket_Color). One unsourced sentence says a wireless connector was released in Japan and that some cartridges were moulded to hold it. The moulding claim is not used above. Noted so a later reader can see it was considered and left out. Accessed 2026-12-18.
12. Fan catalogue, [ネオジオポケット全ソフトリスト](https://www.super-famicom.jp/etc00/gamelist/ngp.html). Marks *Neo Baccarat* and *Neo Twenty-One* as wireless and gives *Neo Twenty-One* a release date that disagrees with SNK's own index. Not used as support. `single-source`. Accessed 2026-12-18.
13. MobyGames attribute [Wireless Unit Compatible](https://www.mobygames.com/attributes/attribute/3458/). Database tag for six titles, with no manual cited on that page. Not used as support where it adds a title SNK does not mark. `single-source`. Accessed 2026-12-18.
