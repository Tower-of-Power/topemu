<!-- SPDX-License-Identifier: MPL-2.0 -->
# Master System and Game Gear video display processor

Draft behaviour spec for M-SMS, prior discussion. Clean-room research by Codex, 2026-12-07. Implementation is a separate assignment. Evidence labels apply to the claims in the same paragraph or table row. Hexadecimal numbers carry a dollar prefix, except in tables explicitly headed “hex”.

**Identify the silicon first.** SMS1 here means 315-5124 (including Mark III). SMS2 means 315-5246, also installed in some later Master System model 1 consoles. On twin-ASIC Game Gear boards, IC2 **315-5377** is the VDP and IC3 **315-5378A** is the system-control ASIC. The VA1 one-chip design integrates CPU, VDP and system control. A Game Gear running an SMS cartridge still uses its own video hardware. [CM] §1 and [Revisions] (`single-source` for SMS revisions), Sega [*Game Gear EU Maintenance Manual*][GG parts] §§7-2, 7-3 and [*Service Manual Game Gear VA1*][GG VA1], “Comparison with another model” (`official`).

## Z80 ports and byte transfers

| Port | Read | Write | Evidence |
|---|---|---|---|
| $BE | Return data buffer, then fetch next VRAM byte | Send data to VRAM or CRAM | [SMS] pp. 12–14, [GG] pp. 16–20 (`official` for port assignments), [CM] §3 (`single-source` for buffering) |
| $BF | Sample status and acknowledge VDP interrupts | First or second command byte | [SMS] pp. 12–14, [GG] pp. 16–17 (`official`) |
| $7E / $7F | Live V / latched H respectively | PSG data on either port | [CM] §§2, 11 (`single-source`), [GG] pp. 33–35 (`official` for GG) |

The system spec in prior discussion owns address decoding, mirrors, PSG routing and the external TH pin levels. This spec starts at the decoded $BE/$BF accesses, $7E/$7F reads and TH input to the VDP latch. A counter read leaves the command pair alone. [CM] §§2–3, [Test] mirror and latch cases (`single-source`).

A command is little-endian. The first write replaces address bits 7–0 immediately, retaining the old high address and access code. The second replaces address bits 13–8 with its low six bits and selects the operation with bits 7–6. After either a complete command, a status read, or **any** data access, the next control write starts a new pair. Aborting a pair leaves the first byte's address change in effect. There is one 14-bit address shared by VRAM reads, VRAM writes and CRAM writes. After $3FFF comes $0000. CRAM aliases this address through its own smaller decoder. [GG] pp. 17–20 (`official` for phase reset), [CM] §3, [Port-A], [Port-M] (`consensus` for side effects).

| Second byte D7–6 | On command completion | Destination of subsequent data write |
|---|---|---|
| 00 | Fetch VRAM at the new address into the buffer and advance one byte | VRAM, already at the next address |
| 01 | Set address for writing, leave buffer intact | VRAM |
| 10 | First byte is register data. Low nibble of second byte selects R0–RF. D5–4 do not participate in register selection, but still enter the address | VRAM |
| 11 | Set colour address, leave buffer intact | CRAM |

Table evidence: [SMS] pp. 12–13 (`official` for the four operations), [CM] §3, [Port-A], [Port-M] (`consensus` for prefetch, register select and subsequent data destination). Every data read returns the **old** buffer, initiates a VRAM read at the current address and increments once, whatever the code. A correctly spaced read command therefore needs no dummy read. A data write advances once. On SMS it loads the **full CPU byte** into the read buffer, even when CRAM discards its high bits. A subsequent read can echo that byte. There is no port operation for reading a palette entry. [CM] §§3, 5, [Port-A], [Port-M] (`consensus` for SMS). On native GG the echo after an odd colour commit is disputed. The demo uses a separate colour latch and echoes the last CPU data byte. [U-0409].

## Registers and mode selection

Registers are write-only. In the table, “unused” means no documented video function in the specified mode. Sega's recommended initialization sets several such bits to one. The 315-5124 has real address-mask bits in some of those positions. [SMS] pp. 12–18, appendix A (`official` for programming values), [Regs], [Masks] (`single-source` for individual gates).

| Register | Mode 4 behaviour on SMS1, SMS2 and GG unless qualified | Source and confidence |
|---|---|---|
| R0 | D7 inhibits vertical scrolling in the right eight tile columns. D6 inhibits horizontal scrolling in the top 16 lines. D5 covers the left eight pixels with backdrop. D4 enables line IRQ. D3 shifts all sprites left eight dots. D2 selects Mode 4. D1 is M2. D0 is external sync, normally zero. MacDonald reports monochrome/lost sync with D0 set on SMS and no visible D0 or D5 effect on the GG LCD. D6's locked strip is outside the native GG window, and works in GG SMS mode. | [SMS] p. 15, [GG] p. 21 (`official`), [CM] §7, [GGVDP] (`single-source` for exceptions) |
| R1 | D7 unused on these Sega VDPs (TI uses it for RAM size). D6 enables display, zero outputs backdrop. D5 enables frame IRQ. D4 is M1 and D3 is M3. D2 unused. D1 selects tall sprites and D0 magnification. | [SMS] p. 15, [GG] p. 21, [TI] §2.2.2 (`official` for documented controls), [CM] §§6–7, 10 (`single-source` for reserved bits and zoom) |
| R2 | D7–4 unused. At 192 lines D3–1 select A13–11 of the name table base. On SMS1, D0 gates A10 of the name fetch: clearing it makes rows 16–27 repeat rows 0–11. SMS2/GG ignore D0. At an extended height D3–2 select the 4 KiB page and the table begins at offset $0700. D1–0 are unused there. | [SMS] p. 16 (`official` for ordinary base), [CM] §7, [Map-A], [Masks] (`consensus` for the SMS1 fold and extended base) |
| R3 | The proposed SMS1 model uses D7–0 to mask tile-number bits 8–1 on the fetch for **planes 0 and 1**. A clear gate forces the corresponding bit to zero. SMS2/GG ignore the byte in Mode 4. | [Regs], [Masks] (`single-source`) |
| R4 | The proposed SMS1 model uses D2–0 to mask tile-number bits 8–6 for **planes 2 and 3**. D7–3 unused. SMS2/GG ignore the byte in Mode 4. | [Regs], [Masks] (`single-source`) |
| R5 | D6–1 select sprite attribute table (SAT) base A13–8. D7 unused. SMS1 D0 gates A7 of the X/pattern fetch, so clearing it fetches that pair from the lower half of the SAT. SMS2/GG ignore D0. | [SMS] p. 16 (`official` for base), [Regs] (`single-source` for masking) |
| R6 | D2 supplies bit 8 of the sprite pattern number. SMS1 D1–0 gate its bits 7–6, respectively. SMS2/GG ignore D1–0. D7–3 unused. | [SMS] p. 17 (`official` for bank), [Regs] (`single-source` for masking) |
| R7 | D3–0 choose the backdrop in the sprite palette, entry $10 + nibble. D7–4 unused in Mode 4. | [SMS] p. 17, [GG] p. 23 (`official`) |
| R8 / R9 | All eight bits specify horizontal / vertical displacement in pixels. Each has its own sampling time below. | [SMS] p. 17, [GG] p. 24 (`official`) |
| RA | All eight bits specify the line-counter reload value. | [SMS] p. 18, [GG] p. 24 (`official`) |
| RB–RF | No documented register or visible register-write effect. The code-10 command still sets the port address. | [GG] p. 17 (`official` for register range), [CM] §3, [Test] “Unused regs” (`single-source` for side effects) |

**SMS1 address-mask divergence.** [CM] §7 lists R3/R4 as inert in Mode 4 and lists the low bits of R5/R6 as unused. Its R2 description explicitly makes an exception for SMS1. The diagrams in [Regs] assign them the gates shown above, and MacDonald’s later note there still calls for tests. The pinned models support the R2 fold. The wiki and [Masks] specify the R3/R4 plane pairs here. Their SMS1 silicon behaviour remains [U-0408]. Both demo VDPs ignore these R3/R4 gates in Mode 4. [Regs], [Masks] (`single-source` for the plane masks).

### Legacy graphics (M4 clear)

Names below follow TI. The numbers follow MacDonald (Graphics I = 0, Text = 1). The SMS Power! wiki also uses the MSX numbering Text = 0, Graphics I = 1. Read the bits left to right as **R1.D3, R0.D1, R1.D4**. The SMS register table above uses M3, M2, M1. TI calls the same positions M2, M3, M1 in the [discrete VDP](../sg1000/vdp.md#pattern-plane). All three Sega families generate the four standard modes. [TI] §§2.2, 2.4 (`official` for the parent chip), [CM] §§6, 14 and [Modes] (`single-source` for Sega mode decode).

| R1.D3 R0.D1 R1.D4 | Mode | Background and sprite behaviour | Evidence |
|---|---|---|---|
| 000 | Graphics I | 32 × 24 names. Each selects an 8 × 8 one-bit pattern. Groups of eight pattern numbers share a colour byte, foreground in its high nibble and background in its low nibble. Sprites enabled. | [TI] §2.4.1 (`official`), [CM] §6 (`single-source` on Sega) |
| 001 | Text | 40 × 24 names, six leftmost pattern bits on each of eight rows. The 240-pixel text field leaves horizontal margins. R7 high/low nibbles select the global foreground/background. No sprites. | [TI] §2.4.4 (`official`), [CM] §6 (`single-source` on Sega) |
| 010 | Graphics II | 32 × 24 names. Each third of the picture (64 lines) can select a separate 256-pattern page. Each eight-pixel pattern row gets its own colour byte. Sprites enabled. | [TI] §2.4.2 (`official`), [CM] §6 (`single-source` on Sega) |
| 100 | Multicolour | 32 × 24 names divide into 4 × 4 solid blocks. One byte supplies left/right colour nibbles. Within a pattern, the byte index is (screen line divided by four) modulo eight. Sprites enabled. | [TI] §2.4.3 (`official`), [CM] §6 (`single-source` on Sega) |

In standard TI modes, R2 D3–0 select name base A13–10. R3 supplies colour base A13–6 in Graphics I. R4 D2–0 select pattern base A13–11 in Graphics I, Text and Multicolour. In Graphics II, R3 D7 and R4 D2 select A13 independently for the colour and pattern tables. The ordinary full-size layout sets the lower seven R3 bits and lower two R4 bits to one. R5 D6–0 select SAT A13–7, R6 D2–0 select sprite patterns A13–11. R7 low is the backdrop, high is used for text. Scroll registers have no normal TI scroll function. R0.D3 can still shift sprites left eight on Sega. Undocumented masks and mixed modes are tracked in [U-0408]. [TI] §§2.2.3–9, 3.2 (`official`), [CM] §§7, 15 (`single-source` for Sega differences).

A legacy SAT has 32 four-byte records (Y, X, pattern, colour/early clock). At most four sprites occupy a line. Stored Y is one less than the first line and $D0 ends the list. The colour nibble is uniform for all set pattern bits. Colour zero is transparent. The record's D7 shifts that sprite left 32, distinct from the Sega global shift. R1.D1 selects 8 × 8 or 16 × 16, D0 doubles the dimensions. In 16 × 16 the aligned four pattern indices run top-left, bottom-left, top-right, bottom-right. On TI silicon, overlapping set pattern bits can flag a collision even for transparent-colour sprites or sprites outside the screen. Whether Sega reproduces those cases in legacy modes is [U-0406]. TI reports the first excluded fifth sprite's number in status D4–0. See the status section for the distinction on Sega. [TI] §§2.3, 2.4.5 (`official`), [Legacy] (`single-source` on Sega).

**Legacy palette.** SMS1 and SMS2 map legacy indices 0–F to the following SMS RGB codes in hex: 00, 00, 08, 0C, 10, 30, 01, 3C, 02, 03, 05, 0F, 04, 33, 15, 3F. Index 0 has transparency/backdrop semantics. CRAM writes can prepare a later Mode 4 palette without changing these fixed colours. On GG, MacDonald reports that background and sprites use programmable CRAM entries $10–1F in both cartridge modes and require palette initialization. Thus a black picture is compatible with working legacy rendering. The demo uses the programmable GG palette. The fixed-palette GG model and a distinguishing test are in [U-0404]. [Pal], [Palette-M], [Palette-A] (`consensus` for the SMS map), [CM] §14, [GGVDP], [GGcol] (`single-source` for GG routing).

### Mode 4 height (M4 set)

| M3 M2 M1 | SMS1 | SMS2 | Game Gear |
|---|---|---|---|
| 000, 010, 100 | 192 | 192 | 192-line source |
| 001, 101 | Invalid text | Invalid text | Invalid text |
| 011 | Invalid text | 224 | Extended table/sprite rules, fixed LCD size |
| 110 | 192 | 240 on PAL. NTSC exception below | 240 selection has no usable LCD picture |
| 111 | Invalid text | 192 | 192-line source |

[Modes], *Franky* p. 20 ([Later CM]) (`single-source` for the decode), Bock's console runs [Vtest] (`hw-measured` for SMS1 retaining 192-line counter timing and NTSC SMS2 failing to display stable 240). The early [CM] §6 lists all SMS1 combinations as Mode 4. The later description gives a text-like CRAM picture with repeated glyphs and scroll confined to cells for the invalid selection. Exact mixed-mode fetches and sprite behaviour are [U-0408] (`unknown`). GG's extended table behaviour does not enlarge its physical LCD. [CM] §§6, 14, [LCD] (`single-source`).

## Mode 4 picture and sprites

A 192-line picture shows 32 × 24 tiles from a 32 × 28 name table. The taller pictures use a 32 × 32 table. Entries are little-endian words in row-major order. Bits 8–0 select one of 512 patterns, D9 reverses X, D10 reverses Y, D11 selects the palette and D12 gives an opaque tile pixel priority over sprites. D15–13 are stored in VRAM and ignored by the renderer. Each pattern is 32 bytes. Row r starts at byte 4r, with planes from least to most significant. Bit 7 is the left pixel. Tables and patterns share the same 16 KiB, so a table placed over patterns consumes those bytes. [SMS] pp. 6–11, [GG] pp. 26–29 (`official` for base layout), [CM] §§8–9, [Map-A], [Masks] (`consensus` for extended dimensions and fields).

Increasing R8 moves the picture **right**. The first complete column is number −floor(R8/8) modulo 32, starting at output X = R8 modulo 8. Increasing R9 moves the picture **up**. The source row for line y is (y + sampled R9) modulo 224 in 192-line mode or modulo 256 in extended modes. The horizontal lock applies to screen lines 0–15. The vertical lock forces Y displacement to zero for the last eight rendered tile columns. **Demo implementation choice.** Count columns from the first complete, fine-displaced column. [CM] §9 and [Masks] use the rendered column index. [Map-A] compares the horizontally scrolled coordinate. The models differ with R8 nonzero. The exact lock boundary remains [U-0407] (`single-source` for each model). On SMS, R0.D5 replaces the final background and sprite pixels at X = 0–7 with the R7 backdrop. Sega illustrates a sprite at X = 0 disappearing into the blanked column. [SMS] pp. 7–8, 15 (`official`). With the mask off and fine X nonzero, the exposed 1–7 pixels do not wrap the previous tile into view. Their colour source is [U-0407]. [SMS] pp. 7–8, 15–17 (`official` for locks, mask and direction), [CM] §9, [Masks], [Seam] (`single-source` for fine-scroll edges).

R8 is sampled once per line, so a raster split depends on which side of that line's latch a port write reaches. [GG] pp. 24–25 gives H = $F4 (`official` for GG). [Test] places the SMS sampling boundary between dot clocks −18 and −17 (H = $F3), and on MD between −15 and −14 ($F5/$F6) in its own clock convention (`single-source`). R9 is frame-latched. Sega identifies the pre-active line (internal line 511 on GG). A write during the active period, even with display switched off, does not scroll the lower part of that frame. [SMS] p. 17, [GG] p. 24 (`official`), [CM] §9 (`single-source` for forced blank). Write/read coincidences within a dot remain [U-0401].

The SAT describes 64 sprites. Bytes $00–3F hold Y in SAT order, $40–7F are unused by the normal layout, and $80 + 2n / $81 + 2n hold sprite n's X and pattern. A stored Y of zero starts on line 1, $FF starts on line 0. Only the 192-line mode interprets $D0 as a terminator. At extended heights it is an ordinary Y. Sprites clip at the left/right boundaries with no horizontal wrap. In tall mode the upper tile number is made even and the lower tile is the next one. Sprite colour comes from the second palette, and pixel code 0 is transparent. [SMS] pp. 7–9, [GG] pp. 30–33 (`official` for ordinary layout), [CM] §10, [Sprites-A], [Sprites-M] (`consensus` for terminator and tall pattern pair).

For each upcoming line, take the first eight Y matches in SAT order. A ninth match causes overflow regardless of its X or pattern opacity. The lowest SAT number wins sprite-to-sprite priority. Two nonzero sprite pixels at the same dot cause collision even when hidden behind a priority tile. The ninth excluded sprite cannot collide. A zero background pattern code lets a sprite show through even on a priority tile. If no sprite covers it, the background still displays entry zero of its selected palette. [SMS] pp. 7–9, [GG] pp. 16, 29–33 (`official` for display priority and flags), [CM] §10, [Test] sprite cases (`single-source` for edge cases).

| R1.D0 set | Effect on selected scanline slots | Example with 8 × 16 source |
|---|---|---|
| SMS1 | All selected sprites double vertically. Horizontal width for fewer than eight matches is disputed. | 8 × 32 or 16 × 32 according to the disputed selection rule |
| SMS2 and GG | All selected sprites double both ways, up to eight | 16 × 32 throughout |
| MD in PBC | Zoom bit has no effect | 8 × 16 throughout |

[CM] §10, [Regs] R1.D0 and [Zoom] describe the SMS2/GG and MD rows (`single-source`). **SMS1 divergence.** For N matches in SAT order (1–8), MacDonald describes the first four as double-width. The later forum reply applies that rule even at low occupancy. The register wiki instead widens the first max(0, N−4). They agree at N=8. After detecting vertical zoom, sverx places two solid sprites on the same line at X=0 and 15. A collision requires sprite 0 to reach X=15. The detector classifies no collision as partial zoom (SMS1) and collision as full (SMS2/GG). This discriminates the rules at N=2, but the code supplies neither a hardware run nor the widths at N=1…8. [CM] §10, [Zoom], [Regs], [ZoomTest] (`single-source` for each account and test expectation), [U-0410] (`unknown` for the SMS1 width rule).

## Raster, counters and interrupts

Use a dot coordinate for video events and a Z80 bus-strobe time for port accesses. A line has 342 dots, 171 pairs of dots and 228 Z80 T-states. Thus two CPU clocks span three dots. On a 10.738635 MHz NTSC master clock the dot divider is two and the CPU divider three. A whole-line renderer cannot resolve a collision first appearing mid-line, a palette change between adjacent pixels, or a write straddling the R8 latch. [GG] p. 33 (`official`), [Clock], [Test] collision and scroll tests (`single-source` for NTSC clock configuration and test phases).

### V counter at $7E

Count physical lines from zero at the first active line. Each range is **inclusive**, in temporal order, including repeated values. The physical indices mark the first line of each new range. These are counts of the source raster, including the lines outside the handheld window. [CM] §11 reports checks on an NTSC SMS2 fitted with a PAL/NTSC switch. [Vtest] adds Bock's console runs. [GG] p. 34 independently documents the normal GG sequence.

| Region and selected height | Physical line at start of each range (decimal) | V values (hex) | Frame length and evidence |
|---|---|---|---|
| NTSC 192 | 0, 219 | 00–DA, D5–FF | 262. SMS1/SMS2 and normal GG. [CM] §11, [Vtest] (`hw-measured`), [GG] (`official` for GG) |
| NTSC 224 | 0, 235 | 00–EA, E5–FF | 262. SMS2 extended mode. [CM] §11 (`hw-measured` on switched SMS2) |
| NTSC 240 selection | 0, 256 | 00–FF, 00–06 as published | Unstable NTSC output. These inclusive ranges count **263**. A fixed 262-line low-byte model instead ends at 05. No verified final line or stable 240-line frame contract. [CM] §11, [Vtest], [Counter-A], [U-0402] (`unknown` for endpoint) |
| PAL 192 | 0, 243 | 00–F2, BA–FF | 313. SMS1/SMS2. [CM] §11, [Vtest] (`hw-measured`) |
| PAL 224 | 0, 256, 259 | 00–FF, 00–02, CA–FF | 313. SMS2. [CM] §11 (`hw-measured`) |
| PAL 240 | 0, 256, 267 | 00–FF, 00–0A, D2–FF | 313. SMS2. [CM] §11 (`hw-measured`) |

Vertical regions from the same reference are listed in raster order. Borders show R7. MacDonald distinguishes the lighter black of blanking from the darker sync level. These splits describe his SMS timing account. His horizontal breakdown below carries a separate warning about extrapolating measurements to SMS. [CM] §11 (`single-source` for region boundaries and levels).

| Region / height | Active | Bottom border | Bottom blank | Vertical sync | Top blank | Top border | Total lines |
|---|---:|---:|---:|---:|---:|---:|---:|
| NTSC 192 | 192 | 24 | 3 | 3 | 13 | 27 | 262 |
| NTSC 224 | 224 | 8 | 3 | 3 | 13 | 11 | 262 |
| PAL 192 | 192 | 48 | 3 | 3 | 13 | 54 | 313 |
| PAL 224 | 224 | 32 | 3 | 3 | 13 | 38 | 313 |
| PAL 240 | 240 | 24 | 3 | 3 | 13 | 30 | 313 |

NTSC 240 has no verified stable partition ([U-0402]). The SMS1 retains its 192-line counter sequence when software requests an extended height. Sega documents 262 lines for retail GG. MacDonald's own GG behaved like an NTSC SMS2. A PAL SMS table is relevant to a PAL console, irrespective of where a GG was sold. [Vtest] (`hw-measured`), [GG] pp. 14–15, 34 (`official`).

### H counter at $7F and TH

| Source raster | Internal H byte at a capture edge (hex, inclusive) | Evidence for the sequence |
|---|---|---|
| GG native, NTSC 192 | 00–93, E9–FF, then 00 | [GG] p. 33 H-counter diagram (`official`) |
| SMS NTSC/PAL 192 and SMS2 extended heights | Same 171 values in the common SMS model | [Counter-A] (`single-source`). The NTSC 240 frame period and sync remain [U-0402]. |

Each readable count spans two dots. Sega’s GG diagram places the LCD at H=$20…$6F and the V increment at H=$F4. With the centred crop X=48…207, the first source pixel is at H=$08. MacDonald’s §11 horizontal table places active X=0…255 at H=$00…$7F and describes sync with endpoints $8B…$ED spanning the port discontinuity. His sources there were TI and an NTSC Genesis, and he warns that an SMS may differ. The table gives neither the GG jump nor the phase of a TH sample. [GG] pp. 14–15, 33 (`official` for the GG aperture and counter diagram), [CM] §11 (`single-source` for the alternative horizontal phase).

**Demo implementation choice (export NTSC SMS2 and native GG, 192 lines).** Number dots d=0…341 from the first dot of H=$00. At d=0…295, H=floor(d/2). At d=296…341, H=$E9+floor((d−296)/2). Use source X=d−16 for d=16…271. Thus X=0/1 share $08, X=48/49 share $20, X=206/207 share $6F, and X=254/255 share $87. H=$F4 covers d=318/319. This extends the GG diagram to the SMS2 demo. It defines output pixels, independently of sprite evaluation, fetch and TH propagation delays. Calibration on both target boards remains [U-0401].

On SMS a software read of $7F returns the last captured H. Repeated reads with TH held still leave H unchanged while $7E advances. On export SMS the software edge test sets the TH direction to output with $3F bits 1 (A) or 3 (B) clear, then drives its level low and high using bit 5 (A) or 7 (B). An external light sensor can drive TH as an input. [Test], [Pins], [IO-GX] (`single-source` for the low-to-high software capture). The Mark III connector lacks TH. On native GG, benryves's hardware failed the software TH transition test and consistently returned the same H byte. In GG SMS mode the same tester could sample a changing H latch. The particular constant in one native run is not a power-on specification. [Pins] (`single-source`), [GGtest] (`hw-measured` for the two cartridge modes in the named test run).

**Divergence on the light gun.** Sega describes both beam coordinates as latched and tells the programmer to poll the negative sensor pulse at $DD D6/D7. MacDonald describes live V and captured H, and FluBBa's software test specifically samples a low-to-high transition. Polling a sensor pulse, changing output direction, and capturing H are different observations. For the export SMS2 software $3F test, capture H when the write causes either resolved TH level to rise, including release to a pulled-up input. Apply the write after advancing the dot and leave V live ([system §1.3](system.md)). Light Phaser sensor polarity and propagation remain [U-0450](../../unknowns/U-0450-sms-light-phaser-th-latch-edge-and-offset.md). Native GG software writes to the controller port leave H unchanged. Initialize the H latch to zero as a project seed. Physical capture edges and input delays remain [U-0401]. [SMS] pp. 24–25 (`official`), [CM] §11, [Test] (`single-source`).

### Status at $BF and interrupt output

| Bit | Meaning and side effect | Evidence |
|---|---|---|
| D7 | Frame interrupt pending, latched irrespective of the frame interrupt enable. A line interrupt alone leaves it clear. | [GG] p. 16 (`official`), [CM] §§4, 12 (`single-source`) |
| D6 | Overflow on ninth eligible Mode 4 sprite. GG manual qualifies generation with active area and D7 clear. FluBBa's SMS tests report overflow with display disabled, and no new overflow in vertical borders. | [GG] p. 16 (`official`), [Test] (`single-source` for SMS edge cases) |
| D5 | Collision between two opaque selected sprites. FluBBa expects no collision with display off, or for overlap wholly to the right, but reports collisions in the top/bottom border. MAME suppresses collisions in the masked left column. Sega confines the GG flag to the effective area. | [GG] p. 16 (`official` for collision), [Test], [Collision-M] (`single-source` for edge cases) |
| D4–0 | Unspecified by Sega in Mode 4. On GG, MacDonald reported $10 with the SAT filled with $D0, and changing low bits with other SAT contents. The TI parent specifies a fifth-sprite number in legacy modes. There is no verified cross-chip mapping of these five bits. | [GG] p. 16, [TI] §2.3.3 (`official` within their scopes), [GGnotes] (`hw-measured` for the reported GG case), [U-0406] (`unknown` for general rule) |

A status read returns the sampled bits **before** clearing D7/D6/D5 and the hidden line-pending latch, resets the control-byte phase and releases the acknowledged IRQ. A data-port read resets the command phase but does not acknowledge the flags. Sega says the flags are “renewed each frame” and gives a collision example where D5 stays set after the sprites separate. Frame boundaries preserve set flags until a status read or reset. Overlap on a subsequent dot or overflow on a subsequent eligible line can set the respective flag again. CPU interrupt acceptance alone does not clear the VDP request. [SMS] pp. 4–5, 14 and [GG] pp. 16–17 (`official`), [CM] §§3–4, 12, [Test] retained-flag cases (`single-source`).

An eligible line event with a zero live count sets line-pending and reloads RA. A nonzero count decrements. Other line events reload RA without a request. Writing RA changes the next reload. With constant RA=k, requests are k+1 eligible events apart. The sources differ on **which lines are eligible**. Line numbers below identify the source line just scanned. [CM] §12 (`single-source` for SMS), [GG] pp. 24–25 (`official` for GG).

| 192-line picture | Eligible line ends | Reload-only line ends | First requests with constant RA=$01 / $0B preloaded in blanking |
|---|---|---|---|
| SMS1 VDP (PROFILES1 project choice) | 0…191 inclusive | 192…261 | After 1, 3 / after 11, 23 |
| Export NTSC SMS2 demo follows [CM] §12 | 0…192 inclusive (one post-active line) | 193…261 | After 1, 3 / after 11, 23 |
| Native GG demo follows [GG] pp. 24–25 | Internal line 511 (last physical line, readable V=$FF), then 0…191 | 192…260 physical | After 0, 2 / after 10, 22 |

**Divergence and demo implementation choice.** PROFILES1 uses the SMS1 row on export SMS1, Japanese SMS and Mark III, including extended-height requests. At dot 317 of line 192 it reloads RA without setting line-pending. Whether the 315-5124 clocks a terminal request there is [U-0401] (unknown). The GG row assumes line 511 has already clocked the counter. Its extended-height IRQ window is a project extrapolation from the 192-line rule. The 240-line fallback suppresses the GG frame IRQ ([U-0401], [U-0402], unknown on hardware). On the GG profile, at direct boot the [system §3.2 preset](system.md) starts at line 0, dot 0 with RA and the running count both $01 (the SMS2 preset sets RA to Sega's $FF instead). Skip the preceding line 511. With no writes the count reaches zero after line 0 and first sets line-pending after line 1, even though interrupts start disabled. Physical line 261 supplies the first line-511 event. The cold raster phase remains [U-0403]. At other supported SMS heights, [CM] §12 likewise includes the first post-active line. Sega’s GG example preloads $0B, then acknowledges the IRQ after line 10 and writes $00. The counter already reloaded $0B, so the next IRQ is after 22, then 23 and 24. Software writes $5C after 24. The IRQ after 25 loads $5C, and software writes $00. The next IRQ is after 118 (25+93), then after 119. On SMS2 the extra eligible line after active display also permits a terminal request for $C0, contrary to Sega’s SMS programming table. The demo follows the inclusive SMS window there. Compare /INT with the physical line reference as proposed in [U-0401]. [SMS] p. 18 (`official`), [CM] §12 (`single-source`), [GG] pp. 24–25, 34 (`official`).

The GG demo uses 192 lines. For other selections the emulator provisionally
extends the active-line counter window to the selected height and places the
224-line frame request at the end of the last active line. The NTSC 240-line
fallback suppresses the frame request. Sega's GG example covers 192 lines
only ([GG] pp. 24–25, 34, `official` for 192 lines). The extended GG
interrupt windows are unverified ([U-0401], [U-0402], `unknown`).

Line-pending is internal. Frame-pending has a status bit. The two enables gate the respective requests onto the same active-low Z80 interrupt input. An already-pending source can assert the pin when enabled. A single status read acknowledges both sources, so D7 = 1 alone cannot exclude a simultaneous line request. [CM] §12 (`single-source`), [SMS] pp. 4–5, [GG] p. 16 (`official` for shared level-sensitive interrupt).

| Event near end of line | SMS in FluBBa's dot convention | MD in the same test | GG manual |
|---|---|---|---|
| Frame IRQ assertion | −18, H $F3 | −14, H $F6 | H $F4 at V $C0 in 192-line mode |
| Line IRQ assertion | −17, H $F3 | −13, H $F6 | H $F4 |
| V advances | −16, H $F4 | −13, H $F6 | H $F4 |
| D7 / overflow bit becomes observable | −15, H $F5 | −13, H $F6 | D7 at completion of effective area. No separate overflow dot given |
| Collision bit becomes observable | For X=$83 the tester expects the second dot of H=$47 | Tester places it at H $FF | No sub-line edge specified |

[Test] is `single-source` for the published dot expectations. [GG] pp. 16, 24–25, 33–34 is `official` for the GG column. [GGtest] is `hw-measured` evidence that several exact SMS expectations **fail** on a real GG. Use the test's stated dot numbers and H bytes as reported pairs. They are not a calibration of an RGB probe.

For example, halving [Test] HClock −16 gives −8 ($F8 modulo 256), while the test assigns the V increment at that clock to $F4. Use the reported H byte when placing the event in the demo coordinates.

**Frame timing divergence.** [CM] §12 labels the SMS frame event $C1/$E1/$F1. MacDonald’s later /INT capture on an original NTSC SMS puts the falling frame edge on physical line 192, 607 master clocks from its first pixel. He places the line IRQ at 608 clocks from pixel zero of its triggering line. The probe measured 10.738580 MHz. In the demo’s nominal 10.738635 MHz VDP clock domain each clock spans five scheduler ticks, so the two pin offsets correspond to 3035 and 3040 ticks respectively. FluBBa’s test checks that the V sample saved during VBlank service was $C1. These observations refer to different instants. Sega documents GG completion with V=$C0 at H=$F4. [SMS trace] (`hw-measured` for that board), [CM] §12, [IRQ test] (`single-source`), [GG] p. 34 (`official`).

**Demo implementation choice.** For SMS2 use the SMS column’s H phases. At $F3 use the first dot for frame /INT on line 192, the second for the eligible line event and R8 sample. Advance V at the first dot of $F4 and expose the frame flag at the first dot of $F5. All SMS2 events below use t=0 at source X=0 (d=16) and two 10.738635 MHz master clocks per dot, so t=2×(d−16) at each dot start.

| SMS2 event on its applicable line | Dot d | Clock t |
|---|---:|---:|
| Falling /HSYNC and start of slot 14 | 295 | 558 |
| Frame /INT if enabled (physical line 192) | 316 | 600 |
| Line counter event and R8 sample | 317 | 602 |
| V advances | 318 | 604 |
| Frame flag visible (line 192) | 320 | 608 |

The slot rotation uses the original SMS sync measurement. The IRQ placements follow the H bytes in [Test] (`single-source`). The demo therefore has 42 and 44 clocks from falling sync to the frame and line IRQ edges, respectively. The original SMS pin observations give 49 and 50. Use the table for SMS2 scheduling. The joint phase on SMS2 remains [U-0400] and [U-0401]. [SMS trace] (`hw-measured` on the original SMS).

The collision test point precedes the displayed X=$83 (second dot of $49) by four dots in the chosen coordinates. Use that four-dot lead for SMS2 collision status. For native GG use the first dot of $F4 for the R8 sample, counter event and V increment. At the end of physical line 191, entering V=$C0 sets D7 and asserts enabled frame /INT. Use the source pixel for GG collision timing. For simultaneous CPU strobes, process the VDP event and then the CPU access. IRQ enables gate the pin and preserve pending events until acknowledged. These tie-breaks and chip-specific phases remain open to measurement in [U-0401]. NTSC 240 is [U-0402].

## VRAM and CRAM service time

| Machine / operation | Documented programming limit or observation | Confidence |
|---|---|---|
| SMS | Sega gives 29 Z80 T-states in active video and 16 during VBlank for consecutive VDP accesses, including internal register, VRAM and CRAM accesses. The stated numbers are programming limits, not fixed latency penalties. | [SMS] p. 12, `official` |
| GG | The VRAM read instructions specify a wait of at least 28 CPU clocks after address setup before first data, and between reads, during effective display. The palette write instructions impose the VRAM write wait conditions. Display off and the approximately 4.3 ms from the effective-area completion IRQ to the next effective area remove the VRAM software wait. Status reads and ordinary register writes need no VDP delay. | [GG] pp. 15–21, `official` |
| Active-display writes too close together | MacDonald saw skipped or misaddressed CRAM updates on SMS2. His identical workload succeeded on a GG and Genesis. Later GG timing tests specifically found sensitivity to access spacing and phase on some twin-ASIC units. | [CM] §15, `hw-measured` for that workload. [GGwait], `single-source` for the family-wide inference |
| Visible palette writes | The GG manual reports flicker when writing CRAM in the scanned area, including border, even with display disabled. A display artefact and loss of a stored write are separate outcomes. | [GG] pp. 20–21, `official` |

**Active-line service slots.** Mask of Destiny published the ordered VRAM fetch blocks from a Genesis running an SMS program. Number his first sprite X/name read as slot 0. Each slot spans two dots. The /HSYNC falling edge separates slots 13 and 14. TmEE independently located the external slots on an SMS2 and reports the same relative order and positions, with sprite preparation on the pre-active line. He did not capture every fetch with a logic analyser. The table expands the published blocks. [Slots] post 95841 (`hw-measured`, Genesis), [SMS2 slots] post 96236 (`hw-measured` for the SMS2 comparison).

| Region in trace order | Inclusive slot indices (decimal) | Slots available for one CPU byte (decimal) |
|---|---:|---|
| Fetch sprites 0–3, then external accesses straddling sync onset | 0–16 | 12, 13, 14, 15, 16 |
| Fetch sprites 4–7, then external accesses | 17–30 | 29, 30 |
| SAT Y entries 0–15 in pairs (slot 31+p reads entries 2p and 2p+1, p=0…7) | 31–38 | None |
| 32 background columns in groups g=0…7. In group g, slots 44+16g, 48+16g and 52+16g read successive SAT Y pairs starting at entries 16+6g, 18+6g and 20+6g, respectively | 39–166 | 40, 56, 72, 88, 104, 120, 136, 152 |
| After background, before the next sprite group | 167–170 | 167, 168, 169, 170 |

**Blanking evidence.** The SMS manual gives a VBlank interval but leaves forced blank on an otherwise active line unspecified. The GG manual explicitly permits transfers without an added software wait in both cases. Neither manual specifies a CPU slot phase. TmEE reports TMS-like vertical-blank timing on SMS2 and distinguishes the last line before display, when sprite preparation resumes. His comparison gives 64 CPU opportunities interleaved with 64 refreshes over the first 256 dots of a TMS blank line and 42 more CPU opportunities in the remainder. On a VA5 GG, lidnariq observed a Mode 4 SAT refresh sequence repeating every eight lines under both R1 blanking and vertical blank. This rules out an idle VRAM bus throughout blanking on that board. [SMS] p. 12, [GG] pp. 16–21 (`official` for software spacing), [SMS2 blank] and [SMS2 slots] (`hw-measured` for TmEE's SMS2 comparison), [GG blank] (`hw-measured`, VA5).

**Mode 4 CPU service during blanking (implementation choice, reference 521).** On 315-5246, 315-5124 and native GG, allow one pending VRAM or CRAM byte at the first two-dot slot start strictly after its strobe while R1.D6 is clear, including on the pre-active line. Use the same rule on vertical-blank lines with display enabled up to the pre-active line. This models the bandwidth available to ordinary Z80 uploads. The exact CPU grant mask, refresh exclusions and phase when R1.D6 changes are [U-0400] (`unknown`). PoorAussie's four-master-clock blanking window is a timing estimate (`single-source`); the active-display CRAM experiments and public timing tests do not resolve these blanking phases. [VRAM timing], [CM] §15, [GGwait], [Test].

PBC already uses this blanking rule under [HACK-0012](../../hacks/HACK-0012-md-pbc-mode4-slot-phase.md); MD-host timing remains provisional under [U-0503](../../unknowns/U-0503-pbc-bus-timing.md).

**Demo implementation choice.** Use the 19 opportunities above on display-enabled Mode 4 active and pre-active lines on both demo boards. To rotate trace indices into output coordinates, place the start of slot 14 at d=295 (279 dots after source X=0). MacDonald measured /HSYNC falling 558 VDP clocks (279 dots, equivalent to 2790 demo scheduler ticks) after the first pixel on an original NTSC SMS. Applying that alignment to the two demo chips is provisional. Slot s begins at d=(295+2×(s−14)) modulo 342. Sample both Y bytes at slot start for next-line evaluation. For example, slot 44 samples entries 16/17 at d=13 and slot 164 samples entries 62/63 at d=253. A SAT write is visible only to pairs whose slot has not started yet; pairs already sampled keep the old value until their next evaluation. Slot 56 begins at d=37, source X=21. A safely spaced request takes the first available slot starting after its strobe. Use slot start as the commit time and apply a palette commit before sampling that output dot. VRAM writes affect only subsequent fetches. Exact commit-to-pixel phase, GG slot order and overruns remain [U-0400]. [SMS trace] (`hw-measured` for /HSYNC on the original SMS only).

[CM] §15 suggests contention for an outstanding request. No source inspected establishes a universal silent drop, fixed Z80 stall or write FIFO on SMS1/SMS2/GG. Which address, data and read-buffer state survive an overrun remains [U-0400] (`unknown`). GG's even/odd colour latch has a further mixed-access question in [U-0409]. The emulator-facing granularity is one source pixel for visible events, with finer ordering for a CPU strobe against a VDP sampling edge. A scanline snapshot alone cannot implement the stated test observations. [GG] pp. 20–25, 33, [Slots], [Test].

## Colour and the handheld display

**SMS colour RAM.** There are 32 write-only byte entries. Address bits 4–0 select the entry. D5–4 encode blue, D3–2 green, D1–0 red. D7–6 do not affect colour. A background tile can select either group of 16 colours, while sprites always select the upper group. These are 64 RGB choices, not 64 independently programmable entries. [SMS] pp. 6–13 (`official`).

| Board measured by TmEE | Reported millivolts for component codes 0, 1, 2, 3 | Author's 8-bit equivalents |
|---|---|---|
| SMS1, divider output | 0, 324, 620, 916 | 0, 90, 173, 255 |
| SMS2, VDP output (divider had high DC offset) | 0, 364, 720, 1052 | 0, 89, 174, 255 |
| MD1 / MD2 in SMS mode, divider output | 0, 368, 604, 952 | 0, 99, 162, 255 |

[DAC] (`hw-measured` for the boards and probe points). Preserve the published codes separately from the millivolts. For example, 364/1052 differs slightly from the SMS2 ratio of 0.350 printed by the author. The 315-5124 also has an elevated first nonzero **blue** tap relative to red and green, found in console measurements and a die inspection. The 315-5246 measurements do not show the same blue excess. The table therefore cannot establish a single channel-independent SMS1 transfer curve. Analogue board load and encoder matter to a comparison. [Blue], [DAC] (`hw-measured`), [MD DAC] and [U-0106] for MD revision/load scope.

**GG native.** The programmer sees 32 colours of 4096. Address bits 5–1 select a word. An even address stores green (D7–4) and red (D3–0) in a latch. The display does not change until an odd address writes blue (D3–0, D7–4 ignored) and commits the combined 12-bit word to the entry selected by that **odd** address. The even address need not belong to the same entry. For example, write $A3 to colour byte $02 and $07 to byte $09, with a new control command between them. The first entry stays unchanged and entry 4 becomes $7A3 (B,G,R). An ordinary data read still fetches VRAM. [GG] pp. 19–21, 28–29 (`official`), [CM] §§3, 5 (`single-source` for nonconsecutive example). Intervening VRAM traffic or successive odd writes are [U-0409].

In the normal 256 × 192 raster the LCD displays X = **48…207** and Y = **24…167**, inclusive. This is a centred 20 × 18 tile window. The VDP still fetches the surrounding area. A sprite outside the LCD but on the same scanline can exhaust a sprite slot. The right scroll lock overlaps the final two visible tile columns. VBlank, H timing and access restrictions follow the source raster. [GG] pp. 14–16, 21, 32–34 (`official` for the aperture, scan and sprite limit), [GGVDP] (`single-source` for the two-column overlap).

**GG with an SMS-mode cartridge.** The hardware mode input selects byte-per-entry SMS CRAM packing and scales the central 240 source pixels (eight removed on each side). For successive pixels A, B, C, [LCD] gives two LCD outputs that read as (A.r, A.g, B.b) and (B.r, C.g, C.b). A lone white A gives yellow, a lone white B gives blue then red, and a lone white C gives cyan. MacDonald instead reports cyan, magenta or yellow according to position. Splitting B across two pixels differs from a magenta output pixel. The channel assignment remains unmeasured in [U-0405]. [LCD], [Scale], [CM] §§5, 14 (`single-source` for the conflicting accounts), [GGVDP] (`single-source` for mode selection).

For 192-line content, observers report **128 picture rows** with eight rows of border above and below in the visible 144. The LCD wiki describes a 146-row panel drive from 218 input rows (192 plus 13 at each end), or from a 224-line picture clipped by three at each end. These use different vertical apertures. Published accounts disagree about line duplication/blending and its phase. No board-resolved scaler impulse response or native 224-line crop origin was found. [Scale], [LCD], [Aperture], [U-0405] (`single-source` for the reported geometries, `unknown` for exact row mix). For SMS RGB component codes 0–3, ares models GG drive nibbles 0,5,10,15 and MAME models 0,4,8,12. Neither source supplies a matched electrical capture. The choice, mode-switch palette retention and revision scope are [U-0404] (`unknown`). [Palette-A], [Palette-M], [CM] §5.

## Power-on state

| Observation point | Evidence and extent |
|---|---|
| SMS software startup | Sega lists R0…RA in hex as **36 A0 FF FF FF FF FB 00 00 00 FF**. This describes the initialization visible in the programming environment. It does not isolate a bare 315-5124/5246 reset from startup software. [SMS] p. 18 (`official`) |
| GG power switch | Sega says R0/R1 and R7/R8/R9 clear, R2–R6 are indeterminate, and describes RA as set to “1”. It does not give a hex byte for RA. Status flags clear and command logic expects its first byte. The CPU may leave reset before the VDP. Sega directs software to wait for V = $B0 before programming. [GG] pp. 3, 16–17, 21–24 (`official`) |
| Raw contents / first port access | No complete pre-firmware register, VRAM, CRAM, address/code, read-buffer, GG colour-latch and H-latch capture by die was found. MAME and ares initialize different subsets for deterministic startup. A deterministic seed for unspecified memory is a project policy, not a measured reset image. [Reset-M], [Reset-A], [U-0403] (`unknown`) |

## Mega Drive Mode 4 through the Power Base Converter

There are two CPU interfaces to distinguish. Selecting Mode 4 from a native 68000 program leaves the console in MD bus mode and uses the MD word ports. The Power Base Converter selects the console's hardware compatibility mode (/M3 low). The Z80 runs the cartridge and uses byte ports such as $BE/$BF. It is still the **MD VDP** generating the picture. [MD Mode 4] (native word interface), [MD bus], Sega *Genesis Technical Overview* v1.00, “Backward Compatibility Mode”, [CM] §§2, 13 (`single-source` for combined PBC behaviour).

| Property | SMS1 | SMS2 | GG | MD Mode 4 via PBC | Evidence |
|---|---|---|---|---|---|
| Plane and memory | One 4-bpp tile plane, 14-bit VRAM addresses | Same | Same | Same programmer-visible tile format and 16 KiB view | [SMS] pp. 6–11, [GG] pp. 26–29 (`official`), [MD Mode 4], [CM] §§8–10, 13 (`single-source` for comparison) |
| Table and sprites | 64 entries, first eight per line, SMS1 address gates | Same counts, gates removed | Same as SMS2 | Same counts, no SMS1 name-row folding | [CM] §§7, 10, 13, [Slots] (`hw-measured` for MD sprite fetch schedule), [Masks] (`single-source` for mask differences) |
| Modes | Legacy graphics plus 192-line Mode 4 | Also 224 / PAL 240 | Legacy uses CRAM, LCD crop/scale | Legacy selections give black. Follow [CM] §13 provisionally for 192-line Mode 4 only. R1.D2 can select MD Mode 5 on the MD VDP | [CM] §§6, 13–14, [Modes], [MD Mode 4] (`single-source`) |
| Sprite zoom | Partial horizontal zoom. Which SAT ranks widen remains open [U-0410] | All eight | All eight | None | [CM] §10, [Regs], [Zoom] (`single-source`), [ZoomTest] (two-sprite detector only) |
| Incomplete control pair | Low byte changes live address | Same | Same | First byte only latched. Old address remains effective until the pair completes | [CM] §3, [Port-A], [Port-M] (`consensus` for SMS). [CM] §13, [PBC-GX] (`single-source` for the PBC delta) |
| Data write and buffer | Write loads read buffer | Same | Same normal byte protocol, extra colour latch | Data write leaves read buffer unchanged | [CM] §3, [Port-A], [Port-M] (`consensus` for SMS). GG odd-write echo [U-0409]. [CM] §13, [PBC-data] (`single-source` for the PBC delta) |
| Data write after code 10 | VRAM | VRAM | VRAM | MacDonald reports CRAM for codes 10 and 11. Genesis Plus GX preserves code 10 after a register command. MAME’s MD-mode-4 byte write also accepts code 10 for CRAM. Its control path resets the code to 00 after a register command in the implemented range. **PBC project choice:** retain code 10 after a register command and direct the next data write to CRAM [U-0411]. | [CM] §13, [PBC-GX], [PBC-data], [Port-M] (`single-source` for disputed post-command case) |
| Palette / output | RGB222, SMS1 blue tap | RGB222, SMS2 levels | RGB444 native, RGB222 writes in SMS mode | Same six-bit SMS byte in PBC, MD-specific DAC levels. Native MD word-port CRAM packing is documented separately | [SMS] p. 13, [GG] p. 20 (`official`), [DAC], [MD DAC] (`hw-measured` for voltages) |
| Raster edges and slots | SMS test phases | SMS2 bus observation | GG-specific timing failures | Different latch/IRQ/collision phases in the same software test. The indexed MD access slots match the SMS2 observer’s relative positions. GG transfer and output phases remain open | [Test] (`single-source`), [GGtest], [Slots], [SMS2 slots] (`hw-measured` within their scopes), [U-0002], [U-0400], [U-0401] (`unknown` for remaining cases) |

The archived project notes platform note includes Genesis/PBC among the systems supporting 224/240 lines (`single-source`). Its cited port work does not identify a PBC height capture. To resolve the disagreement with [CM] §13, run the same height selections on an identified MD/PBC, log V across the frame and count distinct drawn rows in the video output.

## Other demo implementation choices

These are provisional project choices for the export NTSC 315-5246 and the twin-ASIC GG. Each linked unknown names a way to distinguish the alternatives on hardware. They apply when software exercises the disputed case.

| Case | Demo choice |
|---|---|
| Contended port accesses [U-0400] | Keep one pending memory transfer with its issue-time destination and address. A later unserviced request replaces it. Advance the CPU-visible address per issued transfer and update the data-write echo at issue. |
| NTSC 240 selection [U-0402] | Keep a 262-line counter period, ending at $05. Suppress stable picture presentation in this mode. For SMS2 signal frame IRQ at wrap to $00. For native GG hold the last LCD picture. |
| Cold boot [U-0403] | With firmware, start unspecified RAM/register/latch values at zero, then run its writes. On GG seed RA=$01. For SMS direct boot use Sega’s software startup vector above. |
| Legacy GG palette [U-0404] | Use programmable entries $10–$1F and preserve palette words across mode selection. For GG SMS-mode writes expand component codes to 0,5,10,15. |
| GG aperture and scaling [U-0405] | Centre the native 224-line crop at Y=40…183. In SMS mode use the [LCD] horizontal channel rule above. For 192 lines, map each three source rows to their first and third rows, yielding 128 rows centred in 144. For 224, centre-crop to 216 source rows and use the same ratio. |
| Status [U-0406] | For Mode 4 return the first excluded ninth sprite’s SAT index modulo 32 on overflow. Before overflow and after acknowledgment, use $1F on SMS2 and $10 on GG. On GG generate D5 only in the effective area and D6 only there with D7 clear. Use the SMS test’s border collision and overflow distinctions on SMS2. Suppress masked-column collisions on SMS2. |
| Fine-scroll seam [U-0407] | Use the SMS model’s tile $100 selector for the exposed background pixels (details in the ledger). The seam is outside the native GG LCD. |
| Mixed modes and address gates [U-0408] | Both demo chips use the later height decode and ignore SMS1 R3/R4 gates in Mode 4. Undocumented mixed legacy modes have no demo golden. |
| Odd GG CRAM commits [U-0409] | Retain a separate red/green latch across VRAM traffic and odd writes. Odd commits echo the last CPU byte in the read buffer. |

## Divergences that affect tests

- **Display-enable polarity and IRQ selection.** [CM] §7 in the April copy labels R1.D6 as blank-on-one and R1.D5 as line enable. Sega's bit tables and the interrupt section of the same document resolve both: one enables display, R1.D5 enables frame IRQ, and R0.D4 enables line IRQ. [SMS] p. 15, [GG] p. 21 (`official`).
- **Sprite totals.** The GG manual overview says sixteen sprites, but its SAT diagrams and priority description explicitly number sprites 0–63 and discard the ninth eligible one per line. Use 64 SAT entries and eight per line. Likewise [CM] §10 calls collision “bit 6” once. The status diagrams put collision at D5 and overflow at D6. [GG] pp. 14, 16, 30–33, [SMS] pp. 7–9 (`official`).
- **Legacy palette and GG ASIC identity.** The April document tentatively names 315-5378 as VDP. Sega identifies that part as the system controller. MacDonald's later palette tests and the SMS Power! reports distinguish real GG legacy CRAM behaviour from the fixed-palette approximation in ares. [GGcol], [GGnotes], [Palette-A], [U-0404], and Sega *GG EU Maintenance Manual* §§7-2, 7-3 (`official` for part identity).
- **Line-counter endpoint.** Sega's SMS programming table calls RA values $C0–FF inactive for a 192-line picture. The SMS demo follows [CM] §12 and predicts a terminal underflow for $C0. Both give no underflow for $FF on ordinary steady-state 192-line output. Test $BF/$C0/$C1 across the boundary and distinguish the pin from the V value read later in an ISR. [SMS] p. 18 (`official`), [CM] §12 (`single-source`), [U-0401] (`unknown` for contested edge).
- **Height and counter endpoints.** The switched-SMS2 PAL 240 sequence jumps to $D2. The pinned ares model subtracts 56 at the break, predicting $D3 and a final $00. For PAL the measured table above takes precedence. For NTSC 240 the published $06 endpoint and nominal 262 total cannot both describe one sample per line. [CM] §11 (`hw-measured` within its PAL test), [Counter-A], [U-0402].
- **Programming margins and bus action.** The SMS manual discourages mixed reads/writes. The GG manual even describes a dummy read to advance between writes. FluBBa tests sharing of address and buffer directly. Observe the actual byte sequence at safe spacing first, then test overrun separately. [SMS] pp. 12–13, [GG] pp. 18–19 (`official`), [Test] (`single-source`), [U-0400].

## Test expectations and public golden candidates

Use the named software/version and hardware observation together as the oracle. A passing emulator screenshot does not establish a hardware golden. No binary or firmware is required to review this spec.

| Public test | Observable | Strength / limitation |
|---|---|---|
| FluBBa, [SMS VDP Test][Test] (also [SMS Power! release][TestRelease]) | Control-pair abort, code 00/01/10/11, buffer echo, wrap, mirrors, counters, IRQ/status and sprite cases. Its two visual columns probe R8 latch and name-table base changes during a line. | `single-source` for README expectations. [benryves's real GG run][GGtest] of the 2009-02-26 version is `hw-measured` for those recorded failures, including the scroll-column offset and native TH test. Do not expect every GG result to pass an SMS threshold. |
| Charles MacDonald, [V counter test / Bock's vctestresults.txt][Vtest] | Request each height, compare V sequence, stable output and interrupt behaviour across region/VDP types. | `hw-measured` for Bock's named SMS1 NTSC/PAL, SMS2 PAL/modified NTSC and GG runs. The post explicitly confirms 192-line fallback on SMS1 and NTSC 240 failure. The disputed NTSC endpoint remains open. |
| sverx, [SMS Test Suite][Suite] | Revision detector reads D5 for two solid sprites separated first in Y and then in X. Only the X=0/15 case distinguishes partial from full zoom. Colour bars, grid and single-line stripes exercise DAC steps and the handheld's visible aperture. | `single-source` for detector and visual expectations. Compare each visual pattern to a capture from the board under test. |
| sverx, [leftmost-pixels scroll test][Seam] | Independently alter both palette-zero entries, backdrop and the tile at $2000, with column mask off. Inspect the first seven pixels. | `single-source` for the expected selection rule. Author notes overscan hid five pixels on his TV. |
| sverx, [VDP timing test][GGwait] | Active-display VRAM transfers with differing waits and start phases, notably twin-ASIC GG at 26 clocks. Read back the pattern. | `single-source` for general thresholds. A mismatch on one cartridge/ASIC/phase does not determine the lost address or a universal safe minimum. |
| [TMS9918 Color Test Program][GGcol] and [Mode 3 tests][Mode3test] | Fixed SMS legacy colour indices, programmable GG palette, and multicolour block selection on SMS/GG/SG. | `single-source` for exact expected pixels unless accompanied by a matching board capture. |
| TmEE, [COLOR.SMS measurement post][DAC] | Four constant component levels on SMS1, SMS2 and MD SMS mode. | `hw-measured` for the four published voltages at the stated probe points. The report alone does not calibrate every board or channel. |

Useful synthetic cases derived from the spec (inherited confidence):

1. Store distinct VRAM bytes at $3FFF and $0000, then issue code 00 at $3FFF. Two data reads return those bytes in order. With code 01 instead, the first read returns the pre-existing buffer. [CM] §3, [Port-A], [Port-M] (`consensus`).
2. In Mode 4 put nine identical Y entries on the same scanline with transparent patterns. Expect overflow but no collision. Give two of the **first eight** opaque pixels in the same position, behind a priority tile. Expect both flags. Read status twice in blanking: the second sample returns the top three bits clear if no new event intervenes. [GG] p. 16 (`official`), [Test] (`single-source` for combinations).
3. Make every tile row/plane distinguishable. Clear R2.D0 or individual R3/R4 mask bits on SMS1 and SMS2. Verify row folding and plane-pair selection independently of flips, SAT base and CRAM. [Regs], [Masks] (`single-source`).
4. Write two nonconsecutive even/odd GG colour addresses as in the $7A3 example. After the even write only the buffer should echo the byte, while the displayed entry stays unchanged. Test this echo in a separate run so the read cannot disturb the colour latch being measured. [GG] pp. 19–21 (`official` for commit), [CM] §§3, 5 (`single-source` for echo).

## Evidence index

Manuals are cited by printed page or section. [SMS] is Sega's *Software Reference Manual for Sega Mark III / Master System*. [GG] is Sega's *Game Gear Hardware Reference Manual*, Rev. 1. [TI] is TI's *TMS9918A/9928A/9929A Video Display Processors Data Manual*. TI numbers describe the parent VDP. [CM] is Charles MacDonald's April 2002 text. [Later CM] is the later account reproduced in the *Franky* manual. Test expectations are tied to the linked publication, particularly where a chip fails one of them.

Pinned implementation evidence (each key used above identifies the listed source span):

| Key | Pinned evidence |
|---|---|
| [Port-A] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/io.cpp:35-105` |
| [Port-M] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:707-953` |
| [Masks] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1012-1149` |
| [Map-A] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/background.cpp:80-119` |
| [Legacy] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1179-1256` |
| [Sprites-A] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/sprite.cpp:33-60` |
| [Sprites-M] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1261-1326` |
| [Palette-A] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/dac.cpp:29-56` |
| [Palette-M] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1852-1895` |
| [ZoomTest] | `ref: sverx/SMSTestSuite@985bc04fef6f:main.c:671-698` |
| [Counter-A] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/io.cpp:1-29` |
| [Clock] | `ref: mamedev/mame@14a711c3e117:src/mame/sega/sms.cpp:529-603` |
| [IO-GX] | `ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d:core/io_ctrl.c:497-522` |
| [Collision-M] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1366-1387` |
| [Reset-M] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:2050-2076` |
| [Reset-A] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/vdp.cpp:199-215` |
| [PBC-GX] | `ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d:core/vdp_ctrl.c:919-960` |
| [PBC-data] | `ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d:core/vdp_ctrl.c:2634-2685` |

## Open questions

| ID | Measurement needed |
|---|---|
| [U-0400] | Slot-to-pixel phase, GG service slots and overlapping requests |
| [U-0401] | Eligible IRQ lines, readable H versus source X, TH and raster-event order |
| [U-0402] | Counter period and sync in NTSC 240-line selection |
| [U-0403] | Cold VDP state before startup software |
| [U-0404] | GG compatibility colour mapping |
| [U-0405] | GG LCD aperture, row weights and SMS-mode channel routing |
| [U-0406] | Status D4–0 versus sprite evaluation |
| [U-0407] | Uncovered pixels at the left of a scrolled line |
| [U-0408] | Undocumented modes, legacy address masks and SMS1 Mode 4 gates |
| [U-0409] | GG colour latch across intervening accesses |
| [U-0410] | SMS1 horizontal zoom by scanline occupancy and SAT rank |
| [U-0411] | PBC data-write destination immediately after a register command |

[SMS]: https://www.smspower.org/Development/SMSOfficialDocs
[GG]: https://www.smspower.org/Development/GGOfficialDocs
[GG parts]: https://www.ifixit.com/Document/HhPKrB4axecYsnAL/Sega-Game-Gear-Europe-Rev-A-Maintenance-Manual.pdf
[GG VA1]: https://www.ifixit.com/Document/VQRSr36oDeI4kqNs/Sega-Game-Gear_va1-service_manual.pdf
[TI]: https://peacockmedia.software/tms/TMS9918datasheet.pdf
[CM]: https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt
[Later CM]: https://supersoniqs.com/wp-content/uploads/2009/11/franky-9.pdf#page=20
[Revisions]: https://www.smspower.org/Development/SMS1SMS2VDPs
[Regs]: https://www.smspower.org/Development/VDPRegisters
[Modes]: https://www.smspower.org/Development/Modes
[Pal]: https://www.smspower.org/Development/Palette
[GGVDP]: https://www.smspower.org/Development/GGVDP
[GGcol]: https://www.smspower.org/forums/8224-TMS9918ColorsForSMSVDP
[GGnotes]: https://www.smspower.org/forums/1716-GameGearStuff
[Vtest]: https://www.smspower.org/forums/1489-VCounterStuff
[Zoom]: https://www.smspower.org/forums/14795-NoEffectBitsOnVDPRegisters
[Pins]: https://www.smspower.org/Development/PeripheralPorts
[Test]: https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md
[TestRelease]: https://www.smspower.org/Homebrew/SMSVDPTest-SMS
[GGtest]: https://www.smspower.org/forums/10695-SMSVDPTester
[Suite]: https://github.com/sverx/SMSTestSuite
[Seam]: https://www.smspower.org/forums/15653-CommunityEffortRequestHelpDiscoverHowTheVDPHandlesTheLeftmostPixelsWhenScrolling
[Slots]: https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841
[GG blank]: https://www.smspower.org/forums/10695-SMSVDPTester?start=50#133818
[VRAM timing]: https://www.smspower.org/forums/11689-VRAMTiming
[SMS2 blank]: https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#96219
[SMS2 slots]: https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#96236
[SMS trace]: https://www.smspower.org/forums/8161-SMSDisplayTiming#37142
[IRQ test]: https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/testmain.asm#L3357-L3365
[GGwait]: https://www.smspower.org/forums/15852-PhantasyStarOnEverdriveGlitches?start=50
[DAC]: https://gendev.spritesmind.net/forum/viewtopic.php?t=2189#p27367
[Blue]: https://www.smspower.org/forums/18235-NotesMeasuresNonlinearBlueOnSegaMasterSystem1OtherFindingsByBfbiii
[LCD]: https://www.smspower.org/Development/GGLCD
[Scale]: https://www.smspower.org/forums/9562-GameGearSMSModeVideoScaling
[Aperture]: https://www.smspower.org/forums/17116-SMSTestSuite?start=200
[Mode3test]: https://www.smspower.org/forums/14551-CallForTestTms9918Mode3OnGgSmsSg
[MD Mode 4]: ../md/vdp.md#mode-4
[MD DAC]: ../md/vdp.md#video-dac-output-levels
[MD bus]: ../md/tmss-boot-rom.md
[U-0002]: ../../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md
[U-0106]: ../../unknowns/U-0106-md-vdp-shadow-highlight-gain.md
[Port-A]: https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/io.cpp#L35-L105
[Port-M]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L707-L953
[Masks]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1012-L1149
[Map-A]: https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/background.cpp#L80-L119
[Legacy]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1179-L1256
[Sprites-A]: https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/sprite.cpp#L33-L60
[Sprites-M]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1261-L1326
[Palette-A]: https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/dac.cpp#L29-L56
[Palette-M]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1852-L1895
[ZoomTest]: https://github.com/sverx/SMSTestSuite/blob/985bc04fef6f3dc3c3450fbc84242676f241d316/main.c#L671-L698
[Counter-A]: https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/io.cpp#L1-L29
[Clock]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/mame/sega/sms.cpp#L529-L603
[IO-GX]: https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/io_ctrl.c#L497-L522
[Collision-M]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1366-L1387
[Reset-M]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L2050-L2076
[Reset-A]: https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/vdp.cpp#L199-L215
[PBC-GX]: https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/vdp_ctrl.c#L919-L960
[PBC-data]: https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/vdp_ctrl.c#L2634-L2685
[U-0400]: ../../unknowns/U-0400-sms-vdp-access-overrun.md
[U-0401]: ../../unknowns/U-0401-sms-vdp-raster-edge-order.md
[U-0402]: ../../unknowns/U-0402-sms-vdp-ntsc-240.md
[U-0403]: ../../unknowns/U-0403-sms-vdp-cold-power.md
[U-0404]: ../../unknowns/U-0404-gg-vdp-compat-palette.md
[U-0405]: ../../unknowns/U-0405-gg-vdp-lcd-row-mapping.md
[U-0406]: ../../unknowns/U-0406-sms-vdp-status-low-bits.md
[U-0407]: ../../unknowns/U-0407-sms-vdp-fine-scroll-seam.md
[U-0408]: ../../unknowns/U-0408-sms-vdp-mixed-modes.md
[U-0409]: ../../unknowns/U-0409-gg-vdp-cram-latch-alias.md
[U-0410]: ../../unknowns/U-0410-sms1-horizontal-sprite-zoom.md
[U-0411]: ../../unknowns/U-0411-pbc-post-register-data-write.md
