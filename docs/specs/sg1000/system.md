<!-- SPDX-License-Identifier: MPL-2.0 -->
# S-SG-SYS · SG-1000, SG-1000 II and SC-3000

Draft for M-SMS Phase 7, reference 373. Stage 1 research by Codex, 2026-12-08. A separate implementer owns stage 2. Addresses are hexadecimal, ranges inclusive. The loader section specifies **project policy**. Evidence elsewhere applies to the board named in the claim.

## Boards, clocks and address space

| Board | CPU, video and sound clocks | Memory visible to the Z80 | Evidence |
|---|---|---|---|
| NTSC SG-1000 and early SG-1000 II | 10.738635 MHz at the discrete VDP, pixel clock ÷2, CPU and SN76489AN at ÷3 (3.579545 MHz). Original P1 joystick is captive, II has detachable pads. | Cartridge selects $0000–BFFF. 1 KiB work RAM at $C000–C3FF repeats every $400 to $FFFF. 16 KiB VRAM uses the VDP ports. | [Board survey], [SG driver] lines 225–241, 487–501, [TI] §3.6 (`single-source` for board model, `official` for VDP divider). |
| Later SG-1000 II | Board 171-5168 uses a TMS9118. Board 171-5185 carries the Yamaha 315-5066 combining sound and video. 171-5141 is the discrete TMS9918 board. | Select the board revision explicitly when comparing output or timing. | [Board survey] photographs (`hw-measured` for part identification), [U-0520] for behavioural equivalence. |
| SC-3000 / H | NTSC as above. PAL has a 10.738635 MHz TMS9929-family VDP and a **separate 3.58 MHz ceramic oscillator** for the CPU. The PSG follows the CPU clock. Track the PAL clocks independently. | $0000–BFFF cartridge. 2 KiB at $C000–C7FF repeats every $800 through $FFFF unless the cartridge disables it. 16 KiB VRAM. | [Service] §§1, 2-8, 4-1–4-5, figs. 3-1/2 (`official`), [SC notes] §§2–3 for mirrors and RAM-disable strap (`hw-measured` on SC-3000H). [SG driver] lines 589–600 (`single-source` for shared PAL CPU/PSG oscillator). |
| PAL SG-1000 | Grandstand New Zealand units reportedly use a 9929. The SC oscillator pair above is verified for the computer. | Use the SG work-RAM geometry. | [Video survey] (`single-source`), [U-0520] for Grandstand clock sourcing and II regional coverage. |

On CPU reset start at PC $0000, interrupt enables clear and IM 0. The installed SG/SC program cartridge supplies the reset fetch. SC BASIC is itself a cartridge. No firmware overlay is required for a game or for BASIC. Pause on the SG consoles and the SC key labelled RESET request Z80 NMI ($0066 on the falling edge). Holding the contact low cannot repeatedly trigger NMI without release. The VDP drives maskable INT separately. [Zilog] “RESET”, “Nonmaskable Interrupt”, [Service] §§2-8, 4-3, [Pause wiring], [SC notes] §5, [SG driver] lines 322–346, 415–417, 487–501 (`official` for CPU, SC map and VDP wiring, `single-source` for SG contact wiring).

During a maskable interrupt acknowledge (/M1 and /IORQ active), the SG/SC profile supplies $FF. In IM 0 the Z80 executes this byte as RST $38 and vectors to $0038. The opcode semantics are documented in [Zilog] “Interrupt Mode 0” and “RST” (`official`). The bus byte is a project choice pending a board capture ([U-0528], `unknown`).

## I/O decode

Select on the low eight I/O address bits. For a bare SG or early II, $00–3F has no base device, writes to $40–7F reach the PSG, reads/writes at $80–BF select VDP data (even) or status/control (odd), and reads at $C0–FF select the pads by A0. $7F, $BE/$BF and $DC/$DD are convenient canonical addresses. Writes to the pad area have no base latch. The $DE mirror of $DC was exercised on an SG-1000 II. A keyboard expansion changes peripheral routing. [SG driver] lines 193–219, 225–241 (`single-source`), [pad schematic] (`hw-measured` for the tested mirror, `single-source` for full decode). The narrower $DC–DF model in the driver misses schematic mirrors.

SC strobes are independent. A7 low selects PSG on writes, A6 low selects VDP (A0 selects port), A5 low selects PPI (A1:A0 select A/B/C/control). Thus $00–1F selects all three, $20–3F sound+video, $40–5F sound+PPI, $60–7F sound, $80–9F video+PPI, $A0–BF video, $C0–DF PPI, $E0–FF none onboard. A write reaches each selected device. A simultaneous VDP/PPI read can have both side effects and electrical contention. PSG never drives the read bus. MacDonald observed refresh-related read residue with his test cartridge. A universal AND or constant value is [U-0521]. [Service] §2-9 (`official`), [SC notes] §4 (`hw-measured` for that board and cartridge).

## Pads, PPI, keyboard and tape

The bare SG pad wiring and SC scan selection 7 use the same twelve active-low switch positions. Player 1 uses bits 0–5 of the even port for up, down, left, right, button 1, button 2. Player 2 up/down use bits 6/7 there. The odd port bits 0–3 carry player 2 left, right, buttons 1 and 2. Odd bit 4 is cartridge CONT. On a bare console, read unused D7:5 as 111, independently of pressed buttons. [SG driver] lines 199–208 and its [empty expansion slot](https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sg1000_exp/sg1000exp.cpp#L89-L95) give that value (`single-source`). The electrical bias is open in [U-0528]. On the computer they have peripheral functions below. [pad schematic] (board tracing, `hw-measured`), [SC notes] §5 and [Service] fig. 4 (`single-source` for pad mapping on SC).

For the SC 8255A, $DC/$DD/$DE/$DF address A/B/C/control respectively. On reset ports become inputs. In a mode-set word (D7=1), D6:5 select group A mode, D4 A direction, D3 C upper direction, D2 group B mode, D1 B direction, D0 C lower direction (1=input). Mode set clears output latches. With D7=0, bits 3:1 address one C bit and D0 sets/clears it. Software normally writes $92 for mode 0, A/B inputs and C outputs. Drive C2:0 to select one active-low row via the 74LS145, then sample A and low B. Change the selector while preserving C upper outputs, especially during tape recording. [Intel 8255A] “Mode Selection”, “Bit Set/Reset”, [Service] §§2-9, 4-6 and [SC notes] §5 (`official` for port/mode operation, `single-source` for customary sequence).

Phase 7 implements mode 0 pin behavior. It retains and serializes D6:5 and D2 on
every mode-set write and clears the output latches as usual. When software
requests mode 1 or 2, reads, directions, selector pins and bit set/reset use the
same mode 0 rules. Handshake, bidirectional and interrupt behavior of those
8255A group modes is outside the SC keyboard model. See Intel's “Mode Selection”
and “Mode Definition” for the omitted behavior (`official`).

Each row below lists contacts starting at **bit 0** (A0–7, B0–3). A dash denotes an unwired position. Modifiers are ordinary contacts, so software can sample them independently of the character key. Regional keycap legends differ (e.g. ENG DIER’S on export). Reset has its own NMI wire. Use pressed=0, released=1. MacDonald’s prose reverses the polarity while also saying unused contacts read high. The decoder and active-low keyboard model support pulled-low contacts. [Service] fig. 4 (`official` for intersections), [SC notes] §5, [keyboard model] lines 150–255 (`single-source` for export legends and polarity).

| C2:0 | A0 … A7 | B0 … B3 |
|---|---|---|
| 0 | 1, Q, A, Z, alphabet/ENG, comma, K, I | 8, –, –, – |
| 1 | 2, W, S, X, Space, period, L, O | 9, –, –, – |
| 2 | 3, E, D, C, Home/Clear, slash, semicolon, P | 0, –, –, – |
| 3 | 4, R, F, V, Insert/Delete, π, colon, @ | minus, –, –, – |
| 4 | 5, T, G, B, –, ↓, ], [ | caret, –, –, – |
| 5 | 6, Y, H, N, –, ←, Return, – | yen, –, –, Function |
| 6 | 7, U, J, M, –, →, ↑, – | Break, Graph, Ctrl, Shift |
| 7 | P1 up, down, left, right, 1, 2, P2 up, down | P2 left, right, 1, 2 |

B4 senses cartridge /CONT (grounded on the tested Level III pack, high unconnected), B5 printer FAULT, B6 BUSY, B7 cassette input. C3 unused, C4 cassette output, C5 printer data, C6 /RESET and C7 /FEED. Thus a C4 bit-set/reset command can change the tape waveform without selecting a new key row. The wave-shaping input provides a logic level. Software times transitions on output and samples input. The manual recommends 1200 baud, 1200 Hz low and 2400 Hz high, output 20 ±5 mV peak-to-peak and input above 1 V peak-to-peak. Encoding belongs to the ROM pack. Unplugged B7:B5 was observed as 100 on one setup. Ghost keys have been observed with multiple contacts including pads. [Service] §2-4, fig. 3-2 (`official`), [SC notes] §5, [keyboard model] lines 384–434 (`single-source` peripheral bits, `hw-measured` for observed idle and ghosting). Exact multi-key behaviour is [U-0522].

## Program media and RAM decoding

| Board or medium | CPU-visible behaviour | Evidence |
|---|---|---|
| Plain game or My Card | Up to 48 KiB linear from zero. Small boards can have holes or aliases depending on chip enables. Safari Hunting enables ROM only at $0000–3FFF. Card Catcher inserts a Sega My Card in the cartridge connector of SG, II, SC or OMV. Released cards are up to 32 KiB. | [SC notes] §3 (`hw-measured` for Safari wiring), [Sega accessories] (`official`). |
| Split ROM | A documented arrangement maps an 8 KiB device at $0000 with repetitions to $7FFF and another at $8000. A 40 KiB address-layout image can contain those repetitions. Preserve the layout. | [40K boards] (`single-source`). |
| Othello cartridge / The Castle | Both decode writable RAM at $8000–9FFF. Othello has 2 KiB, tentatively repeated four times. The Castle has 8 KiB. These are cartridge chips independent of base work RAM. | [Cart driver] lines 458–504 (`single-source`), [U-0523] for mirrors. |
| Taiwanese Dahjee pass-through A / B | A supplies 8 KiB at $2000–3FFF, upper work RAM present. B supplies 8 KiB at $C000–DFFF repeated at $E000–FFFF. A's upper RAM owner/size is disputed. | [Cart driver] lines 653–711, [Dahjee board], [U-0523] (`single-source`). |
| SC BASIC II A / II B / III A / III B | All have 32 KiB ROM at $0000–7FFF. II A uses internal RAM only. II B adds 2 KiB at $8000–87FF. III A adds 16 KiB at $8000–BFFF. These retain internal RAM at $C000. III B supplies 32 KiB at $8000–FFFF and supplants internal RAM. These are distinct physical configurations even when ROM size matches. | [Service] §2-8 (`official`), [SC notes] §§2–3 (`hw-measured` RAM-disable experiment on one Level III). |
| Loretta no Shouzou | Reported PCB 171-5363-01 with Sega 315-5208. Use the [Sega mapper protocol](../sms/system.md) for banked ROM (three 16 KiB windows, first KiB fixed, $FFFD–FFFF page latches). CPU writes through the upper work-RAM region still strobe cartridge registers. This part uses three page bits, exposing up to 128 KiB. Its physical power-on page selection is open in [U-0456](../../unknowns/U-0456-sms-sega-mapper-5208-reset-shift-contention.md). | [Board identification] (`single-source` for this cartridge). |
| Terebi Oekaki | 8 KiB ROM at zero. $6000 selects tablet axis, $8000 reads pen/busy status, $A000 reads axis data. | [SC notes] §3 (`single-source`). |
| SC Survivors Mk II multicart | Lower 32 KiB is a selected ROM block, upper 32 KiB RAM. Writes $E0–FF select ROM. D7 clear selects block 63, D7 set uses D6 as block bit 5 and D4:0 as low bits. | [Cart driver] lines 1117–1153 (`single-source`). |

**Othello Multivision.** The FG-1000/2000 model has 2 KiB RAM mirrored every $800 at $C000–FFFF, onboard Othello when empty, and a cartridge window through $BFFF. Sound and VDP use the SG ranges. In $C0–FF the low three address bits select keypad groups 0–3 (1–6, 7–0, A–F, G/H), or pad banks 4/6 and 5/7. Keys pull low, starting at D0 in each group. FG-2000 adds the second controller. Cartridge insertion takes precedence in the model. The electrical selection is [U-0523]. [SG driver] lines 174–193, 244–268, 353–408, 545–571 (`single-source`).

## Headerless media resolution · proposed Phase 7 policy

Apply after the Phase 7 ADR amendment. The earlier demo's rejection of SG is an explicit staging decision. Use the same resolver for scan, open and pathless libretro loads. [ADR-0015](../../adr/0015-sms-gg-family.md), Phase 7 plan.

1. An explicit supported system choice wins. Otherwise a headerless .sg selects SG and .sc selects SC. Strong conflicting family headers produce a typed ambiguity with candidates and a retry path. Preserve the existing MD/SMS/GG resolver for their media. With only neutral bytes or .bin, length and Z80-like bytes cannot identify SG versus SC. Honour existing successful loads and allow a system override.
2. After verified extraction hash **all** payload bytes with SHA-256 and checked 64-bit length. Strip a prefix only if verified as a container/copier structure. Keep duplicate-looking pages, odd tails and every over-addressable byte. Names, opcode scans and mandatory catalogues play no role.
3. Resolve the board within the selected family in this order: explicit override, manifest wiring, full-payload SHA-256 board-evidence exception, provisional compatibility exception, then default. Report the selection source and addressable extent. A board-evidence exception requires confirmed physical wiring for the payload.

   A compatibility exception is provisional loader policy for a payload whose wiring lacks board evidence and cannot be selected by a structural rule. With the same payload and input schedule, reproduce a failure on the default board and recovery on the chosen wiring. In the [SG/SC exception table](../../../crates/top-cart/src/sms/sg_exceptions.rs), tie the full SHA-256 to an issue recording the build, fields and class before and after the board change. Track the physical question in U-0530 or a dedicated unknown. Identify the selection to the user as “board chosen by compatibility exception” and allow an override. Promote the entry when the physical wiring is confirmed, replace it when a structural rule can decide, and remove it if the comparison stops reproducing. A change in the automatically selected wiring can cause a pre-existing state to fail its identity check before public release. [A-SG decision](../../adr/0015-sms-gg-family.md#system-resolution-board-resolution-and-persistence)

   For either system the default board is plain linear through 48 KiB inclusive and Sega paged above that. Both defaults retain the base work RAM at $C000–FFFF (1 KiB mirrored on SG, 2 KiB mirrored on SC). The plain board maps each supplied byte at its file offset. From the first absent byte through $BFFF reads return $FF and writes have no effect. Never repeat a short image at 16 KiB boundaries. For example, a 16 KiB image ends at $3FFF and reads $FF at both $4000 and $8000. This fill is a project choice under ADR-0015. Safari Hunting's ROM enable supports a hole, while a split board can alias ROM. The byte seen in a physical hole is `unknown` ([U-0523]).

   Thus a bare 32 KiB `.sc` defaults to internal RAM only (BASIC II A memory layout). $8000–BFFF reads $FF and ignores writes. A 32 KiB `.sg` has the same hole with SG work RAM above it. Equal ROM lengths cannot identify a BASIC pack's RAM wiring ([U-0529]). A typed SC board override selects BASIC II A, II B, III A or III B. For II B, add RAM only at $8000–87FF and leave $8800–BFFF as a hole. For III A, add RAM throughout $8000–BFFF. Both retain the internal RAM mirrors. For III B, replace the entire $8000–FFFF range with 32 KiB of cartridge RAM and disable internal RAM. The physical capacities are documented in [Service] §2-8 (`official`), and the hole fill for an unspecified decode follows project policy.
4. A 48 KiB+1 image retains its partial fourth page. A 5 MiB image hashes and loads in full, even though eight page bits expose at most 4 MiB. Preserve selectable alternatives and identify a known board needing additional hardware. Never reject a working image because its length is unusual, an exception is missing, or a hardware aperture is smaller than the file.

## Discrete sound, startup and tests

Three ten-bit tone periods and one noise source have independent four-bit attenuators (0 loudest, 15 mute, nominal 2 dB steps). D7=1 selects channel/register and supplies its low nibble. A subsequent data byte supplies six high period bits for a tone. Half-period is 16 input clocks times N, with zero counting as 1024. White noise on the discrete profile is a 15-stage right shift with XOR of bits 0 and 1 fed into bit 14. Periodic noise recirculates bit 0. Writing noise control reseeds the sequence (one high bit at the feedback end). Select fixed rates clock/512, /1024, /2048 or tone 2. SN76489AN READY takes about 32 input clocks per write. PSG pin polarity and output-stage phase depend on part. See the [discrete PSG evidence](../md/psg.md#discrete-sn76489-and-sn76489a) and [TI PSG], operation §§1–7 (`official` for interface and nominal attenuation, `single-source` for zero reload, `consensus` for shared discrete model, [U-0524] for board startup/phase). [Service] §1-3 identifies SN76489AN (`official`).

Cold WRAM/VRAM bytes and PSG latch, tone phase and volume lack a board-wide measured preset. On one SC-3000H a cold start produced a tone and a short power cycle retained audible programming. Initialize undefined state reproducibly as project policy, record the preset, and leave all device state intact on Pause/NMI except the CPU's normal NMI response. VDP reset is specified in [S-SG-VDP](vdp.md). [SC notes] §4 (`hw-measured` for audible observation), [U-0524] (`unknown` for register contents).

Test expectations below and in [S-SG-VDP](vdp.md) are `single-source` unless the exact result has a named-hardware log. The SG-1000 II work-RAM run is the sole such acceptance item. Resolver assertions exercise project policy.

| Acceptance stimulus | Observable and authority |
|---|---|
| Public [Soggy-1000 RAM tester](https://github.com/barbeque/sg1000/tree/master/software/ramtest) | Detect the first repeated work-RAM address starting at $C000. A published [SG-1000 II run](https://www.leadedsolder.com/2022/09/13/sg1000-ii-did-not-need-repair.html) shows $C400 and identifies the fitted 315-5066. `hw-measured` for that console. |
| Public [SN76489 TestRom, SG build](https://www.smspower.org/Homebrew/SN76489TestRom-SG) | Select notes/noise on NTSC and PAL. Compare period, noise repetition and attenuation on captures from identified discrete boards. Published program is a `single-source` stimulus. No exact SG sample log found in that listing. |
| Synthetic RAM and I/O probe | Write distinct sentinels at $C000, $C400, $C800 and paired expansion addresses. Check alias group for each board. On SC, write $92 to $DF, select row 6 and hold Shift: B3 low. Switch to 7, press P2 left: B0 low. NMI handler runs once per press. Expected results are `single-source` pending a run log. |
| Resolver fixture | Feed identical 32 KiB synthetic bytes as .sg, .sc and anonymous. Expect distinct profiles or retry as specified. On both defaults verify $8000 ignores writes and reads $FF. Check $C000 aliases $C400 on SG and $C800 on SC. Select each SC BASIC override in turn. Probe $8000 and $8800 for the stated RAM extents and write distinct bytes at $C000/$C800 to distinguish III B from III A. Exercise the partial-page and 5 MiB cases above. Project policy. |

[Service]: https://manuals.plus/m/4b9d3d135ea75460aa97ebe3b9a98b7b377636a762f8f276589c4dc070de717d.pdf
[SC notes]: https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt
[SG driver]: https://github.com/mamedev/mame/blob/14a711c3e117/src/mame/sega/sg1000.cpp
[Cart driver]: https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sega8/rom.cpp
[keyboard model]: https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sg1000_exp/sk1100.cpp
[Board survey]: https://consolemods.org/wiki/SG-1000:SG-1000_Model_Differences
[Video survey]: https://consolemods.org/wiki/SG-1000:Video_Output_Notes
[Pause wiring]: https://www.leadedsolder.com/2022/05/20/sg1000-clone-v1.html
[pad schematic]: https://nicole.express/2023/neo-geo-eat-your-heart-out.html
[Sega accessories]: https://www.sega.jp/history/hard/sg1000/devices.html
[Dahjee board]: https://www.msx.org/wiki/DahJee/Jumbo_8kB_RAM_Adapter
[40K boards]: https://www.smspower.org/forums/18196-SG100040KMapping
[Board identification]: https://www.smspower.org/forums/18914-LorettaNoShouzou
[TI]: https://peacockmedia.software/tms/TMS9918datasheet.pdf
[TI PSG]: https://map.grauw.nl/resources/sound/texas_instruments_sn76489an.pdf
[Zilog]: https://www.zilog.com/docs/z80/um0080.pdf
[Intel 8255A]: https://bitsavers.trailing-edge.com/components/intel/_dataBooks/1979_Intel_Peripheral_Design_Handbook.pdf#page=60
[U-0520]: ../../unknowns/U-0520-sg-board-revisions.md
[U-0521]: ../../unknowns/U-0521-sc-bus-contention.md
[U-0522]: ../../unknowns/U-0522-sc-matrix-ghosting.md
[U-0523]: ../../unknowns/U-0523-sg-cartridge-enables.md
[U-0524]: ../../unknowns/U-0524-sg-cold-state.md
[U-0528]: ../../unknowns/U-0528-sg-sc-bus-levels.md
[U-0529]: ../../unknowns/U-0529-sc-headerless-basic-board.md
