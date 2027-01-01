# NES / Famicom / Famicom Disk System compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

NES, Famicom and Famicom Disk System support is in development (M-NES).

Owner-verified results: none recorded yet.

## How to report

Search [Tower-of-Power/games](https://github.com/Tower-of-Power/games) by the
full SHA-1 and catalogue title. A result is one record per dump in `compat/`,
changed with a pull request. Open an issue only for a game with a problem, with the
[problem form](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml).
Open one issue per system, game and region, omit `(World)` from the title, and list
revisions in the issue body. If the game has an issue, comment there with the
[test report template](https://github.com/Tower-of-Power/games/blob/main/templates/test-report.md).

| System | Issue title | Games label |
| --- | --- | --- |
| NES / Famicom | `[NES] Game (Region)` | [`sys:nes`](https://github.com/Tower-of-Power/games/labels/sys%3Anes) |
| Famicom Disk System | `[FDS] Game (Region)` | [`sys:fds`](https://github.com/Tower-of-Power/games/labels/sys%3Afds) |

Include the edition, CRC32, MD5, SHA-1 and byte size for each dump. Identify
the bytes hashed, such as a cartridge payload or a headered or headerless
FDS image or Quick Disk image. Record the TopEmu version and full commit,
OS, region or timing profile, cartridge mapper and submapper if known, and
any enabled patches or cheats. For FDS, include the BIOS hash and disk side
and describe any side swaps. Add the input steps and what you observed in
video, audio, or saves. Share hashes and metadata only. File emulator bugs
in the [TopEmu tracker](https://github.com/Tower-of-Power/topemu/issues) and
link the game report.

### Reporting legend

Use the furthest state supported by evidence for the exact edition and build.

| State | Evidence |
| --- | --- |
| `state:untested` | No accepted test evidence for this dump. |
| `state:nothing` | Boot fails or shows no observable progress. |
| `state:loads` | Execution begins. |
| `state:intro` | A title or menu screen or a response to Start was verified. |
| `state:ingame` | Gameplay was reached. Completion remains unverified or blocked. |
| `state:playable` | A full playthrough completed with documented problems. |
| `state:perfect` | A full playthrough completed without known problems in the tested configuration. |

## Static board census

The census groups local files by the board families in the NES support plan.
A tier indicates header coverage for that plan. Runtime compatibility also
depends on the submapper, board configuration and emulation status.

| Support tier | Header evidence |
| --- | --- |
| Tier 1 Core | NROM (0), discrete boards (2, 3, 7, 11, 34, 66, 71), MMC1 (1, 155), MMC3/MMC6/DxROM (4, 206), MMC2/MMC4 latches (9, 10), VRC2/4 (21, 22, 23, 25), FME-7 (69) |
| Tier 1 Expansion Audio | VRC6 (24, 26), VRC7 (85), N163 (19), MMC5 (5) |
| FDS | Headered or headerless Famicom Disk System and Quick Disk containers |
| NSF / Music | NSF and NSFe signatures |
| Deferred Arcade | Vs. System (#315), PlayChoice-10 (#316), and nonzero NES 2.0 extended console types |
| Tier 2 | Other parsed mappers and UNIF boards outside the Tier 1 mapping |
| Unknown / Malformed | Unrecognized or headerless inputs, malformed envelopes and unreadable files |

Mapper 69 counts toward Tier 1 Core. Sunsoft FME-7 and 5A lack the 5B's
expansion audio. The report counts explicit UNIF Sunsoft FME-7 and Sunsoft 5B
board declarations separately and marks mapper-only evidence as unspecified.

### Run against a local set

```sh
TOP_NES_SET_DIR=/path/to/set python3 tools/nes_census.py
```

Pass `--dir` to override the environment variable and `--json` for JSON output.
The scan recurses through regular files with case-insensitive extensions
`.nes`, `.unf`, `.unif`, `.fds`, `.qd`, `.nsf` and `.nsfe`. It skips
symlinks and uses signatures and framing to determine the container. NSF and
NSFe use signature recognition. The scan checks container lengths using file
sizes, skips program and graphics payloads, and never executes media. Reports
contain aggregate counts and percentages, with no titles, filenames or paths.

Mapper and timing rows describe header evidence. Submapper rows identify the
mapper and submapper together, with iNES 1.0 submappers left unspecified.
Console counts use the header's console class, expansion-device hints and
recognized UNIF board metadata. Headerless identification by payload hash and
per-game overrides require the runtime loader. Percentages use all scanned
candidate files as the denominator, including malformed and unknown inputs.
Each file contributes once to the tier totals.

### Retail set coverage

No retail ROM set is committed or was available for this census. The
[test-ROM hash manifest](../../corpus/testroms/nes.sha256) identifies test media
and contains no headers to census. No retail coverage figure has been
published. To populate this table, point `TOP_NES_SET_DIR` at a local retail set
and use the aggregate tier counts and percentages from the report.

| Support tier | Retail file count | Share of retail set |
| --- | ---: | ---: |
| Tier 1 Core | Unmeasured | Unmeasured |
| Tier 1 Expansion Audio | Unmeasured | Unmeasured |
| **Tier 1 total** | **Unmeasured** | **Unmeasured** |
| FDS | Unmeasured | Unmeasured |
| NSF / Music | Unmeasured | Unmeasured |
| Deferred Arcade | Unmeasured | Unmeasured |
| Tier 2 | Unmeasured | Unmeasured |
| Unknown / Malformed | Unmeasured | Unmeasured |

## Implemented tier-2 cartridge mappers

The staged loader and core implement 162 tier-2 mapper IDs. Together with the
19 Tier 1 Core IDs and five Tier 1 Expansion Audio IDs, these account for
186 cartridge mapper IDs.
The census reports `implemented_tier_2` as a count and percentage of all
scanned files based on mapper ID. Retail file coverage remains unmeasured.

| Board family | Mapper IDs and submappers |
| --- | --- |
| Bandai FCG and LZ93D50 | 16.0/4/5, 153.0, 159.0 |
| Bandai Datach Joint ROM System | 157.0 |
| Bandai Oeka Kids | 96.0 |
| Bandai Karaoke Studio | 188.0 |
| Family Noraebang (Korean karaoke) | 515.0 |
| Konami QTa adapter (VRC5) | 547.0 |
| MMC3 TxSROM and TQROM | 118.0, 119.0 |
| MMC3 multi-game boards | 37.0, 47.0 |
| Nintendo UNROMA and UN1ROM | 180.0/1/2, 94.0/1/2 |
| Nintendo CPROM | 13.0 |
| Nintendo CNROM with CHR-ROM disable | 185.4/5/6/7 |
| Nintendo NES-EVENT | 105.0 |
| Nintendo NES-EVENT2 (retroUSB) | 555.0 |
| Irem IF-12 and Jaleco JF-16 | 78.0/1/3 |
| Action 53 | 28.0 |
| Jaleco SS 88006, JF-05/10 and JF-11/14 | 18.0, 87.0, 140.0 |
| Jaleco JF-13, JF-17 and the JF-17 variant | 86.0, 72.0, 92.0 |
| Irem G-101, H3001 and TAM-S1 | 32.0/1, 65.0, 97.0 |
| Irem board with split nametable RAM (77) | 77.0 |
| Cony and Yoko boards | 83.0/1/2/3, 264.0 |
| J.Y. Company JY830623C, Daou DIS23C01 and Subor DANCE2000 | 91.0, 156.0, 518.0 |
| J.Y. Company ASIC | 90.0, 209.0, 211.0 |
| Taito TC0190, TC0690, X1-005, X1-005A and X1-017 | 33.0, 48.0/1, 80.0, 207.0, 552.0 |
| Tengen RAMBO-1 and 800037 | 64.0, 158.0 |
| Pegasus Golden Five and Future Media | 104.0, 117.0 |
| Dongda PEC-586 (Chinese), Subor Karaoke and Hongda / Subor C/E BASIC | 257.2, 514.0, 560.0/1 |
| Gouder SL-1632 and SOMARI-P, Flying Star BMW8544 and EJ-006-1 | 14.0, 116.0/1/2, 292.0, 91.1 |
| TF1201, unmarked VRC4 clone with CIRAM overlay and Waixing FS306 | 298.0, 542.0, 544.0 |
| EduBank Cocoma Pack and Jncota FS005 variant | 516.0, 523.0 |
| Tengen 800008 / Sachen SA-008-A | 148.0 |
| Waixing MMC3 with CHR latches and VRC4 variants | 165.0, 252.0, 253.0 |
| TEC9719, ING003C and ING-022 | 126.0, 422.0/1, 534.0/1 |
| Subor educational computer | 167.0 |
| Address latch, AVE Maxi 15 and EH8813A | 216.0, 234.0, 519.0 |
| Sunsoft-1, Sunsoft-2, Sunsoft-3 and Sunsoft-4 | 184.0, 93.0 and 89.0, 67.0, 68.0/1 |
| Bandai 74x161/161/32 | 70.0, 152.0 |
| Konami VRC1 and VRC3 | 75.0, 73.0 |
| AVE NINA-03/06 and HES multicart | 79.0, 113.0 |
| Namco 3433/3443, 3453, 175 and 340 | 88.0, 154.0, 210.0/1/2 |
| Namcot 3446 and 3425 | 76.0, 95.0 |
| Camerica Quattro | 232.0/1 |
| Mi Hun Che, C&E Decathlon, JY-066, Subor 045N and LOGO, DREAMTECH01, A65AS, Sachen 3014 and 3013 | 27.0, 244.0, 285.0/1, 481.0, 497.0, 521.0, 533.0, 553.0 |
| Small unlicensed latch boards | 38.0, 41.0, 107.0, 133.0, 143.0, 144.0, 145.0, 149.0, 193.0 |
| RT-01 test cartridge | 328.0 |
| Hwang Shinwei 3D-BLOCK (NROM with a PIC16C54) | 355.0 |
| Waixing FS304 and FS305, Nanjing FC-001, Jncota | 162.0, 178.0/1/2, 163.0, 551.0 |
| Dongda PEC-9588 / Yancheng cy2000-3 and Yancheng YC-03-09 (93C66) | 164.0, 558.0 |
| RacerMate Challenge II | 168.0 |
| Waixing MMC3 + T9552, Gouder Street Fighter IV / JJ-01 and Sachen SA-9602B | 4.5, 249.0, 208.0/1, 513.0 |
| Sachen 8259A/B/C/D | 141.0, 138.0, 139.0, 137.0 |
| Sachen SA-015/SA-630 and SA-020A | 150.0, 243.0 |
| TXC 05-00002-010 and JV001 boards | 36.0, 132.0, 173.0, 136.0, 147.0, 172.0 |
| Waixing 43-393 and FS308 (MMC3 clones with CHR-RAM) | 74.0, 192.0 |
| Kasheng H2288 and A9461, Xiangfeng Cartoon, Sachen SHERO and VRAM board, Rex Soft KOF97 | 123.0, 198.0, 219.0, 262.0, 263.0, 512.0 |
| Kasheng A9711/A9713, Waixing FS303 and FS309 (MMC3 clones) | 121.0, 195.0, 199.0 |
| 8025 enhanced MMC3 | 176.0/1/2/3/4/5 |
| MMC3 clones with one extra latch or wire | 12.0, 187.0, 191.0/1, 194.0, 245.0 |
| AA6023 (enhanced MMC3) | 268.0/1/2/3, 224.0 |
| TXC 01-22017-000, Kasheng SFC-02B and scrambled MMC3 clones | 189.0, 115.0, 114.0/1 |
| GA23C multicart, UNL-8237 and UNL-8237A | 45.0, 215.0/1 |
| Mapper 112 (scrambled Namco 108 relative) | 112.0 |
| Latch boards with work RAM and address-latch multicarts | 177.0, 240.0, 241.0, 227.0, 242.0 |

## Accepted mappers and submappers

The loader (`crates/top-cart/src/nes/loader.rs`) and
tier-2 profile table (`crates/top-cart/src/nes/tier2/geometry.rs`) accept 186
mapper IDs: 24 Tier 1 IDs (19 Core and five Expansion Audio) and 162 Tier 2
IDs. Mapper 148.0 (reported in [#2131](https://github.com/Tower-of-Power/topemu/issues/2131))
uses the [tier-2 latch](../../crates/top-cart/src/nes/tier2.rs) added by
[#2142](https://github.com/Tower-of-Power/topemu/pull/2142). The public
database lists Tengen Tetris with 32 KiB PRG, 16 KiB CHR and vertical
mirroring. The PRG select
therefore wraps while the low CHR bit switches banks. The Sachen address
decode remains [open](../unknowns/U-3455-nes-sachen-sa-008-a-latch-decode.md).

### Tier 1 (`loader.rs::validate_mapper`)

| Mapper | Accepted submappers | Mapper | Accepted submappers | Mapper | Accepted submappers |
| ---: | --- | ---: | --- | ---: | --- |
| 0 | 0 | 10 | 0 | 25 | 0–3 |
| 1 | 0, 5 | 11 | 0–2 | 26 | 0 |
| 2 | 0–2 | 19 | 0, 2–5 | 34 | 0–2 |
| 3 | 0–2 | 21 | 0–2 | 66 | 0–2 |
| 4 | 0–1, 3–5 | 22 | 0 | 69 | 0–2 |
| 5 | 0 | 23 | 0–3 | 71 | 0–1 |
| 7 | 0–2 | 24 | 0 | 85 | 0–2 |
| 9 | 0 | 155 | 0 | 206 | 0–1 |

### Tier 2 (`tier2/geometry.rs::profile`)

| Accepted mappers and submappers |
| --- |
| 4 (5), 12 (0), 13 (0), 14 (0), 16 (0, 4–5), 18 (0), 27 (0), 28 (0), 32 (0–1), 33 (0), 36 (0) |
| 37 (0), 38 (0), 41 (0), 45 (0), 47 (0), 48 (0–1), 64 (0), 65 (0) |
| 67 (0), 68 (0–1), 70 (0), 72 (0), 73 (0), 74 (0), 75 (0), 76 (0) |
| 77 (0), 78 (0–1, 3), 79 (0), 80 (0), 81 (0), 83 (0–3), 86 (0), 87 (0) |
| 88 (0), 89 (0), 90 (0), 91 (0–1), 92 (0), 93 (0), 94 (0–2), 95 (0), 96 (0), 97 (0) |
| 104 (0), 105 (0), 107 (0), 112 (0), 113 (0), 114 (0–1), 115 (0), 116 (0–2), 117 (0), 118 (0), 119 (0) |
| 121 (0), 123 (0), 126 (0), 132 (0), 133 (0), 136 (0), 137 (0), 138 (0), 139 (0) |
| 140 (0), 141 (0), 143 (0), 144 (0), 145 (0), 147 (0), 148 (0), 149 (0) |
| 150 (0), 152 (0), 153 (0), 154 (0), 156 (0), 157 (0), 158 (0), 159 (0), 162 (0), 163 (0) |
| 164 (0), 165 (0), 167 (0), 168 (0), 172 (0), 173 (0), 176 (0–5), 177 (0), 178 (0–2), 180 (0–2) |
| 184 (0), 185 (4–7), 187 (0), 188 (0), 189 (0), 190 (0), 191 (0–1), 192 (0), 193 (0) |
| 194 (0), 195 (0), 198 (0), 199 (0), 207 (0), 208 (0–1), 209 (0), 210 (0–2), 211 (0), 215 (0–1), 216 (0), 219 (0), 224 (0) |
| 227 (0), 228 (0), 232 (0–1), 234 (0), 240 (0), 241 (0), 242 (0), 243 (0), 244 (0) |
| 245 (0), 246 (0), 249 (0), 250 (0), 252 (0), 253 (0), 257 (2), 262 (0), 263 (0), 264 (0), 268 (0–3), 285 (0–1), 292 (0), 298 (0), 328 (0), 355 (0), 422 (0–1) |
| 481 (0), 497 (0), 512 (0), 513 (0), 514 (0), 515 (0), 516 (0), 518 (0), 519 (0), 521 (0), 523 (0), 533 (0), 534 (0–1) |
| 542 (0), 544 (0), 547 (0), 551 (0), 552 (0), 553 (0), 555 (0), 558 (0), 560 (0–1) |

[Family Noraebang](../../crates/top-cart/src/nes/tier2/noraebang.rs) (`515.0`)
covers five unlicensed Korean karaoke entries (`1024 KiB` base cartridge plus
`128 KiB` and `512 KiB` external expansion song cartridges placed before the
final `1 MiB` internal ROM, up to `3072 KiB` total PRG-ROM, `8 KiB` unbanked
CHR-RAM, fixed vertical or horizontal mirroring, no PRG-RAM/battery, and no
bus conflicts). Selecting external ROM (`R = 0`) with no expansion cartridge
present returns open bus; `$C000–$FFFF` stays fixed to the final 16 KiB bank
of internal ROM. `$6000`/`$6001` FM writes drive a sibling `top-ym2413`
(`K-663A` OPLL clone) synthesizer clocked at 3.579545 MHz with full 9-channel
melody and 5-voice rhythm support, serialized in an optional `NOPL` v1 chunk
so `NESC` v13 and all existing board identities remain unchanged. The `GM0832`
microphone ADC (`$C002`/`$C003`/`$6003`) is modeled as a cleanly isolated
deterministic SPI latch returning idle silence on `$6003` bit 7.
[U-3915](../unknowns/U-3915-nes-family-noraebang-515.md) records the remaining
decode, ADC, `R $6000`, and `K-663A` mix questions. Tests use synthetic images
only.

[J.Y. Company ASIC](../../crates/top-cart/src/nes/tier2/jy_company.rs)
(`90.0`, `209.0`, `211.0`) covers 18 unlicensed entries (plus larger multicart
populations up to 2048 KiB PRG-ROM and 2048 KiB CHR-ROM, optional 8 KiB
PRG-RAM/NVRAM, or 8 KiB CHR-RAM). All three mapper wirings share PRG modes
0–3 (including Mode 3 bit reversal and 512 KiB outer blocks), CHR modes 0–3
with 256 KiB outer blocks, the 8×8 hardware multiplier, scratch RAM, and the
prescaled IRQ counter (M2, unfiltered PPU A12 rise, PPU read, and CPU write).
Mapper `90.0` restricts nametables to standard `$D001` mirroring, `209.0`
gates extended/ROM nametables on `$D000.5` and enables MMC2-style 4 KiB CHR
latches, and `211.0` enables extended/ROM nametables unconditionally; PPU
writes to ROM-mapped nametable quadrants continue to update underlying CIRAM.
Extra ASIC registers serialize in an optional `NJYC` v1 chunk so `NESC` v13
and all existing board identities remain unchanged.
[U-3914](../unknowns/U-3914-nes-jy-company-asic.md) records the remaining
outer-bank, `$5802`, funky IRQ and reset questions. Tests use synthetic images
only.

[Waixing T9552](../../crates/top-cart/src/nes/tier2/t9552.rs),
[the 93C66 Microwire boards](../../crates/top-cart/src/nes/tier2/microwire_93c66.rs),
[RacerMate Challenge II](../../crates/top-cart/src/nes/tier2/racermate.rs),
[Waixing 178.1](../../crates/top-cart/src/nes/tier2/waixing.rs), and
[Gouder 208 and Sachen SA-9602B](../../crates/top-cart/src/nes/tier2/mmc3_extra.rs)
cover 28 unlicensed entries across seven board families (plus the documented
`208.1` variant). Mapper `4.5` mounts in `Tier2Board` so Tier 1 `MMC3` state is
unchanged. Mapper `249.0` is the same board with the ROM file in another order;
it mounts with 256 or 512 KiB PRG-ROM and 256 KiB CHR-ROM. Mappers `164.0` and `558.0` share the 512-byte 93C66 (`ORG = GND`)
Microwire EEPROM engine; `164.0` also supports simultaneous volatile 2 or 8 KiB
work RAM and 1 bpp pattern-table addressing, while `558.0` distinguishes 512-byte
EEPROM and 8 KiB battery SRAM populations by PRG-NVRAM size. Mappers `168.0`
and `513.0` (`UNL-SA-9602B`) track durable CHR-NVRAM; RacerMate's exercise-bike
peripheral (`0x2C`), `178.1`'s live infrared receiver and the sound of the LPC
speech chip on `178.2` remain unimplemented. That chip always reports ready.
[U-3913](../unknowns/U-3913-nes-microwire-t9552-racermate-and-mmc3-extra.md)
records the remaining reset, timing and wiring assumptions. Tests use synthetic
images only.

[Pegasus Golden Five](../../crates/top-cart/src/nes/tier2/pegasus.rs),
[Future Media](../../crates/top-cart/src/nes/tier2/future_media.rs) and
[the four educational and karaoke variants](../../crates/top-cart/src/nes/tier2/education.rs)
cover six unlicensed entries. The census includes Subor C/E BASIC (560.1).
The Hongda wiring (560.0) is documented separately and adds no census entry.
Mapper 257.0 resolves by PRG size. Only the 512 KiB Chinese variant mounts.
Tape input is idle. Subor Karaoke uses Dendy timing and 8 KiB work RAM,
inferred when the header omits it. The tests use synthetic images.
[U-3912](../unknowns/U-3912-nes-pegasus-future-and-education.md)
records the timing, reset and graphics wiring assumptions.

[Gouder, Flying Star and EJ-006-1](../../crates/top-cart/src/nes/tier2/huang.rs)
cover ten unlicensed catalogue entries. SL-1632 switches between VRC2 and
MMC3. SOMARI-P adds a serial MMC1 mode with different reset and PRG wiring
across its three single-game variants. BMW8544 transfers the last CPU
write to a CHR latch on a read from $6000–7FFF. EJ-006-1 clocks its IRQ
from M2 and has selectable mirroring. The loader also accepts UNIF
`UNL-SL1632` and `UNL-DRAGONFIGHTER`. The 116.3 reset multicart stays
refused. [U-3911](../unknowns/U-3911-nes-huang-latches-and-irq.md)
records the remaining timing and wiring questions. Evidence is limited
to header coverage and synthetic tests.

[Six boards with extra address decoding](../../crates/top-cart/src/nes/tier2/wired_boards.rs)
cover seven unlicensed catalogue entries. Mapper 158 drives nametables
from RAMBO-1 CHR outputs. Mapper 298 also accepts UNIF `UNL-TF1201`.
Mapper 516 selects outer banks by address. Mapper 523 uses 2 KiB
pattern banks and fixed mirroring. Mapper 542 maps ROM at $6000 and
can switch one pattern slot to CIRAM. Mapper 544 selects each nametable
independently and overlays 2 KiB of pattern RAM on selected ROM banks.
Only 523 and 544 have battery-backed RAM (8 KiB each).
[U-3910](../unknowns/U-3910-nes-board-decode-and-irq.md) records wiring
and timing assumptions. Tests use synthetic images only.

[Six unlicensed MMC3 boards](../../crates/top-cart/src/nes/tier2/mmc3_variants.rs)
cover nine entries in the census below. The loader accepts the listed
chip populations and the UNIF names `UNL-H2288`, `UNL-SHERO` and `UNL-KOF97`.
Mapper 198 saves only the battery-backed 8 KiB at $6000. Mapper 262
requires four-screen mirroring. Mapper 512 can switch between two console
nametables and four separate cartridge pages. The SHERO jumper is fixed low.
[U-3909](../unknowns/U-3909-nes-mmc3-variant-wiring.md) records the remaining
wiring and reset questions. Tests use synthetic images only.

[Unlicensed discrete boards](../../crates/top-cart/src/nes/tier2/simple_latches.rs)
cover nine entries in the census below. Mapper 27 accepts the 32 KiB PRG
and 8 KiB CHR layout assigned to Mi Hun Che. Mapper 285 accepts JY-066
(submapper 1) and A65AS (submapper 0) with 128 or 512 KiB PRG and no work RAM. The loader also
recognizes the unambiguous UNIF names `BMC-GF-401CD` and `DREAMTECH01`.
[U-3908](../unknowns/U-3908-nes-discrete-latch-wiring.md) records limits of
the register evidence. Only synthetic cartridges are covered by the tests.

[RT-01](../../crates/top-cart/src/nes/tier2/rt01.rs) (`328.0`) covers one
Russian test cartridge. Two areas of its EPROM have unstable bits, and the
program checks that they change. TopEmu makes them from a saved read counter,
so replays and restored states repeat the same values. The loader also accepts
UNIF `UNL-RT-01`. [U-3925](../unknowns/U-3925-nes-mapper-328-weak-bits.md)
records what is not known about the cells. Tests use synthetic images only.

[3D-BLOCK](../../crates/top-cart/src/nes/tier2/three_d_block.rs) (`355.0`) covers
two unlicensed entries. A PIC16C54 on the cartridge watches the CPU address bus
and drives /IRQ, and TopEmu
[runs its program](../../crates/top-nes/src/three_d_block.rs). The NES 2.0 image
must carry that program as one miscellaneous ROM of 1024 bytes. An image without
it, and any UNIF image, is refused with that reason.
[U-3926](../unknowns/U-3926-nes-3d-block-pic-clock.md) records the clock phase and
reset questions. Tests use synthetic programs only; the two games were not run.

[Datach 157.0](../../crates/top-cart/src/nes/tier2/datach.rs) covers seven
licensed entries. The reader has 8 KiB of unbanked CHR-RAM and a shared
256-byte EEPROM. NES 2.0 byte 10 describes only the optional 128-byte
cartridge EEPROM. The core exposes both save regions and accepts timed
scanner levels through `NesExt::nes_datach_scan`. Desktop barcode entry
and automatic persistence of the shared reader save remain outstanding.
[U-3903](../unknowns/U-3903-nes-datach-reader.md) records the sensor and
reset assumptions. These are synthetic board tests, with no retail play
claim.

[Konami QTa 547.0](../../crates/top-cart/src/nes/tier2/qta.rs) covers four
licensed entries in NES 2.0 format. It expects combined adapter and cartridge
PRG, the unpadded 128 KiB font and three 8 KiB RAM chips. Only the cartridge
RAM persists. Synthetic tests cover background fetches, IRQs and state
restore. [U-3904](../unknowns/U-3904-nes-qta-decode.md) records the remaining
hardware questions. Retail operation and padded UNIF images are unverified.

[Bandai Karaoke Studio 188.0](../../crates/top-cart/src/nes/tier2/karaoke.rs)
accepts the 128 KiB base unit or a combined image with a 128 KiB song
cassette appended. An empty slot returns open bus. The tethered microphone
reads idle with both buttons released. Live input is unavailable and retail
operation is unverified. [U-3905](../unknowns/U-3905-nes-karaoke-reset.md) covers
startup and reset.

[Bandai Oeka Kids 96.0](../../crates/top-cart/src/nes/tier2/oeka.rs)
covers two licensed cartridges. It switches 32 KiB PRG banks and selects
rows of pattern RAM on PPU address transitions. The loader preserves the
tablet hint. The separate DA-15 drawing tablet is unimplemented.
[U-3906](../unknowns/U-3906-nes-oeka-latches.md) covers the initial latches.

[NES-EVENT2 555.0](../../crates/top-cart/src/nes/tier2/event2.rs)
covers the NES 2.0 entry for the retroUSB reproduction of Nintendo Campus
Challenge 1991. It combines MMC3 banking and IRQs with a polled M2 timer
at switch setting 4. [U-3907](../unknowns/U-3907-nes-event2-wiring.md)
records the wiring assumptions. Both boards have synthetic tests only.

Submapper `185.0` is intentionally refused because iNES 1.0 headers do not
state which value enables CHR-ROM.

## Missing mappers and submappers (public catalogue census)

**Source.** NewRisingSun's NES 2.0 header database, `nes20db.xml` (dated
`2026-09-26`), read from
[Eggmansworld/Eggmans_NRSVault_Mini](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml).
The Git blob is `6984216187b7e7aa7d903f9a177645dcbf402b1f`.
Board names come from the [NESdev mapper index](https://www.nesdev.org/wiki/Mapper)
and its linked pages (single-source), summarized in
`crates/top-cart/src/nes/loader/families.rs`.

**Method.** Entries come from the database's `Licensed *` folders (`Japan`,
`North America`, `PAL`, `South Korea`) and `Unlicensed *` folders (`China`,
`Taiwan`, `North America`, `Elsewhere`, `Russia`, `Japan`, `South Korea`).
Split each game comment on `;` followed by a space. Count distinct paths
after removing version tags matching ` [(](rev|v)[0-9][^)]*[)]`. This counts
regional aliases of one dump separately. The [original issue census](https://github.com/Tower-of-Power/topemu/issues/2131#issuecomment-7979777360)
used a different title grouping. A dump here is one XML game record.
Exclude the homebrew, multicart, bootleg, hack, prototype, plug-and-play
and bad dump folders. Standard
NES/Famicom cartridges (`console type="0"`) are counted separately from arcade
and extended-console entries. Compare each mapper and submapper to the
accepted lists above, before checking memory sizes, peripherals or timing.
These counts measure header coverage only.

| Category | Total entries | `console type="0"` entries | Missing mappers (`type="0"`) | Missing entries (`type="0"`) |
| --- | ---: | ---: | ---: | ---: |
| Licensed | 3281 | 3212 | 0 | 0 |
| Unlicensed | 1091 | 1083 | 7 | 8 |

Every licensed standard-console mapper ID in this census now has a board
implementation. Submapper coverage and peripheral support are separate.

### Missing unlicensed mappers (`console type="0"`)

| Mapper | Entries | Dumps | Board family / notes |
| ---: | ---: | ---: | --- |
| 258 | 2 | 1–2 | [U-3917](../unknowns/U-3917-nes-mapper-258-158b-protection.md): protection reads |
| 170 | 1 | 1 | [U-3916](../unknowns/U-3916-nes-mapper-170-protection.md): protection registers |
| 329 | 1 | 1 | [U-3918](../unknowns/U-3918-nes-mapper-329-keyboard.md): PC keyboard interface |
| 440 | 1 | 1 | [U-3919](../unknowns/U-3919-nes-mapper-440-rec-9388.md): register map |
| 442 | 1 | 1 | [U-3920](../unknowns/U-3920-nes-mapper-442-golden-key.md): register map |
| 517 | 1 | 1 | [U-3921](../unknowns/U-3921-nes-mapper-517-microphone-adc.md): microphone converter |
| 559 | 1 | 1 | [U-3922](../unknowns/U-3922-nes-mapper-559-sanguo-zhi-2.md): register map |

The loader refuses each of these with the name of the board.

### Missing submappers of mounted mappers (`console type="0"`)

| Mapper.submapper | Category | Entries | Dumps | Notes |
| --- | --- | ---: | ---: | --- |
| 1.8 | Licensed | 1 | 1 | Single patched dump |
| 163.1 | Unlicensed | 1 | 1 | Nanjing NJ-YUYIN0106, [U-3923](../unknowns/U-3923-nes-mapper-163-1-adpcm.md): connection of the ADPCM chip |
| 257.1 | Unlicensed | 1 | 1 | Russian PEC-586, [U-3924](../unknowns/U-3924-nes-pec-586-russian.md): register map |

### Entries outside `console type="0"`

| Console type | Entries | Dumps | Notes |
| --- | ---: | ---: | --- |
| Vs. System (`type="1"`, `Vs. System\` folder) | 53 | 53 | 39 on mapper 99, 8 on 206, 2 each on 2 and 75, 1 each on 1 and 67; tracked in #315 |
| PlayChoice-10 (`type="2"`) | 54 | 55 | Deferred arcade hardware; tracked in #316 |
| Famiclone w/ decimal (`type="3"`) | 2 | 2 | Mapper 0 |
| UM6578 (`type="11"`) | 6 | 7 | Mapper 405 (5) and 602 (one entry, two revisions), different console chip, not a cartridge board |
| Famicom Network System (`type="12"`) | 15 | 26 | Mapper 1.6 (2ME board with modem) |

## Remaining cartridge tranches for #2131

The [earlier plan](https://github.com/Tower-of-Power/topemu/issues/2131#issuecomment-7997367981)
has landed through licensed tranche I and all eleven unlicensed groups
U1–U11 (with the variant and peripheral gaps listed above). The patched 1.8
header alone does not establish a new board.

No documented board remains. The submapper counts are separate from the 8
entries.

| Order | Mappers or variants | Scope and dependencies |
| --- | --- | --- |
| Evidence first | 170, 258, 329, 440, 442, 517, 559, 163.1, 257.1 | Public documentation gives no register map or protocol. Each has an unknown file (U-3916 to U-3924) that says what to measure. Keep them refused. |

For each PR, document the hardware and open questions, exercise synthetic
images through the loader and a save/load cycle, and remove only the refusal
names that now mount. If a board needs more state than the tier-2 registers
provide, settle its layout before implementing it. Existing boards must keep
their boot identities, epochs and file layouts.
