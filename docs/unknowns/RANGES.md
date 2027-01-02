<!-- SPDX-License-Identifier: MPL-2.0 -->
# Unknown number ranges

Every `U-NNNN` number belongs to one range of this table. Edit it by hand **once per plan**, when a
plan reserves its block, not once per pull request. `tools/unknowns_index.py --check` (run by
`tools/arch_lint.py`) parses the table and rejects overlapping ranges, a number outside every
range, and a file whose `system` is not in the Systems column of its range (`any` accepts all).

`python3 tools/unknowns_index.py --free` lists the unused numbers of each range. Parallel threads of
one plan take numbers from the sub-range of their own component.

| Range | Plan | Epic | Systems | Sub-ranges |
|---|---|---|---|---|
| U-0001..U-0699 | Mega Drive, 32X, Mega CD and Master System family | — | any | original ledger U-0001..U-0490 |
| U-0700..U-0759 | M-NGCD, Neo Geo CD | — | ngcd | |
| U-0760..U-0799 | Mega Drive family maintenance | — | md, 32x, mcd, 32xcd, sms, gg | |
| U-0800..U-0839 | M6, 32X CD | #60 | 32xcd, 32x | composition U-0800..U-0808; RAM carts U-0820..U-0823 |
| U-0860..U-0919 | M-MLD, Mega LD | — | mld | |
| U-0920..U-0959 | M14, music editor | #5 | md, mcd, 32x, ngcd, sms, gg, sg1000 | |
| U-0960..U-0999 | Mega Drive family maintenance | — | md, 32x, mcd, 32xcd, sms, gg | |
| U-1000..U-1079 | M-3DO, 3DO Interactive Multiplayer | #422 | tdo, 3do | S-3DO-SYS U-1000..U-1014; S-ARM60 U-1015..U-1024; S-MADAM U-1025..U-1044; S-CLIO-DSPP U-1045..U-1059; S-3DO-CD U-1060..U-1069; S-3DO-IO U-1070..U-1079 |
| U-1080..U-1089 | M-3DO, Portfolio OS debugging (`T-3DO-DBG3`) | #898 | tdo, 3do | |
| U-1100..U-1199 | M-NES, NES / Famicom | #353 | nes | PPU U-1110..U-1129; tier-1 and tier-2 boards U-1140..U-1149, U-1180..U-1189; FDS U-1160..U-1169 |
| U-1300..U-1359 | M-NGP, Neo Geo Pocket / Pocket Color | #350 | ngp | TLCS-900/H CPU U-1300..U-1311; TMP95C061 peripherals U-1312..U-1323; system U-1324..U-1335; K1GE/K2GE U-1336..U-1345; sound U-1346..U-1351; cartridge flash U-1352..U-1355; link cable U-1356..U-1359 |
| U-1400..U-1459 | M-A26, Atari 2600 | #317 | a2600, nes, full-pin 6502 | 6502/6507 U-1400..U-1409; TIA U-1410..U-1429; RIOT U-1430..U-1434; cartridges U-1435..U-1449, U-1459; controllers and TV standards U-1450..U-1458 |
| U-1460..U-1499 | M-A26 phase 6, ARM-assisted cartridges | #416 | a2600 | ARM7TDMI instruction set and exceptions U-1460..U-1469; LPC2103 flash/MAM/RAM/peripherals U-1470..U-1479; ARM time against the 6507 timeline U-1480..U-1485; DPC+ U-1486..U-1489; CDF/CDFJ/CDFJ+ U-1490..U-1495; board implementation U-1496..U-1498; spare U-1499 |
| U-1500..U-1599 | M-SNES, SNES / Super Famicom base console | #651 | snes | S-CPU/5A22 U-1500..U-1519; S-PPU1/S-PPU2 U-1520..U-1549; S-SMP/S-DSP U-1550..U-1569; cartridges/MSU-1 U-1570..U-1584; system/board/peripherals U-1585..U-1599 |
| U-1600..U-1694 | M-PCE, PC Engine / TurboGrafx-16 family | #854 | pce | HuC6280 CPU U-1600..U-1614; PSG U-1615..U-1624; video U-1625..U-1644; system U-1645..U-1659; CD U-1660..U-1679; LD-ROM² U-1680..U-1694 |
| U-1700..U-1759 | M-PCFX, NEC PC-FX | #856 | pcfx | V810 CPU U-1700..U-1711; board/system U-1712..U-1723; KING U-1724..U-1735; Rainbow/HuC6261 video U-1736..U-1745; SoundBox audio U-1746..U-1751; PC-FXGA U-1752..U-1759 |
| U-1800..U-1859 | M-A78, Atari 7800 | #535 | a7800, a5200, ym2151 | SALLY U-1800..U-1803; MARIA U-1804..U-1819; bus and BIOS U-1820..U-1827; cartridges U-1828..U-1835; POKEY U-1836..U-1841; controllers U-1842..U-1847; XM and HSC U-1848..U-1853; YM2151 U-1854..U-1859 |
| U-1900..U-1959 | M-A52, Atari 5200 | #438 | a5200, a7800 | SALLY U-1900..U-1904; ANTIC U-1905..U-1924; GTIA U-1925..U-1934; POKEY U-1935..U-1944; board, cartridges, controllers and BIOS API U-1945..U-1959 |
| U-2000..U-2079 | M-GB, Game Boy / Game Boy Color | #742 | gb, gba | SM83 CPU U-2000..U-2009; PPU U-2010..U-2029; APU U-2030..U-2039; system U-2040..U-2049; cartridges U-2050..U-2064; peripherals and link U-2065..U-2071; Super Game Boy U-2072..U-2075; tools U-2076..U-2079 |
| U-2200..U-2269 | M-LYNX, Atari Lynx | #370 | lynx | CPU U-2200..U-2209; Mikey U-2210..U-2229; Suzy U-2230..U-2249; cartridge U-2250..U-2259; I/O U-2260..U-2269 |
| U-2400..U-2479 | M-NG, Neo Geo AES / MVS cartridge | #816 | neogeo | system U-2400..U-2414; cartridge U-2415..U-2429; protection U-2430..U-2449; MVS U-2450..U-2464; audio and video U-2465..U-2479 |
| U-2600..U-2679 | M-GBA, Game Boy Advance | #458 | gba | CPU U-2600..U-2609; bus, DMA and timers U-2610..U-2624; PPU U-2625..U-2644; sound U-2645..U-2654; cartridge U-2655..U-2664; e-Reader U-2665..U-2669; system, BIOS and SIO U-2670..U-2679 |
| U-2800..U-2879 | M-JAG, Atari Jaguar / Jaguar CD | #523 | jaguar, jag | system U-2800..U-2809; bus U-2810..U-2819; GPU/DSP RISC core U-2820..U-2834; Object Processor and video U-2835..U-2841; blitter U-2842..U-2849; Jerry U-2850..U-2859; CD unit U-2860..U-2867; disc media U-2868..U-2871; controllers and cartridges U-2872..U-2879 |
| U-3000..U-3079 | M-SNES, cartridge chips and add-ons | #651 | snes | cartridge chips, MSU-1, BS-X/Sufami, XBAND, Super Game Boy (SGB) and tools |
| U-3100..U-3139 | M-A26 phase 7, optional Atari 2600 work | #317 | a2600 | Supercharger fast load U-3100..U-3109 (#1098); ELF cartridges and Cortex-M U-3110..U-3129 (#425); TIA as a music editor target U-3130..U-3135 (#428); spare U-3136..U-3139 |
| U-3200..U-3219 | E10.1, RetroAchievements | #159 | any | |
| U-3220 | M-UX, player and developer interface | #1031 | any | |
| U-3300..U-3379 | M-A8, Atari 400/800, XL, XE and XEGS | #1805 | a8 | board, banking, reset, keyboard and ROMs U-3300..U-3314; PIA U-3315..U-3319; SIO and drives U-3320..U-3339; media formats U-3340..U-3349; cartridges U-3350..U-3364; computer and PAL deltas for ANTIC, GTIA and POKEY U-3365..U-3374; spare U-3375..U-3379 |
| U-3400..U-3419 | Multi-machine bench (ADR-0040) | — | any | |
| U-3440..U-3449 | Mega Drive family region and Mega CD BIOS choice | #2123 | mcd | |
| U-3455..U-3499 | NES / Famicom boards added after M-NES | #2131 | nes | |
| U-3500..U-3699 | Issue wave of 2026-12-23: one block per issue, handed out by the architecture guardian | — | any | Pull requests of the wave add no row here; a block is named in the pull request that uses it |
| U-3700..U-3704 | Written power-on state, Atari Jaguar | #1919 | jag | |
| U-3705..U-3899 | Issue wave of 2026-12-23: one block per issue, handed out by the architecture guardian | — | any | Pull requests of the wave add no row here; a block is named in the pull request that uses it |
| U-3900..U-3959 | NES / Famicom boards added after M-NES, second block | #2131 | nes | second block of #2131, used when the first one is full |
| U-3960..U-3969 | Neo Geo, LSPC2 PAL mode | #975 | neogeo | a question an older file already asks is updated in that file |
| U-4000..U-5499 | Planned systems, research wave of 2026-12-23: one block per system, handed out by the architecture guardian | — | any | ColecoVision U-4000..U-4059; Channel F U-4060..U-4119; Virtual Boy U-4120..U-4179; Odyssey² U-4180..U-4239; Odyssey U-4240..U-4299; Intellivision U-4300..U-4359; WonderSwan U-4360..U-4419; Game.com U-4420..U-4479; PlayStation U-4500..U-4599; CD-i U-4600..U-4699; FM Towns Marty U-4700..U-4799; Saturn U-4800..U-4899; Amiga CD32 U-4900..U-4999; Pippin U-5000..U-5099; Nintendo 64 U-5100..U-5199; Dreamcast U-5200..U-5299; N-Gage U-5300..U-5399; Zeebo U-5400..U-5499. Pull requests of the wave add no row here. |
| U-5600..U-5639 | [Capcom CP System and CPS Changer](../research/cps1/plan.md) | — | arcade, cps_changer | Board and Changer U-5600..U-5609, video U-5610..U-5619, audio U-5620..U-5629, expansion U-5630..U-5639 |
| U-5640..U-5679 | [Capcom CP System II (CPS-2)](../research/cps2/plan.md) | — | arcade | Board, security and keys U-5640..U-5649; video and PPU U-5650..U-5659; audio and QSound U-5660..U-5669; inputs and expansion U-5670..U-5679 |
| U-5680..U-5719 | [Capcom CP System III (CPS-3)](../research/cps3/plan.md) | — | arcade | Board, SH-2, security, SIMM and CD U-5680..U-5689; video and PPU U-5690..U-5699; audio and PCM U-5700..U-5709; inputs and expansion U-5710..U-5719 |
| U-5720..U-5759 | [Sega System 32 and Multi 32](../research/system32/plan.md) | — | arcade | Board, V60 and I/O U-5720..U-5729; video, sprites and mixer U-5730..U-5739; audio, MultiPCM and YM3438 U-5740..U-5749; Multi 32 and expansion U-5750..U-5759 |
| U-5760..U-5799 | [Sega Model 1](../research/model1/plan.md) | — | arcade | Board, V60, comm and I/O U-5760..U-5769; TGP MB86233 U-5770..U-5779; 3D rasterizer and 2D tilegen U-5780..U-5789; sound board, 68000 and MultiPCM U-5790..U-5799 |
| U-5800..U-5819 | [Konami Frogger arcade board](../research/frogger/README.md) | — | arcade | Board, Z80s and 8255 I/O U-5800..U-5806; video, scroll, sprites and color PROM U-5807..U-5813; sound Z80, AY-3-8910 and filters U-5814..U-5819 |
| U-5820..U-5829 | [Tomy Pyūta Jr.](../research/pyuta/plan.md) | — | pyuta | Q1 through Q10 in research order |
| U-5840..U-5899 | [Sega NAOMI and NAOMI 2](../research/naomi/plan.md) | — | arcade | Mainboard and G1 U-5840..U-5849, DIMM U-5850..U-5859, MIE and JVS U-5860..U-5869, ELAN and CLX2 U-5870..U-5879, multiboard and links U-5880..U-5889, spare U-5890..U-5899 |
| U-5900..U-5939 | [Sammy Atomiswave](../research/atomiswave/plan.md) | — | arcade | Motherboard and boot U-5900..U-5909, cartridge and G1 U-5910..U-5919, cabinet and expansion I/O U-5920..U-5929, A/V and communications U-5930..U-5939 |
| U-5940..U-5979 | [IGS PGM](../research/pgm/plan.md) | — | arcade | Motherboard and I/O U-5940..U-5949, IGS023 video U-5950..U-5959, ICS2115 U-5960..U-5969, cartridges and protection U-5970..U-5979 |
| U-5980..U-6039 | [PlayStation-based arcade boards](../research/psx-arcade/plan.md) | — | arcade | Shared silicon U-5980..U-5989, System 11 and C352 U-5990..U-5999, ZN and FX-1 U-6000..U-6009, System 12 U-6010..U-6019, GV U-6020..U-6029, System 573 U-6030..U-6039 |
| U-6040..U-6079 | [Sega ST-V](../research/stv/plan.md) | — | arcade | Motherboard and boot U-6040..U-6049, cartridge and streams U-6050..U-6059, EEPROM and cabinet U-6060..U-6069, A/V and expansions U-6070..U-6079 |
| U-6080..U-6109 | [Sega Mega Drive-based arcade boards (System C/C2, Mega-Tech, Mega Play)](../research/md-arcade/plan.md) | — | arcade | System C/C2 board, palette and protection U-6080..U-6089; NEC µPD7759 speech chip U-6090..U-6094; Mega-Tech dual-screen, slots and timer U-6095..U-6101; Mega Play overlay, shared RAM and slots U-6102..U-6109 |
| U-6110..U-6129 | [Seta Aleck 64](../research/aleck64/plan.md) | — | arcade | Board, memory, clocks and A/V U-6110..U-6114; boot, PIF, CIC-5101 and cartridge U-6115..U-6119; JAMMA, I/O, DIPs and panels U-6120..U-6124; E90/E92 special hardware U-6125..U-6129 |
| U-6130..U-6159 | [Atari CoJag](../research/cojag/plan.md) | — | arcade | Board, clocks, CPUs and memory U-6130..U-6137; TOM/JERRY bus, banking and security U-6138..U-6143; IDE and HDD media U-6144..U-6149; lightgun, cabinet I/O and audio U-6150..U-6159 |
| U-6160..U-6189 | [Nintendo NES-based arcade boards (Vs. System and PlayChoice-10)](../research/nes-arcade/plan.md) | — | arcade | RGB PPUs U-6160..U-6165, Vs. boards and I/O U-6166..U-6173, Vs. mappers and protection U-6174..U-6179, PlayChoice-10 U-6180..U-6189 |
| U-6190..U-6209 | [Nintendo Super System and Super Famicom Box](../research/snes-arcade/plan.md) | — | arcade | NSS Z80 I/O and timing U-6190..U-6195; NSS OSD, PROM and shared S-3520CF RTC U-6196..U-6199; Super Famicom Box U-6200..U-6209 |
| U-6210..U-6229 | [Sega System E](../research/system-e/plan.md) | — | arcade | Board, clocks and banking U-6210..U-6213; dual 315-5124 video, sync and IRQs U-6214..U-6217; dual PSG audio U-6218..U-6219; MC-8123 protection U-6220..U-6222; controls, cabinets and DIPs U-6223..U-6226; spare U-6227..U-6229 |
| U-6230..U-6249 | [American Laser Games 3DO arcade](../research/tdo-arcade/plan.md) | — | arcade | Board, BIOS and Coyote I/O U-6230..U-6235; lightgun, trackball and cabinet inputs U-6236..U-6241; media, NVRAM and A/V U-6242..U-6246; spare U-6247..U-6249 |
| U-6250..U-6269 | [TourVisión](../research/tourvision/plan.md) | — | arcade | Board, clocks and reset U-6250..U-6254; 8155 I/O, controls and V1 U-6255..U-6258; cartridge slot and Game ID U-6259..U-6261; video and audio U-6262..U-6264; spare U-6265..U-6269 |
| U-6270..U-6289 | [Cubo CD32](../research/cubo-cd32/plan.md) | — | arcade | Board, clocks, BIOS and boot U-6270..U-6274; expansion, NVRAM, RTC and DIPs U-6275..U-6279; JAMMA, coin, hopper and touchscreen I/O U-6280..U-6284; PIC security and board revisions U-6285..U-6289 |
| U-6295 | OKI MSM6295 shared chip | — | msm6295 | |
| U-6300..U-6339 | [Rare / Midway Killer Instinct and Killer Instinct 2](../research/killer-instinct/plan.md) | — | arcade | CPU and motherboard U-6300..U-6309, IDE and retention U-6310..U-6319, video and cabinet U-6320..U-6329, DCS audio U-6330..U-6339 |
| U-6340..U-6389 | [Midway Zeus and Zeus II](../research/midway-zeus/plan.md) | — | arcade | C32 and board bus U-6340..U-6349, Zeus 1 graphics U-6350..U-6359, sound and cabinet U-6360..U-6369, Zeus II graphics and storage U-6370..U-6379, links and peripherals U-6380..U-6389 |
| U-6390..U-6449 | [SNK Hyper Neo Geo 64](../research/hyper-neogeo-64/plan.md) | — | arcade | Board, VR4300 and cartridge U-6390..U-6399, 3D U-6400..U-6409, 2D and mixing U-6410..U-6419, sound U-6420..U-6429, MCU and cabinet U-6430..U-6439, communications U-6440..U-6449 |
| U-6450..U-6489 | [Midway Mortal Kombat arcade (Y-Unit, T-Unit, Wolf Unit)](../research/midway-mk/plan.md) | — | arcade | TMS34010 CPU U-6450..U-6459; Y/T/Wolf Unit video and DMA U-6460..U-6469; Williams ADPCM and DCS sound boards U-6470..U-6479; PIC16C57 security, protection and cabinet I/O U-6480..U-6489 |
| U-6490 | M-RE-NEOGEO, Neo Geo reverse engineering | #4947 | ngcd | BIOS load attribution |
| U-6500..U-6539 | [Psikyo SH-2 arcade boards](../research/psikyo-sh2/plan.md) | #5275 | arcade | Clock, bus and IRQ U-6500..U-6509, PS6406B and PS6807 U-6510..U-6519, YMF278B and sound wiring U-6520..U-6529, cabinet, EEPROM and conversions U-6530..U-6539 |
| U-6540..U-6579 | [Atari System 2](../research/atari-system-2/plan.md) | #5293 | arcade | chips, board, video, sound and controls U-6540..U-6550, rest free |
| U-6580..U-6599 | [Irem M52 family](../research/irem-m52/plan.md) | #5294 | arcade | Clocks, CPU and bus U-6580..U-6584; video U-6585..U-6589; sound U-6590..U-6594; cabinet and DIPs U-6595..U-6599 |
| U-6600..U-6609 | [M-A26, XG-1 light gun](../adr/0020-atari-2600-family.md) | #5364 | a2600 | Trigger and aim U-6600, rest free |
| U-6610..U-6619 | [M-NGP, flash chip catalogue](../adr/0019-neo-geo-pocket-family.md) | #5455 | ngp | Commands above a small chip U-6610, rest free |

## Notes

- The ranges U-0001..U-0699, U-0760..U-0799 and U-0960..U-0999 were never reserved by a plan. They
  were written down when this table was created, around numbers that were already filed.
- U-0060 through U-0081 are unclassified known-bugs divergences whose subsystem is not yet
  identified. They carry their known-bugs id in the component field and must not be cited as
  evidence for any mechanism.
- M-3DO: the knowledge desk platform tag is `3do`.
- M-NGP: U-1357..U-1359 stay reserved. The Dreamcast cable (#311) and the wireless-unit questions
  (#312) extend U-1320 and do not take new numbers.
- M-PCE and M-PCFX: the ADR number and the `top-time` `DomainId` tag are not reserved here. Each
  takes the next free value when the family ADR merges.
- M-SNES uses the second block at U-3000 because M-GB had already reserved U-2000..U-2079. See
  [the numbering update in #677](https://github.com/Tower-of-Power/topemu/issues/677#issuecomment-7799333032).
- M-GB: see [ADR-0025](../adr/0025-game-boy-family.md) for the family contract. U-2018 through
  U-2023 (Barcode Boy, Pocket Sonar) use free PPU numbers because the cartridge and peripheral
  sub-ranges are full.
- M-GBA: U-2607 through U-2609 (cheat formats, #633) use the CPU spares because the other
  sub-ranges are full.
- M-NG: U-2426 through U-2429 (link cable) use the cartridge sub-range because the MVS sub-range is
  full and the link hardware sits on the cartridge. U-2438, U-2439, U-2440, U-2443, U-2447 and
  U-2449 use free numbers of the protection sub-range because the system, cartridge and MVS
  sub-ranges are full.
- Stage 2 implementation questions take the free numbers of their component's sub-range.
