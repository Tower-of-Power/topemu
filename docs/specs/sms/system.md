<!-- SPDX-License-Identifier: MPL-2.0 -->
# Master System and Game Gear system bus

Draft hardware specification for M-SMS (reference 373). Research by Gemini and Codex, 2026-12-07. Implementation is a separate assignment under the [clean-room policy](../../process/CLEAN-ROOM.md). Confidence labels describe evidence for hardware. **Demo policy** specifies an emulator decision that two implementations must reproduce.

## 0. First playable profiles

| Profile | System control and video | First cartridge fetch | Inputs and sound |
|---|---|---|---|
| Export NTSC SMS2 | 315-5237 I/O, 315-5246 VDP | PC $0000, memory control $AB | Two-button pad, Pause, mono PSG, FM absent |
| Export NTSC native Game Gear | Twin-ASIC “GG 315-5378” profile (ADR-0015 D1): IC2 315-5377 VDP and IC3 315-5378A system-control ASIC | PC $0000, memory control $A8 | Local pad and Start, disconnected EXT, stereo headphones and mono speaker |

The twin-ASIC component assignments follow the Sega maintenance manual §§7-2 and 7-3 cited in [the VDP spec][VDP] (official). Both rows use the ordered direct-boot preset in §3.2 and the cartridge rules in §2.1. The system routes port strobes and pin transitions. The [companion VDP spec at prior discussion][VDP] owns register effects, counters, raster and IRQ. The [YM2413 companion spec at prior discussion](ym2413.md) owns FM synthesis and chip timing. This spec defines its bus and audio routing.

## 1. Memory and I/O decoding

### 1.1 CPU address windows

| Address | What responds | Evidence |
|---|---|---|
| $0000–$3FFF | Media slot 0. The Sega mapper fixes its first 1 KiB at ROM offset zero. Codemasters and 4-Pak can switch that part too. Nemesis has a different fixed start (§2.3). | [Mappers], “ROM mapping” and board sections (single-source) |
| $4000–$7FFF, $8000–$BFFF | Media slots 1 and 2. A cartridge can select ROM or provide RAM or a serial interface in its own window (§2.3). | [CM] §2, [Mappers] (consensus for slot boundaries) |
| $C000–$DFFF, $E000–$FFFF | The same 8 KiB of enabled console WRAM appears twice. Only writes at $FFFC–$FFFF also strobe the selected Sega mapper. Writes at the $DFFC–$DFFF aliases reach enabled RAM only. Reads and writes with multiple devices selected follow §2.3. | [CM] §2, [Mappers] “Registers” (consensus for mirror and strobe addresses) |
| $0000–$03FF on a GG with BIOS | BIOS when enabled, otherwise cartridge. $0400–$BFFF stays on cartridge in both cases. | [CM] §4, lines 294–300 (single-source) |

### 1.2 Memory control ($3E, write)

A zero enables each implemented function. Bits 7 through 2 denote expansion, cartridge, card, internal WRAM, BIOS and controller I/O respectively. Bits 1 and 0 have no reported effect in MacDonald's tests. The cold latch is unresolved in [U-0441]. [CM] §4, [Port 3E] (single-source for revision-specific observations).

| System | Effective bits and slot arbitration |
|---|---|
| Mark III | No $3E. A cartridge takes priority over an inserted card via connector wiring. [Port 3E], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:763-784` (consensus) |
| SMS1 | Bits 7–2. On the tested machine the cartridge wins when both it and BIOS are enabled. Empty media slots resembled the last instruction fetch. [CM] §4, lines 268–274 (hw-measured for that setup) |
| Japanese SMS | Use bits 7–2. Other simultaneously selected slot combinations remain [U-0441]. [Port 3E], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:763-839` (single-source for model) |
| SMS2 | Bits 6, 4, 3 and 2. The tested BIOS and cartridge drove a bitwise AND when simultaneously selected. Card and expansion enables had no effect. [CM] §4, lines 276–283 (hw-measured on tested SMS2) |
| Game Gear | The demo accepts bits 4 and 3. MAME questions whether native mode decodes even the exact $3E address (§1.4, [U-0443]). The cartridge and controller ports stay selected regardless of bits 6 and 2. [CM] §4, lines 294–303 (single-source) |
| MD in /M3 mode with PBC | Use bit 4 for WRAM. Bits 7, 6, 5, 3 and 2 gave no effect in the reported configuration. Card selection was untested. [CM] §4, lines 285–292, [U-0442] (single-source) |

The card slot accepts Sega Cards and the 3D glasses adaptor. Mark III also has a rear expansion connector for the FM Sound Unit. SMS2 and GG lack card and expansion slots. [Card slot](https://www.smspower.org/Development/CardSlot), [CM] §1 lines 42–53 (single-source for inventory).

### 1.3 Pad and control pins

On SMS, bits 0,1,2,3 of $3F set direction for A-TR, A-TH, B-TR, B-TH respectively (1 input). Bits 4,5,6,7 give their corresponding output levels. Pad buttons pull low. [CM] §4, [Peripheral ports] (consensus).

| Port | Bit 7 → bit 0, in order |
|---|---|
| SMS $DC | B Down, B Up, A TR/button 2, A TL/button 1, A Right, A Left, A Down, A Up |
| SMS $DD | B TH, A TH, cartridge CONT (normally high on SMS, low on Mega Drive per [Peripheral ports], single-source), Reset, B TR/button 2, B TL/button 1, B Right, B Left |
| Native GG $DC / $DD | See the per-bit map in §5.2. |

Pad port evidence: [CM] §4, [Peripheral ports] (consensus for SMS).

| Profile | Inputs | TH output | TR output |
|---|---|---|---|
| Export SMS2 demo | Sample pin, idle high | Return driven level | Return driven level, including high with an externally held-low button |
| Japanese SMS | Sample pin | Reads zero | Board behaviour unresolved [U-0454] |
| Mark III | Pad TR is an input. Connector lacks TH. | No $3F | No $3F |
| GG SMS mode / PBC | Sample connected pin subject to model wiring | GG and domestic PBC results unresolved | GG and domestic PBC results unresolved [U-0454] |

**Demo policy.** Export output readback follows the replacement of the input bit in ares. MAME instead masks sampled TR with the drive level, which can retain an external low. MacDonald's explicit export/domestic TH and TR test used a switchable Genesis (hw-measured there). Japanese SMS TH output zero is documented separately in [Peripheral ports]. With both TH pins outputs, writing $F5 then $55 gives $DD bits 7–6 masked to $C0 then $00 on the demo, and $00 then $00 on Japanese SMS. [CM] §4 lines 316–329, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:147-165`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:229-327`, [U-0454] (single-source per implementation).

**SMS2 $3F → $7F demo policy.** At the write strobe compare each TH line immediately before and after the write. Use its driven level in output mode and its sampled pin in input mode. A low-to-high transition on either captures the current encoded H byte once. This includes driving low then high while remaining output and releasing low to a pulled-up input. A stationary or falling line preserves the latch. At a coincident dot advance the VDP to that dot first, then apply the write and capture. A subsequent $7F read returns the capture until replaced. This covers the companion's software toggle test. MAME specifically detects release to high input, GPGX a rising control-level bit, and ares a rising modeled output level. The gun's sensor timing is separate (§7). [VDP H counter][H], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:104-135`, `ref: Genesis-Plus-GX@2499cd3:core/io_ctrl.c:505-515`, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:242-263`, [U-0450] (unknown for physical edge ordering).

**Native GG demo policy.** $7F reads the H latch cleared to $00 in §3.2. Native mode ignores $3F writes, so software toggles leave this byte at $00. The physical cold value remains open. [VDP H counter][H], [VDP cold-state ledger][Vcold].

### 1.4 Port decode by model

Use the low eight address bits. All rows share $40–$7F (writes PSG, reads even live V and odd latched H) and $80–$BF (even reads/writes VDP data, odd reads status and writes control). These two quadrants decode A7, A6 and A0. The remaining operations are below. “Exact” compares all eight bits. An unlisted write has no effect. On rows with a controller I/O gate, disabling it suppresses pad reads. [SMS] pp. 12–14 and [GG] pp. 16–20, 33–35 (official for the primary ports), [CM] §3 and [FluBBa’s mirror tests](https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md#L115-L122) (single-source for mirror extent).

| Model | $00–$3F | $C0–$FF and special devices | Unclaimed read and evidence |
|---|---|---|---|
| Export SMS1 | Even writes memory control, odd writes I/O control | Even reads $DC, odd reads $DD, subject to I/O gate. FM absent by default (§6.2). | Last fetch for the tested immediate port read. Other instruction forms open in [U-0440]. [CM] §§3–4 (hw-measured for tested form) |
| Export SMS2 demo | Same even/odd writes | Same gated even/odd reads, including $F2 (§6.2). | $FF. [CM] §§3–4 (single-source for this map). ares reports odd low-port latch readback on export CRT SMS only with I/O enabled. `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:99-116`, [U-0440] |
| Korean SMS | Exact $3E/$3F writes | Same gated pad mirrors as SMS2 | $FF. MAME associates this decode with Korean Bubble Bobble. `ref: mame@14a711c:src/mame/sega/sms.cpp:326-341` (single-source) |
| Japanese SMS | Exact $3E/$3F writes | Gated pad reads at $C0/$DC and $C1/$DD only. Exact $F0/$F1 writes and $F2 reads/writes independent of pad gate. | Exact control and pad decode agree (consensus). MAME uses $FF. GPGX takes its unused-port path, which models the last fetch for SMS1-class hardware (single-source each). `ref: mame@14a711c:src/mame/sega/sms.cpp:344-363`, `ref: Genesis-Plus-GX@2499cd3:core/memz80.c:238-243,468-484,584-609` |
| Mark III | No memory or pin control | Select peripheral register by low three bits in $C0–$FF (mask $C7, matches $C0–$C7). The fitted expansion has priority for each read/write offset it claims. Otherwise even/odd reads select pads and writes are ignored. FM assignments in §6.2. | $FF in MAME. `ref: mame@14a711c:src/mame/sega/sms.cpp:299-309`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:735-760` (single-source) |
| Native GG demo | Exact $00–$06 (§5) and $3E write. Ignore all other low writes. | Exact $C0/$DC and $C1/$DD pad/EXT reads. | $FF. Demo selects MAME's exact control decode. MAME flags native $3E itself as uncertain and reports a G-LOC failure with control mirrors enabled. MacDonald instead maps even/odd writes throughout $07–$3F. [CM] §3, `ref: mame@14a711c:src/mame/sega/sms.cpp:366-395`, [U-0443] (single-source each) |
| GG SMS mode | Provisional exact $3E/$3F writes. No native Start, link or stereo access at $00–$06. | Same four exact pad addresses | $FF. MAME's exact writes differ from [CM] §3's even/odd writes across $00–$3F. [U-0443] (unknown) |
| MD with PBC | Even/odd writes memory/I/O control | Same four exact pad reads, writes ignored | $FF. [CM] §3 lines 228–243 (single-source) |
| Bare MD in /M3 mode | Same even/odd writes | Same four exact pad reads, writes ignored | MacDonald reports zero or unstable data at $00–$3F and other unclaimed addresses. [CM] §3 lines 211–226 (single-source) |

**PROFILES1 project choice (reference 480).** Export NTSC SMS1 starts its bus latch at $FF. Each Z80 opcode fetch or memory read replaces it with the byte read. Unclaimed port reads and reads of gated-off pads return that latch. I/O cycles and writes leave it alone. For `IN A,(n)`, the operand fetch makes the result n. The other PROFILES1 boards return $FF on unclaimed port reads. The byte driven during indirect and block input on SMS1 remains [U-0440] (unknown).

## 2. Cartridge identification and mapping

### 2.1 Image and board selection (demo policy)

Keep the entire input. Use a 64-bit length and checked host offsets that can represent the full payload. A raw input is all payload, including any 512-byte tail. Only skip a 512-byte prefix when the caller identifies a copier container with that explicit header length, or a supported container parser verifies its format and payload bounds. A size remainder, filename or incidental signature alone never removes bytes. Hash the entire extracted payload, in order, before mapping, without padding, mirroring or header-based clipping. A declared container too short for its header is a format error. Project vision, [cartridge policy](../md/cartridge.md).

1. An explicit user board selection wins, followed by an explicit board in the manifest. Each names a supported mapping and optional physical SRAM geometry. Report an unsupported explicit board rather than substituting another.
2. Next, an optional exception matches SHA-256 of the full payload. Each entry needs a board reference and the particular wiring difference (e.g. serial EEPROM at $8000 instead of parallel SRAM). A title or filename cannot select a board. No game database is required.
3. Otherwise use Linear for lengths up to and including 48 KiB, Sega above 48 KiB. Read a complete Sega header if present (§2.2) for platform/region/size metadata. Headerless images take the same size path. Neither a header checksum nor bytes that resemble CPU stores select Codemasters, Korean, MSX, Janggun or another board. Broader detection belongs to a separate CART2 review.

**Linear.** In $0000–$BFFF read the byte at the CPU address when present, otherwise $FF. Ignore ROM writes. A 16 KiB raw image therefore returns $FF at $4000. GPGX repeats small images across the lower two slots and handles the upper window separately. The demo chooses direct offsets so partial and arbitrary-size raw images have a defined end. `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:1039-1097` (single-source for the alternative).

**Physical width.** The documented Sega boards have differing connected page bits. The largest known revision in [Mappers], “ROM mapping”, uses six significant bits for 64 × 16 KiB (1 MiB). The early 315-5208 uses three, 315-5235 uses five. [Paging chips], [Mappers] (single-source for board widths).

**Sega image policy.** For the default mapper choose three bits through 128 KiB, five through 512 KiB, six through 1 MiB, and eight above 1 MiB. The eight-bit compatibility extension can address 4 MiB. An explicit physical board always uses its specified width. For each slot, add any applied page shift (§2.3), then keep the selected low bits. If the payload is a power-of-two number of *complete* 16 KiB pages, wrap that page number modulo the page count. For all other sizes use the resulting page directly. Read $FF at any resulting offset beyond the actual end, including missing bytes of a partial page. The fixed first KiB always uses offset zero plus the CPU address. For example, a 65 KiB image exposes just the first 1 KiB of page 4 and returns $FF for page 5. A 5 MiB image loads in full with only its first 4 MiB reachable on the default board. An explicitly selected supported extended board takes precedence and uses its own addressing contract. Payload size alone never creates extra register bits.

### 2.2 Sega header

Look for the complete 16-byte header at $7FF0, $3FF0, then $1FF0 within the payload. This is the project's deterministic lookup order. The signature is “TMR SEGA”, followed by two reserved bytes, a little-endian 16-bit checksum, four packed decimal product digits in bytes 12–13, then a hexadecimal leading product digit and version in byte 14 (high/low nibble). Byte 15 high nibble identifies SMS Japan/export (3/4) or GG Japan/export/international (5/6/7). The low nibble encodes size: A–F mean 8, 16, 32, 48, 64, 128 KiB, and 0–2 mean 256, 512, 1024 KiB. Firmware use varies by revision (§3.1). [ROM header] (single-source).

### 2.3 Sega mapper and cartridge RAM

The three write-only page latches are $FFFD (slot 0 after its fixed KiB), $FFFE (slot 1) and $FFFF (slot 2). $FFFC selects RAM and, on a shift-capable board, page group. The documented 315-5235 reset control is zero and initial pages are 0, 1, 2. The 315-5208 reset is unverified. SRAM capability of the 512 KiB 315-5365 remains open. [Mappers], “Registers”, [Paging chips], [U-0456] (single-source for 315-5235, unknown for the other reset/capability).

| $FFFC bits | Behaviour |
|---|---|
| 1–0 | On the shift-capable 512 KiB board, values 0, 1, 2, 3 select offsets 0, 24, 16, 8 pages respectively. Changing only control leaves the old shift active. The next write to any page register applies the pending shift to all slots together, leaving $0000–$03FF fixed. GPGX updates slot 2 earlier. [Mappers], “ROM bank shifting”, `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:1394-1397,1420-1423` (single-source each). Demo uses shifting only at exactly 512 KiB on its generic board, zero shift otherwise. |
| 2 | Selects one of two 16 KiB SRAM banks for slot 2 only. The upper CPU window always uses SRAM bank zero. [Mappers], “RAM mapping” (single-source) |
| 3 | SRAM aperture at $8000–$BFFF replaces slot 2 ROM while set. ROM page selection is retained. [Mappers], “RAM mapping” (single-source) |
| 4 | Enables cartridge SRAM at $C000–$FFFF. The documented warning concerns electrical contention with console WRAM. [Mappers], “RAM mapping”, [U-0456] (single-source) |
| 5–7 | Bits 5–6 unused. Bit 7 enables writes on certain development media. Demo ROM is immutable. [Mappers], “Registers” and “ROM Write” (single-source) |

**Demo bus contract.** The generic Sega profile supplies 32 KiB of battery SRAM, filled with $FF on first use or restored from its saved contents. A declared board can specify absent SRAM, 8, 16 or 32 KiB. Mirror SRAM byte offsets modulo the installed size, including across both banks on small chips. These defaults and the contention result below are project choices. Evidence for independent WRAM storage and selected-cartridge mapper strobes: `ref: mame@14a711c:src/mame/sega/sms_m.cpp:530-631` (single-source), [U-0441], [U-0456].

* On SMS2 the cartridge participates only with $3E bit 6 clear. On GG it always participates. With cartridge deselected there are no cartridge reads, writes or mapper strobes. With BIOS absent and no selected medium, $0000–$BFFF reads $FF.
* In slot 2, a selected cartridge with control bit 3 set directs reads/writes to its selected SRAM bank. Without fitted SRAM that aperture reads $FF and drops writes. With bit 3 clear it reads the selected ROM page and drops writes.
* In $C000–$FFFF select internal WRAM if $3E bit 4 is clear. Independently select SRAM bank zero if the cart participates, has SRAM and mapper control bit 4 is set. With a single responder, read/write that RAM. With neither, read $FF and drop the storage write. With both, read WRAM and store the byte in both RAMs. This deterministic read priority models an unresolved electrical case.
* At every write, determine storage responders from the **pre-write** state. Store once in each, then latch the value in the selected cartridge only at the four exact addresses $FFFC–$FFFF. This also applies when neither RAM responded. Reads there follow the upper-window rule. Writes at $DFFC–$DFFF can update RAM but never strobe the mapper. WRAM mirrors every 8 KiB, while a 16 KiB SRAM bank distinguishes those two address ranges.

### Other boards (explicit or hash-selected)

| Board | Windows, writes and evidence |
|---|---|
| Codemasters | Three switchable 16 KiB pages, initial 0/1/0. [Mappers] describes writes throughout each slot, including slot 0, where [CM] §2 described a fixed lower 32 KiB (single-source accounts). Demo override uses full-slot writes, including the first KiB. On the 8 KiB SRAM board, a slot 1 write with bit 7 set enables SRAM while preserving the previous slot 1 page. Clearing it selects a new page using low seven bits. The ROM-only profile uses all eight bits. While enabled, $A000–$BFFF reads/writes SRAM and a write there does not change slot 2. $8000–$9FFF still selects slot 2 on writes. MAME preserves slot 1 on enable but uses exact register addresses, while ares changes slot 1 on enable. [Mappers], `ref: ares@99a40a4:ares/ms/cartridge/board/codemasters.cpp:18-58`, `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:346-351,799-827`, [U-0457] (consensus for reset, unknown for write decode and enable side effects) |
| Korean A / B | A fixes pages 0/1 and changes slot 2. Select exact $A000 and initial page 2 provisionally (MAME). ares starts slot 2 at page 0 and accepts the $A000–$BFFF window. B uses $4000 and $8000 for slots 1 and 2 and also accepts Sega $FFFC–$FFFF strobes. `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:389-394,1002-1011`, `ref: ares@99a40a4:ares/ms/cartridge/board/korea.cpp:15-30`, `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:2241-2273` (single-source per variant) |
| MSX/Zemina and Nemesis | Six 8 KiB windows. Provisionally start with consecutive pages 0–5 as in MAME. ares instead starts the four switchable windows at pages 0–3. Writes at $0000, $0001, $0002, $0003 select the windows starting at $8000, $A000, $4000, $6000 respectively. Nemesis fixes the first window at the final page. Nemesis 2 uses the ordinary layout. [Mappers], `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:353-372,881-906`, `ref: ares@99a40a4:ares/ms/cartridge/board/zemina.cpp:18-44` (consensus for window layout, single-source per reset model) |
| 4-Pak | Start with 16 KiB pages 0/1/2. Writes to $3FFE and $7FFF select slots 0 and 1. Slot 2 uses the last $BFFF byte plus the contribution of bits 5–4 of the $3FFE byte (0, 16, 32 or 48 pages). Recalculate it on either $3FFE or $BFFF. The stored contributions start at zero in ares. `ref: ares@99a40a4:ares/ms/cartridge/board/pak4.cpp:19-45`, [U-0446] (single-source) |
| Janggun | First 16 KiB fixed. Four 8 KiB windows begin at $4000/$6000/$8000/$A000, each selected at its base with low six bits. $FFFE/$FFFF select 16 KiB pairs at $4000/$8000 and also reach enabled WRAM. Reports differ on byte reversal for both single- and paired-window writes. [Mappers], [U-0446] (single-source for published map, unknown for reversal) |
| Hi-Com | $FFFF selects a 32 KiB bank for $0000–$7FFF. Provisional selection wraps modulo the number of 32 KiB banks for complete-bank images, page zero at start. Use $FF for missing bytes and $8000–$BFFF. For a partial final bank use the rounded-up bank count and return $FF beyond the payload. MAME instead exposes the first 16 KiB of the image in that last window. `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:981-993`, `ref: ares@99a40a4:ares/ms/cartridge/board/hicom.cpp:13-28` (single-source each) |
| GG 93C46 | Sega page registers plus serial interface at $8000. Writes present chip select, clock, data-in on bits 2, 1, 0. For the explicit profile use $FFFC bit 3 as the window enable and bit 7 to reset the interface. On reads return select on bit 2, one on bit 1, data-out on bit 0 and zero above. MiSTer also responds while chip select is active and returns the previous write's upper bits. [U-0459] (unknown for disputed read gate and bus bits) |

Hap2000, Seo Jin, 188-in-1 and other custom multicarts require separate bus contracts before selection. [U-0446]

## 3. Firmware and cartridge entry

### 3.1 Physical configurations

Image sizes and revision behaviour below come from [BIOS catalogue], its named revision sections and feature table (single-source). MAME lists selectable images for multiple systems including the Brazilian variants. An image size describes the catalogued file. Physical mask-ROM capacity and shipment in a particular board revision need separate identification. `ref: mame@14a711c:src/mame/sega/sms.cpp:1015-1165` (single-source for catalogue associations).

| Family / revision | Image size | Selection and validation |
|---|---|---|
| Mark III | None | Cartridge/card hardware selection. The Japanese SMS instead has an 8 KiB v2.1 BIOS that probes for variation of data lines 2–5 in the first 256 bytes of each slot. |
| M404 and v1.0 prototypes | 8 KiB | M404 uses an older identifier at $7FE0 and a vector check. v1.0 uses the Sega header, region and checksum. |
| Export v1.3 (Snail Maze) | 8 KiB | Probes Card, Cart, Expansion. See below. |
| v2.0 | 8 KiB | Checks for variation in the first 513 bytes. Skips header, region and checksum. |
| v2.4 Hang On/Safari Hunt, v3.4 Hang On, v4.4 Missile Defense 3-D | 128 KiB | Validate signature, export region and checksum. All three mishandle the size-$2 checksum range. Built-in game if no slot qualifies. |
| Export Alex Kidd / Sonic | 128 / 256 KiB | Both validate signature, region and checksum, including size $2. The catalogue places Alex Kidd in late VA3 PAL model 1, most Master System II and the Brazilian revised model 1 sold as Master System II. It places Sonic in Master System II. MacDonald identifies an actual SMS2 running Alex Kidd and an SMS running Snail Maze, without specifying PCB revisions. [CM] §4, lines 263–265 (hw-measured for those hand-offs) |
| Korean Gam*Boy II Alex Kidd | 128 KiB | Accepts a slot with any non-$FF byte among its first 16. |
| GG | None or 1 KiB | The catalogue identifies BIOS-less VA0, early VA1 with the disabling jumper, and later BIOS-equipped units including Majesco. TMSS probes $02 for GG mode, checks the signature, skips region and checksum, and blanks the display on failure. |
| MD with PBC | PLA bootstrap | At cartridge entry the reported values are HL $E001, SP $DFFF and R $04. Stack activity also affects $DFFF and $E000 (the $C000 mirror). The reports differ on the byte left at $C000. [PBC investigation], [U-0442] (single-source for entry values) |

**Export v1.3 only.** The slot probe executes from RAM and expects the cartridge mapper already to expose the header. Search $7FF0, $3FF0, $1FF0. A missing signature advances to the next slot. A wrong region or checksum after a signature produces the software-error screen. For sizes A/B/C/D the checksum covers offsets zero through $1FEF/$3FEF/$7FEF/$BFEF respectively. For E/F/0/1/2 it covers zero through $7FEF and $8000 through the final byte of the declared 64/128/256/512/1024 KiB range. Compare the low 16 bits of the byte sum. The cartridge hand-off saves the memory-control value at $C000. The rest of the CPU and VDP hand-off state needs its own revision-specific evidence. [BIOS catalogue], “US/European BIOS v1.3” (single-source), [CM] §6 lines 437–456 (single-source for shadow).

#### BIOS hash catalogue

Sizes and SHA-256 values were computed from the single uncompressed member of each No-Intro `[BIOS]` archive in the owner's *Sega - Master System - Mark III* and *Sega - Game Gear* sets on 2026-12-07. The final two rows come from the Game Gear set. Both sets list the same TecToy menu digest. The USA prototype title omits its version; its member CRC32 ($72BEC693) identifies v1.0 in the [SMS Power! system ROM index](https://www.smspower.org/Games/SegaMasterSystemRom-SMS).

| §3.1 revision | No-Intro title | Bytes | SHA-256 |
|---|---|---:|---|
| Korean Gam*Boy II Alex Kidd | `[BIOS] Alex Kidd in Miracle World (Korea) (En) (Unl)` | 131072 | `57abf3c00c82a8e042ebeb2bfe412adac9ba005e9009845236390de3ee645248` |
| Export Alex Kidd | `[BIOS] Alex Kidd in Miracle World (USA, Europe, Brazil) (En)` | 131072 | `0c08e17b0ecc3967e1094f12841fdc97fdcbbf986e3bf9a06b35b69e7d95e4cd` |
| Unnamed in §3.1 | `[BIOS] Alex Kidd in Miracle World (World) (Sega Ages)` | 131072 | `aaf39841be10f9cd6908a95a7451c3a0c8ac77125eb412b7a41cad260c888ab5` |
| v2.4 Hang On/Safari Hunt | `[BIOS] Hang On & Safari Hunt (USA, Europe, Brazil) (En) (v2.4)` | 131072 | `e9eb04ec80ded8658f765c4eca75cdbe23cbc7d8fed73f9c3db7a868dbf649ff` |
| v3.4 Hang On | `[BIOS] Hang On (USA, Europe) (v3.4)` | 131072 | `1a73bc6e1a9973b98432774a1480b3ac1259027a97590d5e67d52745159abbbc` |
| v4.4 Missile Defense 3-D | `[BIOS] Missile Defense 3-D (USA, Europe) (v4.4)` | 131072 | `13c0639cc037167f53e6151dbdea013758c3d09a76b064a894bf15c39c0a3897` |
| v2.0 | `[BIOS] Sega Master System (Europe) (v2.0)` | 8192 | `1eb16fc06ceaf05651d7cfd69d1713e6ddccc4349a511f6fd17e037d71f9d85b` |
| Japanese SMS v2.1 | `[BIOS] Sega Master System (Japan) (v2.1)` | 8192 | `67846e26764bd862f19179294347f7353a4166b62ac4198a5ec32933b7da486e` |
| M404 prototype | `[BIOS] Sega Master System (USA) (M404) (Proto)` | 8192 | `2a4371fadb9da65037ccd622adb77fc4c6e9a993ed2034e0e08bc320b4e9b41f` |
| v1.0 prototype | `[BIOS] Sega Master System (USA) (Proto)` | 8192 | `cb01de3464797a77b52e82f5f9b05398540df8c1151d31128d49584028589062` |
| Unnamed in §3.1 | `[BIOS] Sega Master System (USA) (Store Display Unit)` | 16384 | `6f4e6de10f1d07bda695c629c67457bb0248eeb8ffa0c61a2742b8529274de30` |
| Export v1.3 (Snail Maze) | `[BIOS] Sega Master System (USA, Europe) (v1.3)` | 8192 | `477617917a12a30f9f43844909dc2de6e6a617430f5c9a36306c86414a670d50` |
| Export Sonic | `[BIOS] Sonic The Hedgehog (Europe)` | 262144 | `c51ec80b7a609c5ee3d203ceee2b602ae4dfb4479caf15dc1d030c40c0364e93` |
| Unnamed in §3.1 | `[BIOS] TecToy Master System Evolution Menu (Brazil)` | 98304 | `53d247949e2d781d8bb2b219abc5904962a1b68c14fb323ea7cce01a540b5259` |
| GG (TMSS) | `[BIOS] Sega Game Gear (USA)` | 1024 | `8c8a21335038285cfa03dc076100c1f0bfadf3e4ff70796f11f3dfaaab60eee2` |
| Unnamed in §3.1 | `[BIOS] TecToy Master System Evolution Menu (Brazil) (Unl)` | 98304 | `53d247949e2d781d8bb2b219abc5904962a1b68c14fb323ea7cce01a540b5259` |

### 3.2 Direct boot through the first fetch

**Demo policy for both NTSC profiles.** With no supplied BIOS, perform the following once at cold start, before any emulated instruction, I/O strobe, input sampling or raster advance. Cartridge selection and any supplied battery save are inputs to this preset.

1. Select the board (§2.1). On Sega set control to $00, page latches to 0/1/2 and active and pending shifts to zero. Set the latches internally: no CPU writes to $FFFC–$FFFF occur. Linear needs no mapper state.
2. Fill all 8 KiB of internal WRAM with $F0. Set $3E to **$AB on SMS2**, **$A8 on GG**. Then store **$AB at WRAM $C000** on both. Its $E000 alias reads $AB. The memory backing $DFFC–$DFFF and $FFFC–$FFFF still reads $F0. The shadow gives software a cartridge/WRAM/I/O-enabled value to restore after probing. [CM] §4 reports $AB at SMS2 cartridge entry and $A8 on a Majesco GG. The latter is a precedent on a different board. The $F0 fill extends GPGX's choice on Japanese machines to both demos so cold RAM tests are reproducible. `ref: Genesis-Plus-GX@2499cd3:core/genesis.c:342-347`, [U-0441], [U-0447].
3. Set AF to $FFFF, SP to $DFF0. Set PC, BC, DE, HL, IX, IY, all four alternate pairs (including AF′), I, R and WZ to zero. Clear both IFFs, IM, HALT, EI delay, Q, P and pending interrupt state. Choose the zero-fill variant of the [shared Z80 power-on contract][CPU], with the explicit SP override. Sega recommends $DFF0 to GG software, GPGX installs it on direct boot, and MAME's proposed ASIC mechanism is conjectural. A normal CPU reset preserves general registers and SP. Cold silicon and actual BIOS hand-offs are separate observations. [GG], “Hardware precautions”, `ref: Genesis-Plus-GX@2499cd3:core/genesis.c:378-385`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:974-985`, [U-0447].
4. Apply **SMS2 software-start** or **GG power-switch** from [VDP power-on][Vpower]. For SMS2 use Sega's software-start values for R0–RA (SMS manual p. 18). For GG clear R0–R9 including the indeterminate registers and seed RA with $01. The GG manual p. 24 says “1” without giving a byte-wide reset pattern (official wording). $01 is the explicit demo seed. For both, clear VRAM, CRAM, address, access code, read buffer, pending colour byte, H latch and status. Expect the first command byte. Set the running line counter from RA, clear pending IRQs and start at raster line zero, dot zero in the companion's line numbering. All unspecified transient latches and clock phases start clear. The choice of initial raster phase and cold-memory fill remains a project convention. [VDP cold-state ledger][Vcold].
5. Begin with all controls released, Pause armed and $3F at $FF (all inputs). Set PSG tone periods, counters, outputs, noise control, divider phase and latched register to zero, noise shift register to $8000 and all four attenuations to 15. GG routes all channels to both headphone sides ($06 = $FF). Seed GG parallel output latch $7F, direction/control $FF, TX data $00, RX data $FF and serial control/status $00. Disconnected PC inputs are high, unused parallel bit 7 reads zero. On profiles with FM installed, initialize audio control to $00. Both demos have FM absent and use the read rules in §6.2. [U-0444], [U-0449], [U-0458].
6. Release the Z80 for its first opcode fetch at cartridge $0000. The values above describe the instant **before** that fetch increments R or advances any component.

### 3.3 User BIOS boot and paging

**Cold-start project choice (PROFILES1).** Before the first BIOS fetch at PC $0000, set AF and SP to $FFFF and initialize the remaining CPU state as in §3.2 step 3. Zero all 8 KiB of WRAM, including the $C000 shadow. Set $3E to $E0 on BIOS-equipped SMS profiles and $A0 on GG. Clear VDP R0–R9, VRAM and CRAM. Start at line 0, dot 0 with RA and the running count both $00 on SMS or both $01 on GG. The first status read has the revision's idle low bits ($1F on SMS, $10 on GG) and clear interrupt and sprite flags. Which cold values repeat on each physical board remains open ([U-0441], [U-0447], [VDP cold-state ledger][Vcold], unknown).

**Paging project choice (PROFILES1).** A BIOS of at most 16 KiB uses the CPU address as its offset. It only responds within its actual length. Larger SMS images use three independent 16 KiB page latches, initially 0/1/2. The first KiB always uses the CPU address. For the rest of each slot, reduce its selected page modulo the number of pages, counting a partial final page, and keep the low 14 address bits. An offset beyond the image leaves the BIOS undriven. Writes to $FFFD/$FFFE/$FFFF select BIOS pages for slots 0/1/2 only while the BIOS is enabled. Disabling it retains the selections. The cartridge sees the same strobes independently when enabled. Which BIOS boards implement these latches, their reset values and their page-bit wiring remains [U-0441] (unknown).

## 4. Clocks, region and console controls

| Profile | Timing reference | Z80 / pixel clocks | Lines per ordinary frame |
|---|---|---|---|
| NTSC SMS2, SMS1, Japanese SMS, PBC | Demo scheduler 53,693,175 Hz | Divide by 15 / 10 = 3,579,545 / 5,369,317.5 Hz | 262 |
| Twin-ASIC GG | Same demo scheduler. MAME uses 32,215,905 Hz divided by 9 / 6 for the same rates | Sega specifies 3.579545 MHz CPU | 262, native 160 × 144 LCD |
| PAL SMS | 53,203,424 Hz nominal timebase. MAME uses 53,203,425 Hz and suggests rounding in its core accounts for the adjustment | Divide by 15 / 10 | 313 |
| Brazilian PAL-M (Tec Toy Master System and Master System II) | 10,726,834 Hz nominal, MAME uses 10,726,833 for timing | Divide by 3 / 2 | 262 |
| PAL-N (Tec Toy Master System II and Master System III Compact configurations) | 10,746,168 Hz | Divide by 3 / 2 | 313 |

These are scheduler ratios or named configuration values. Actual crystals vary. With the NTSC demo timebase, VDP input is /5, a PSG generator visit /240 and the optional FM sample rate /1080. Each ordinary line spans 342 dots or 228 Z80 clocks. [Clock rates], [VDP] “Raster, counters and interrupts” (single-source for nominal SMS timing), [GG] pp. 9, 33 (official for GG), `ref: mame@14a711c:src/mame/sega/sms.cpp:252-265,748-761,821-836,963-984,1272-1277` (single-source for board configurations).

**Region and TV detection.** Use TH output readback for SMS nationality (§1.3). Native GG supplies region and TV bits in $00. To identify TV timing, count physical lines between successive frame boundaries, or use the discontinuity for the *current* height. In 192-line mode the NTSC V sequence is $00–$DA then $D5–$FF. A single sample greater than $DA is therefore inconclusive. The [companion V-counter table][Vcount] covers PAL, extended modes and the unresolved NTSC 240 case. [CM VDP] §11 (hw-measured on switched SMS2), [GG] pp. 33–34 (official for GG).

**Pause.** Sega describes one NMI per press. The [Z80 NMI contract][NMI] specifies acceptance at an eligible instruction boundary, saving the return PC, clearing IFF1 and vectoring to $0066. **SMS2 demo policy:** latch a pending NMI at the scheduler tick of a released-to-pressed input transition. Process timestamped input in recorded order *before* CPU interrupt acceptance at that tick. A release re-arms without cancelling an already pending NMI. A held press cannot retrigger. A press and release wholly between VBlanks still requests service. This follows the button-level description. MAME instead samples Pause at VBlank end and also samples GG Start there in SMS mode. Use its VBlank sample provisionally for GG SMS mode. Native GG Start is always a polled $00 bit 7 and never causes an NMI. [SMS] “NMI”, [GG] “System control port” (official for button functions), `ref: mame@14a711c:src/devices/video/315_5124.cpp:538-564`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:148-178`, [U-0455] (unknown for physical sampling).

**Reset.** The export SMS1 Reset button is a polled active-low $DD bit 4. SMS2, Mark III, Japanese SMS, GG and PBC lack that SMS button. GG $DD bit 4 is a fixed high read bit. For MD host Reset after cartridge entry, see the [PBC warm-reset policy](pbc.md#power-on-and-cartridge-entry). The physical reset domains remain unresolved. [Reset button], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:458-495`, [U-0448] (single-source for button wiring).

## 5. Game Gear ports

### 5.1 Start and stereo

$00 is read-only. Bits 7, 6, 5 respectively give Start released/pressed (1/0), export/Japan (1/0), PAL/NTSC (1/0). Demo sets unspecified bits 4–0 to zero, so an idle native export NTSC unit reads $C0. [GG] “System control port” (official for bits 7–5), [U-0443] (unknown for low bits).

$06 is write-only. Bits 4, 5, 6, 7 enable tone 0, tone 1, tone 2 and noise on the **left** headphone output. Bits 0, 1, 2, 3 do the same on the **right**. With headphones unplugged the built-in mono speaker mixes all four independently of this mask. Use PSG attenuation to mute a channel on the speaker. [GG] “System control port”, port 06 and supplement C (official for assignment, access and speaker routing).

**Startup and reads are independent.** The [GG] HTML transcription leaves the NOSR enabled value unstarred. The archived Sega *Game Gear Hardware Reference Manual* (Rev1, printed p. 6, PDF SHA-256 `d35106bafdda62ee46d29455e0640ab7db991959c7372571a8f6c250b79082ef`) stars that value as well as the other seven (official table, conflicting transcription). The marking alone does not establish a measured reset byte on the demo board. MacDonald lists $FF as the initial routing byte (single-source). Demo starts with $FF and independently returns $FF on every read, including after writing zero. MAME leaves the read unclaimed on a high bus and MiSTer returns $FF. The wiki port map labels the read column Stereo without specifying the returned bits. Actual read behaviour remains [U-0443]. [GG], [CM] §3 line 178, [GG port map], `ref: mame@14a711c:src/mame/sega/sms.cpp:366-391`, `ref: mister-sms@bb77fbd:rtl/io.vhd:496-506`.

### 5.2 EXT and serial interface

| Port | Access and function |
|---|---|
| $01 | R/W parallel PC6–PC0. An input reads its pin, an output reflects its latch. Bit 7 unspecified. Physical output latch indeterminate on power-on. Disconnected input value in demo is $7F. |
| $02 | R/W. Bits 6–0 select input (1) or output (0) per pin. Bit 7 clear enables falling-edge NMI on PC6 configured as input. Disable then re-enable to arm another interrupt. Sega specifies a one-instruction enable delay. Starts $FF. |
| $03 / $04 | TX buffer R/W, RX buffer read-only. Reading $04 releases the serial receive NMI. |
| $05 | R/W control in bits 7–3. Bits 7–6 select 4800, 2400, 1200, 300 baud in order. Bit 5 enables RX on PC5, bit 4 enables TX on PC4, overriding parallel direction. Bit 3 enables serial receive NMI. Read-only bits 2–0 report framing error, received byte ready, TX buffer full. To use serial NMI, Sega directs software to disable the parallel source by setting $02 bit 7. |

The two request latches feed an inverted OR. A falling PC6 sets the armed parallel latch and NINT resets it. Reception sets the enabled serial latch and reading $04 resets it. While either latch holds /NMI low, setting the other cannot generate another falling edge. Supplement B advises an initial dummy read of $04 if a serial request may already be pending. [GG] “System control port”, supplement B and p. 13 (official for controls and topology). The [link cable] carries 8N1 asynchronous serial, low bit first (single-source). With the disconnected demo at rest, $05 reads $00 from the preset in §3.2. Software-written controls remain visible. Exact flag transitions under transfer and other hardware idle states are [U-0444].

| Port, bit 7 through bit 0 | 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|
| Native GG $DC | PC1 | PC0 | Button 2 | Button 1 | Right | Left | Down | Up |
| Native GG $DD | PC6 | 1 | 1 | 1 | PC5 | PC4 | PC3 | PC2 |

Local controls are active low. [GG] “Joystick I/O”, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:458-469` (single-source for combined EXT readback).

The cartridge mode pin selects SMS compatibility on GG. The handheld retains its own VDP and LCD. The [companion display section][LCD] describes the scaled viewport and the native/compatibility differences. Control-port visibility follows §1.4. The original LCD uses a cold-cathode fluorescent backlight. [GG LCD, specifications](https://www.smspower.org/Development/GGLCD) (single-source).

### 5.3 Linked GG

Number PCs in local register bit order. Wire A bits 0 through 6 to B bits
**2, 3, 0, 1, 5, 4, 6**, respectively. The same permutation applies in
reverse. PC4 TX thus reaches peer PC5 RX and PC6 is a shared wire. Only
pins cross the cable. Each console derives its own /NMI. Cable pinout and
8N1 framing are single-source. Register directions, baud selectors and
the two-latch interrupt circuit are official. All latency, collision and
sampling rules below, including unverified flag and interrupt ties, have
unknown hardware confidence. They define deterministic
linked-model revision 1 under U-0444.
[Gear-to-Gear cable, Pinouts and Hardware](https://www.smspower.org/Development/GearToGearCable),
[system §5.2, Sega system control p. 13 and supplement B](#52-ext-and-serial-interface),
[U-0444](../../unknowns/U-0444-gg-link-port-serial-timing-and-nmi.md)

1. At t, apply accepted pad inputs in order within each seat and pair events at their accepted cuts. Deliver the batch of
   cable levels scheduled for t. Both endpoints see that snapshot for
   input reads, falling-edge detection and any UART samples due at t.
   Preserve the existing local VDP/PSG ties. A CPU read samples the old
   UART registers before same-tick completions. A debugger peek has no
   read-to-clear effects.
2. Collect both CPU strobes and UART deadlines. Apply each seat's register
   effects, then its due receive completion (a new byte survives a
   simultaneous read). On each wire resolve both *final* drivers together:
   undriven is high, any driven low wins, equal drives agree. Batch each
   changed resolved level for delivery at `t + GG_LINK_DELAY_MD_TICKS`.
   Initialize delivered and resolved levels high at cold boot. Revision 1
   sets `GG_LINK_DELAY_MD_TICKS = 1`. This delay is a scheduling
   convention. Swapping the internal traversal order cannot change a read.
3. In parallel mode $02 selects input/output and $01 reads the delivered
   input or the local output latch. Use the same PC readback for the
   $DC/$DD aliases in §5.2. Serial TX overrides PC4 with its driven
   level (idle high), serial RX releases PC5 and reads the delivered
   pin. Preserve the underlying parallel latches across mode switches.
4. Each endpoint frames and samples independently. Use a low start bit,
   eight data bits LSB first and one high stop. For a selected nominal
   baud b, use one revisioned table of nominal dividers and sample phases for all four selectors. Schedule half-bit n at origin + ceil(n × ticks_per_second /
   (2b)), using integer arithmetic. Start RX on a delivered falling edge,
   validate low at half-bit 1, sample data at 3,5,…,17 and stop at 19.
   A false start returns to idle. TX changes on whole-bit boundaries.
   Latch baud for a frame. Carry phase across contiguous TX frames at
   the same rate. Disabling TX aborts transmission and clears its queue.
   Disabling RX aborts the partial frame. Re-enabling RX waits for the
   next fall.
5. Keep a TX holding byte and separate shifter. A $03 write always updates
   register readback. With TX enabled and a free holding slot it also queues
   that byte. Ignore enqueue while full. An idle enabled shifter takes a
   queued byte at the same tick after the strobe, clearing full and starting
   the frame. Disabled writes only affect readback. At stop-bit sample,
   replace the RX byte (including on overrun), set ready, and set error to
   the sampled stop-bit failure. Initialize RX readback to $FF. A consuming
   $04 read returns the latched byte and clears ready, error and the
   serial request. Clearing error on this read is an independent hypothesis
   ([HACK-0014](../../hacks/HACK-0014-gg-rx-error-clear.md)). With it disabled,
   retain error until the next receive completion or reset. $05 reads controls plus error/ready/full in bits 2/1/0.
6. Apply Sega's inverted OR once per seat after all clears and sets.
   Disabling parallel NMI via $02.D7 resets its request (NINT). A
   disable→enable transition arms PC6 after the next complete Z80
   instruction following the enabling instruction. Accept a delivered
   high→low on a previously armed input, consume the arm, and hold the
   request until reset. A coincident disable takes precedence there.
   A receive completion with committed $05.D3 set asserts the serial
   request even on a simultaneous $04 read. Clearing D3 masks future
   sets; $04 releases the held request. Compare old and settled /NMI:
   only high→low advances the local edge ID. A held source masks a second
   edge, including a handoff between sources at the same tick. The CPU
   samples only edges committed *before* its sample tick ([ADR-0002 §3.6](../../adr/0002-timebase-and-scheduling.md)).
   Native Start retains its polled behaviour.

## 6. Sound integration

### 6.1 PSG

Writes throughout $40–$7F feed PSG data on both demos. Use the [shared PSG spec][PSG] for the tone, volume and noise registers. The Sega reference oscillator visits each channel every 16 input clocks. At period zero it toggles each visit. Filtering leaves the half-amplitude baseband component, and rate-3 noise still receives tone 2 rising edges. [PSG] “Tone channels” and “Noise channel” (consensus for the modeled Sega reference).

The Genesis noise measurement supports a 16-stage right shift with white feedback from bits 0 and 3 and periodic feedback from bit 0. **Demo policy** uses that Sega variant on SMS2/GG. Discrete TI models include 15-stage variants and the SN76489 versus SN76489A output-stage difference remains unresolved. [PSG] “Variants and clocks”, [U-0290](../../unknowns/U-0290-psg-sn76489-vs-sn76489a-noise-output-stage.md) (hw-measured for the cited captures). MAME initializes discrete TI attenuation to zero and limits its startup evidence to the tested parts. The shared PSG spec records a conflicting report of variable discrete-chip startup. `ref: mame@14a711c:src/devices/sound/sn76496.cpp:238-253` (single-source). GG power-on silence is official ([GG] PSG manual). The MD 315-5313A latch-3 report is specific to that chip. §3.2 and [U-0458] specify how to obtain repeatable SMS/GG startup phase and silence. `ref: Genesis-Plus-GX@2499cd3:core/sound/psg.c:119-140` (single-source).

### 6.2 FM control and detection

| Configuration | Port effects |
|---|---|
| Japanese SMS with built-in YM2413 | $F0/$F1 write address/data. $F2 low bits (binary) select PSG only (00), FM only (01), mute both (10), mix both (11). Reads return the latch in bits 1–0, zero in 4–2 and C-Sync counter bits 11, 7, 3 in bits 7, 6, 5. [Audio control], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:360-409` (consensus for routing, single-source for counter wiring). Physical sync edge/reset in [U-0445]. |
| Mark III with external FM unit | $F0/$F1 write address/data. $F2 bit 0 switches between PSG and FM, bit 1 has no routing effect. Add-on readback and analogue mixing are [U-0449]. [Audio control] (single-source) |
| Export SMS2, FM absent | **Demo policy:** writes to $F0–$F2 do nothing. $F2 reads the even pad port ($DC) with controller I/O enabled, $FF with $3E bit 2 set. Derived from [CM] §§3–4 and 7, lines 160–175, 281–283, 492–494 (single-source). [Audio control] instead reports low bits binary 10 on non-Japanese SMS without FM. No board-specific reconciliation: [U-0449]. |
| Export SMS1, FM absent | Same pad mirror with I/O on. With I/O off use last fetch for the immediate port read per [CM] §4 lines 281–283. GPGX starts the export FM-absent result at $FF and leaves it there with I/O off, including on SMS1. `ref: Genesis-Plus-GX@2499cd3:core/memz80.c:610-626` (single-source each), [U-0440], [U-0449]. |
| GG and the MD/PBC tested by MacDonald, FM absent | $F2 is outside their four exact pad ports. It reads $FF regardless of the controller gate, and writes have no effect. [CM] §3 lines 189–192, 206–209, 240–243 (single-source) |
| Bare Mark III | The unclaimed even peripheral offset reads the pad. An installed expansion can claim it (§1.4). [Audio control], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:735-760` (consensus) |

On consoles with $3E, FM probing software saves the slot shadow at $C000, writes the control value with bit 2 set to hide pad aliases, writes alternating 0 and 1 to $F2 and compares the low three bits on each read. It restores the saved $3E value after probing. [FM detection], [CM] §7 (single-source for procedure).

## 7. Peripheral interface

| Device | Software-visible behaviour and limits |
|---|---|
| Two-button pad | DE-9 pins 1–4 carry Up/Down/Left/Right, 5 is supply, 6 is TL/button 1, 7 TH, 8 ground, 9 TR/button 2. A passive pad grounds pressed signals and leaves TH unused. [Peripheral ports], [CM] §4 (consensus) |
| Light Phaser | Trigger is active-low TL. Sega directs software to poll for the falling TH sensor pulse (about 20–30 µs) and read $7F during the pulse. The demo reads live V at $7E and the last encoded H at $7F. In normal NTSC 192-line timing H advances through $00–$93 then $E9–$FF. Sensor delays and the external capture edge are independent of the software-driven edge in §1.3. [SMS] “How the gun works” (official for polling), [VDP H counter][H], [U-0450] (unknown for sensor propagation) |
| Paddle HPD-200 | The Japanese paddle alternates the low and high nibbles on the four direction pins, identifies them with TR and uses TL for fire. TH is disconnected. Some export software strobes TH for a hypothetical export device. The physical nibble rate remains open. [Paddle], `ref: mame@14a711c:src/devices/bus/sms_ctrl/paddle.cpp:14-33,88-94`, [U-0451] (single-source for physical protocol) |
| Trackball programming sequence | Start with STROBE high. Drive it low, wait 80 µs and read nibble 1. Drive high, low, then high, waiting 40 µs before each of reads 2–4. Sega does not identify the retail device or specify its idle timeout here. [SMS] p. 26 (official for software waits), [U-0452] |
| Sports Pad | The US pad steps through X high, X low, Y high, Y low on TH transitions. Two buttons use TL/TR. MAME estimates a 512-Z80-clock idle timeout (about 143 µs NTSC), ares uses 60 µs, and GPGX has no timeout. The Japanese SP-500 has a separate free-running protocol. [U-0452] (single-source per implementation) |
| 3D glasses | The SMS1 card adaptor observes $FFF8–$FFFB writes. The Japanese console has the shutter jack built in. Bit 0 selects right (0) or left (1) and enabled WRAM also stores the write. Reads normally see RAM. Optical response delay remains open. [3D glasses], [CM] §2 lines 80–98, [U-0453] (single-source for polarity) |
| Rapid Fire | The external unit gates TL and TR with independently drifting RC oscillators. MAME approximates ten transitions per second (100 ms per transition, five full cycles per second). Japanese SMS built-in Rapid instead uses C-Sync division, modeled as a toggle every 256 pulses and an LED transition every 2048. `ref: mame@14a711c:src/devices/bus/sms_ctrl/rfu.cpp:17-29,116-120`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:181-242`, [U-0453] (single-source) |

## 8. Test expectations

**Project-policy checks** can use generated inputs. They require no commercial media.

| Exercise | Expected result |
|---|---|
| Direct boot both profiles | Before first fetch check both CPU register sets, mapper pages, WRAM $C000/$E000 and the four unmodified WRAM aliases against §3.2. |
| Load a raw 16 KiB image with 512 additional bytes | Linear. The tail remains readable beginning at $4000, the first absent byte reads $FF. Apparent bank-write instructions elsewhere do not change selection. |
| Disable cart, write $FFFF, then enable cart on SMS2 | Enabled WRAM records the write, slot 2 keeps its page. Repeat with cart enabled and WRAM disabled: the mapper now changes while WRAM keeps the previous value. |
| Select upper SRAM while WRAM is enabled | Seed distinct bytes in each first. The read returns WRAM, the next store updates both. A control write disabling upper SRAM still stores into the previously selected RAMs. |
| Toggle TH low/high via $3F with no peripheral | Capture H at the rising transition. Later $7F reads stay fixed while $7E advances. A held-low external TR does not override configured high TR output readback on SMS2. |
| Press/release Pause entirely between VBlanks | SMS2 receives one NMI. Native GG Start only changes $00 bit 7. |
| Disable stereo routes and probe $F2 | Native GG reads $FF at $06 after writing zero, headphones are muted and mono speaker mix is unaffected. On SMS2, press Up with I/O enabled: $F2 bit 0 goes low, then reads high with I/O disabled. |

External diagnostics provide **single-source** expectations unless an exact version, board and result have a published run. ZEXALL-SMS exercises CPU results, including the 16-bit arithmetic groups in the [pinned subtests](https://github.com/maxim-zhao/zexall-sms/blob/8bfcd2ca594fa95c8dd7be33da64043b706e5480/source/zexall.sms.asm#L620-L670). FluBBa's [VDP mirror tests](https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md#L115-L122) distinguish the data, control and counter ports. sverx's [system information screen](https://github.com/sverx/SMSTestSuite/blob/985bc04fef6f3dc3c3450fbc84242676f241d316/main.c#L1543-L1574) reports machine capabilities and is an interactive diagnostic. [SMSmemtest](https://github.com/sverx/SMSmemtest), the [GG PSG tool](https://www.smspower.org/Homebrew/SN76489TestRom-GG) and [YM2413 tool](https://www.smspower.org/Homebrew/YM2413TestRom-SMS) support manual memory and audio comparisons.

## Evidence and open questions

Hardware evidence uses the project labels official, hw-measured, consensus, single-source and unknown. Each label applies to the observation and board identified with it. The linked ledger entries give competing observations, provisional choices and the measurement needed for each unresolved case. VDP timing and cold-state links below are pinned to the companion PR revision used for this draft.

[CM]: https://www.smspower.org/uploads/Development/smstech-20021112.txt
[CM VDP]: https://www.smspower.org/uploads/Development/msvdp-20021112.txt
[GG]: https://www.smspower.org/Development/GGOfficialDocs
[SMS]: https://www.smspower.org/Development/SMSOfficialDocs
[Mappers]: https://www.smspower.org/Development/Mappers
[Paging chips]: https://www.smspower.org/Development/SMSPagingChips
[Port 3E]: https://www.smspower.org/Development/Port3E
[Peripheral ports]: https://www.smspower.org/Development/PeripheralPorts
[ROM header]: https://www.smspower.org/Development/ROMHeader
[BIOS catalogue]: https://www.smspower.org/Development/BIOSes
[PBC investigation]: https://www.smspower.org/forums/14084-PowerBaseConverterInfo
[Clock rates]: https://www.smspower.org/Development/ClockRate
[Reset button]: https://www.smspower.org/Development/ResetButton
[GG port map]: https://www.smspower.org/Development/IOPortMapGG
[link cable]: https://www.smspower.org/Development/GearToGearCable
[Audio control]: https://www.smspower.org/Development/AudioControlPort
[FM detection]: https://www.smspower.org/Development/FMChipDetection
[Paddle]: https://www.smspower.org/Development/Paddle
[3D glasses]: https://www.smspower.org/Development/3DGlasses
[CPU]: ../md/crates/top-z80/src/lib.rs#12-reset-and-power-on-state
[NMI]: ../md/crates/top-z80/src/lib.rs#72-non-maskable-interrupt-nmi
[PSG]: ../../../crates/top-psg/src/lib.rs

[U-0440]: ../../unknowns/U-0440-sms-port-open-bus-and-3f-readback.md
[U-0441]: ../../unknowns/U-0441-sms-port-3e-bits-0-1-and-slot-priority.md
[U-0442]: ../../unknowns/U-0442-sms-md-pbc-slot-and-port-decoding.md
[U-0443]: ../../unknowns/U-0443-gg-port-00-unused-bits-and-sms-mode-ports.md
[U-0444]: ../../unknowns/U-0444-gg-link-port-serial-timing-and-nmi.md
[U-0445]: ../../unknowns/U-0445-smsj-port-f2-csync-counter-timing.md
[U-0446]: ../../unknowns/U-0446-sms-janggun-mapper-bank-and-reversal-bits.md
[U-0447]: ../../unknowns/U-0447-sms-poweron-ram-pattern-and-biosless-sp-init.md
[U-0448]: ../../unknowns/U-0448-sms-reset-line-scope-and-cart-mapper-reset.md
[U-0449]: ../../unknowns/U-0449-sms-fm-unit-f2-readback-and-mute-routing.md
[U-0450]: ../../unknowns/U-0450-sms-light-phaser-th-latch-edge-and-offset.md
[U-0451]: ../../unknowns/U-0451-sms-paddle-hpd200-export-vs-japan-timing.md
[U-0452]: ../../unknowns/U-0452-sms-sports-pad-timeout-and-jp-protocol.md
[U-0453]: ../../unknowns/U-0453-sms-3d-glasses-and-rapid-fire-timing.md
[U-0454]: ../../unknowns/U-0454-sms-tr-output-readback-jp-gg-pbc.md
[U-0455]: ../../unknowns/U-0455-sms-pause-nmi-vdp-sampling-timing.md
[U-0456]: ../../unknowns/U-0456-sms-sega-mapper-5208-reset-shift-contention.md
[U-0457]: ../../unknowns/U-0457-sms-codemasters-mapper-decode-mask.md
[U-0458]: ../../unknowns/U-0458-sms-gg-psg-cold-latch-and-phase.md
[U-0459]: ../../unknowns/U-0459-gg-93c46-eeprom-gate-and-readback.md
[VDP]: vdp.md
[H]: vdp.md#h-counter-at-7f-and-th
[Vpower]: vdp.md#power-on-state
[Vcold]: ../../unknowns/U-0403-sms-vdp-cold-power.md
[Vcount]: vdp.md#v-counter-at-7e
[LCD]: vdp.md#colour-and-the-handheld-display
