---
system: wswan
component: "MobileWonderGate (SWJ-SCC001)"
question: "What are the unknown header fields and HTTP response body encoding of bplXX.mopera.ne.jp TCP port 5555, and how much SRAM is exposed on the SWJ-SCC001 cartridge?"
impact: low
impact_note: "affects browser proxy compatibility and cartridge save sizing for SWJ-SCC001"
filed_from: "[WonderSwan accessories research](../research/wswan/accessories.md) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4412 — MobileWonderGate mopera proxy framing and cartridge SRAM size

- **Question** — In the NTT DoCoMo `bpl01.mopera.ne.jp` / `bpl02.mopera.ne.jp` TCP port 5555 binary protocol, what do header bytes `0x08–0x17` represent and how is an HTTP response body encoded inside single-block and `0xFFFF`/`0x00` multipart replies? Separately, how much of the `BS62LV4000STC` SRAM on `SWJ-SCC001` (`PTS-0105`/`PTS-0110`/`PTS-0118`) is decoded and used (64 KiB, 128 KiB, or full 512 KiB)?
- **Why it matters** — A proxy server cannot render arbitrary web content in the *MobileWonderGate* browser without the HTTP body block format, and a mismatched cartridge SRAM size can truncate saved bookmarks, mail, or downloaded 32 KiB mini-games.
- **What the references say** — WSdev ("WonderGate/bplXX.mopera.ne.jp", rev 96, `single-source`) and `asiekierka/mini-mopera` (`63a763a7`, `server.py:6-46`, same author) document the 24-byte header, request flags, response types (`0x0010`, `0x0012`, `0x0021`, `0x0023`), block types (`0x01`, `0x03`, `0x11`, `0x22`), and `0xFFFF`/`0x00` multipart preamble, while explicitly marking bytes `0x08–0x17` and HTTP response encoding as unknown. MAME (`43299ee9`, `hash/wswan.xml:1757-1773` `mobilewg`, `single-source`) lists PCB `PTS-0110 or PTS-0105` and chip `BS62LV4000STC` (a 4 Mbit / 512 KiB SRAM) with `<dataarea name="sram" size="0x10000">` (64 KiB); `remy/ws-pcb-db` (`1c56a2a9`, `Sheet1.csv:108-109`) lists PCBs `PTS-0118` and `PTS-0105`; period Japanese press coverage (`single-source`) quoted a 128 KiB user area.
- **How it could be settled** — Inspect the `SWJ-SCC001` ROM footer byte `$0B` (save type code) and its HTTP/mopera parser routine; verify address-line wiring between `BANDAI 2001` and `BS62LV4000STC` on a `PTS-0105`/`PTS-0110`/`PTS-0118` PCB.
- **Current implementation choice** — No WonderGate proxy is implemented; standard `top-wswan` cartridge loading determines SRAM size from the ROM footer save-type byte.
