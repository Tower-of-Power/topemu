# NES / Famicom / Famicom Disk System compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

NES, Famicom and Famicom Disk System support is in development (M-NES).

Owner-verified results: none recorded yet.

## How to report

Search [Tower-of-Power/games](https://github.com/Tower-of-Power/games) by the
full SHA-1 and catalogue title. Comment on the existing game issue using the
[test report template](https://github.com/Tower-of-Power/games/blob/main/templates/test-report.md).
Use the [game entry form](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml)
if the game is missing. Open one issue per system, game and region, omit
`(World)` from the title, and list revisions in the issue body.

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

The staged loader and core implement 107 tier-2 mapper IDs. Together with the
19 Tier 1 Core IDs and five Tier 1 Expansion Audio IDs, these account for
131 cartridge mapper IDs.
The census reports `implemented_tier_2` as a count and percentage of all
scanned files based on mapper ID. Retail file coverage remains unmeasured.

| Board family | Mapper IDs and submappers |
| --- | --- |
| Bandai FCG and LZ93D50 | 16.0/4/5, 153.0, 159.0 |
| MMC3 TxSROM and TQROM | 118.0, 119.0 |
| MMC3 multi-game boards | 37.0, 47.0 |
| Nintendo UNROMA and UN1ROM | 180.0/1/2, 94.0/1/2 |
| Nintendo CPROM | 13.0 |
| Nintendo CNROM with CHR-ROM disable | 185.4/5/6/7 |
| Nintendo NES-EVENT | 105.0 |
| Irem IF-12 and Jaleco JF-16 | 78.0/1/3 |
| Action 53 | 28.0 |
| Jaleco SS 88006, JF-05/10 and JF-11/14 | 18.0, 87.0, 140.0 |
| Jaleco JF-13, JF-17 and the JF-17 variant | 86.0, 72.0, 92.0 |
| Irem G-101, H3001 and TAM-S1 | 32.0/1, 65.0, 97.0 |
| Irem board with split nametable RAM (77) | 77.0 |
| Cony and Yoko boards | 83.0/1/2, 264.0 |
| J.Y. Company JY830623C, Daou DIS23C01 and Subor DANCE2000 | 91.0, 156.0, 518.0 |
| Taito TC0190, TC0690, X1-005, X1-005A and X1-017 | 33.0, 48.0/1, 80.0, 207.0, 552.0 |
| Tengen RAMBO-1 and 800008 | 64.0, 148.0 |
| Sunsoft-1, Sunsoft-2, Sunsoft-3 and Sunsoft-4 | 184.0, 93.0 and 89.0, 67.0, 68.0/1 |
| Bandai 74x161/161/32 | 70.0, 152.0 |
| Konami VRC1 and VRC3 | 75.0, 73.0 |
| AVE NINA-03/06 and HES multicart | 79.0, 113.0 |
| Namco 3433/3443, 3453, 175 and 340 | 88.0, 154.0, 210.0/1/2 |
| Namcot 3446 and 3425 | 76.0, 95.0 |
| Camerica Quattro | 232.0/1 |
| Small unlicensed latch boards | 38.0, 41.0, 107.0, 133.0, 143.0, 144.0, 145.0, 149.0, 193.0 |
| Waixing FS304 and FS305, Nanjing FC-001, Jncota | 162.0, 178.0, 163.0, 551.0 |
| Sachen 8259A/B/C/D | 141.0, 138.0, 139.0, 137.0 |
| Sachen SA-015/SA-630 and SA-020A | 150.0, 243.0 |
| TXC 05-00002-010 and JV001 boards | 36.0, 132.0, 173.0, 136.0, 147.0, 172.0 |
| Waixing 43-393 and FS308 (MMC3 clones with CHR-RAM) | 74.0, 192.0 |
| Kasheng A9711/A9713, Waixing FS303 and FS309 (MMC3 clones) | 121.0, 195.0, 199.0 |
| 8025 enhanced MMC3 | 176.0/1/2/3/4/5 |
| MMC3 clones with one extra latch or wire | 12.0, 187.0, 191.0/1, 194.0, 245.0 |
| AA6023 (enhanced MMC3) | 268.0/1/2/3, 224.0 |
| TXC 01-22017-000, Kasheng SFC-02B and scrambled MMC3 clones | 189.0, 115.0, 114.0/1 |
| GA23C multicart, UNL-8237 and UNL-8237A | 45.0, 215.0/1 |
| Mapper 112 (scrambled Namco 108 relative) | 112.0 |
| Latch boards with work RAM and address-latch multicarts | 177.0, 240.0, 241.0, 227.0, 242.0 |

## Accepted mappers and submappers

As of commit `5c3529a6d`, the loader (`crates/top-cart/src/nes/loader.rs`) and
tier-2 profile table (`crates/top-cart/src/nes/tier2/geometry.rs`) accept 131
mapper IDs: 24 Tier 1 IDs (19 Core and five Expansion Audio) and 107 Tier 2
IDs. Mapper 148 (Tengen 800008, reported in #2131) is accepted.

### Tier 1 (`loader.rs::validate_mapper`)

| Mapper | Accepted submappers | Mapper | Accepted submappers | Mapper | Accepted submappers |
| ---: | --- | ---: | --- | ---: | --- |
| 0 | 0 | 10 | 0 | 25 | 0–3 |
| 1 | 0, 5 | 11 | 0–2 | 26 | 0 |
| 2 | 0–2 | 19 | 0, 2–5 | 34 | 0–2 |
| 3 | 0–2 | 21 | 0–2 | 66 | 0–2 |
| 4 | 0–1, 3–4 | 22 | 0 | 69 | 0–2 |
| 5 | 0 | 23 | 0–3 | 71 | 0–1 |
| 7 | 0–2 | 24 | 0 | 85 | 0–2 |
| 9 | 0 | 155 | 0 | 206 | 0–1 |

### Tier 2 (`tier2/geometry.rs::profile`)

| Accepted mappers and submappers |
| --- |
| 12 (0), 13 (0), 16 (0, 4–5), 18 (0), 28 (0), 32 (0–1), 33 (0), 36 (0) |
| 37 (0), 38 (0), 41 (0), 45 (0), 47 (0), 48 (0–1), 64 (0), 65 (0) |
| 67 (0), 68 (0–1), 70 (0), 72 (0), 73 (0), 74 (0), 75 (0), 76 (0) |
| 77 (0), 78 (0–1, 3), 79 (0), 80 (0), 81 (0), 83 (0–3), 86 (0), 87 (0) |
| 88 (0), 89 (0), 91 (0), 92 (0), 93 (0), 94 (0–2), 95 (0), 97 (0) |
| 105 (0), 107 (0), 112 (0), 113 (0), 114 (0–1), 115 (0), 118 (0), 119 (0) |
| 121 (0), 132 (0), 133 (0), 136 (0), 137 (0), 138 (0), 139 (0), 140 (0) |
| 141 (0), 143 (0), 144 (0), 145 (0), 147 (0), 148 (0), 149 (0), 150 (0) |
| 152 (0), 153 (0), 154 (0), 156 (0), 159 (0), 162 (0), 163 (0), 172 (0) |
| 173 (0), 176 (0–5), 177 (0), 178 (0), 180 (0–2), 184 (0), 185 (4–7), 187 (0) |
| 189 (0), 190 (0), 191 (0–1), 192 (0), 193 (0), 194 (0), 195 (0), 199 (0) |
| 207 (0), 210 (0–2), 215 (0–1), 224 (0), 227 (0), 228 (0), 232 (0–1), 240 (0) |
| 241 (0), 242 (0), 243 (0), 245 (0), 246 (0), 250 (0), 264 (0), 268 (0–3) |
| 518 (0), 551 (0), 552 (0) |

Submapper `185.0` is intentionally refused because iNES 1.0 headers do not
state which value enables CHR-ROM.

## Missing mappers and submappers (public catalogue census)

**Source.** NewRisingSun's NES 2.0 header database, `nes20db.xml` (dated
`2026-09-26`), read from
[Eggmansworld/Eggmans_NRSVault_Mini](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml).
Board family names come from the corresponding NESdev wiki pages and
`crates/top-cart/src/nes/loader/families.rs`.

**Method.** Entries come from the database's `Licensed *` folders (`Japan`,
`North America`, `PAL`, `South Korea`) and `Unlicensed *` folders (`China`,
`Taiwan`, `North America`, `Elsewhere`, `Russia`, `Japan`, `South Korea`).
Revisions (`(rev...)`, `(v...)`) within the same folder count once; the same
work in two regional folders counts twice. Homebrew, multicarts, bootlegs,
hacks, prototypes, plug-and-play and bad dumps are excluded. Standard
NES/Famicom cartridges (`console type="0"`) are counted separately from arcade
and extended-console entries. These are header counts, not test results.

| Category | Total entries | `console type="0"` entries | Missing mappers (`type="0"`) | Missing entries (`type="0"`) |
| --- | ---: | ---: | ---: | ---: |
| Licensed | 3280 | 3211 | 5 | 17 |
| Unlicensed | 1093 | 1085 | 54 | 122 |

### Missing licensed mappers (`console type="0"`)

| Mapper | Entries | Dumps | Board family | Blocker |
| ---: | ---: | ---: | --- | --- |
| 157 | 7 | 7 | Bandai Datach Joint ROM System | Barcode reader; second serial EEPROM |
| 547 | 4 | 4 | Konami QTa adapter | Kanji ROM, IRQ |
| 188 | 3 | 3 | Bandai Karaoke Studio | Microphone peripheral |
| 96 | 2 | 2 | Bandai Oeka Kids tablet board | Tablet peripheral, PPU-address CHR latch |
| 555 | 1 | 1 | Nintendo Campus Challenge 1991 (retroUSB) | Long timer / event hardware |

### Missing unlicensed mappers (`console type="0"`)

| Mapper | Entries | Dumps | Board family / notes |
| ---: | ---: | ---: | --- |
| 90 | 13 | 13 | J.Y. Company ASIC (with 209, 211: 18 entries); extra saved state |
| 558 | 10 | 10 | Yancheng YC-03-09; 93C66 EEPROM on some boards |
| 116 | 6 | 6 | Gouder SOMARI-P (submappers 0, 1, 2; MMC1/MMC3/VRC2 combo) |
| 253 | 6 | 6 | Waixing VRC4 clone |
| 216 | 5 | 5 | Unlisted discrete/small board (Dendy timing on some releases) |
| 515 | 5 | 5 | Korean karaoke board (microphone ADC, YM2413 clone) |
| 164 | 4 | 5 | Waixing/Nanjing board; 93C66 EEPROM on some boards |
| 165 | 4 | 6 | Waixing MMC3 variant with CHR-RAM latch |
| 167 | 4 | 4 | Subor educational computer cartridge |
| 234 | 4 | 4 | AVE Maxi 15 discrete outer latch |
| 209 | 3 | 3 | J.Y. Company ASIC (with 90, 211: 18 entries); ROM nametables |
| 519 | 3 | 3 | UNL-EH8813A address/data latch |
| 534 | 3 | 3 | ING-022 MMC3-based multicart ASIC |
| 211 | 2 | 2 | J.Y. Company ASIC (with 90, 209: 18 entries) |
| 27, 117, 123, 257, 258, 262, 263, 292, 355, 516 | 2 each | 1–2 each | Unlicensed boards not yet in `loader/families.rs` (`257` uses submappers 1, 2; `262` and `292` share 1 dump across 2 folder entries) |
| 14, 104, 158, 168, 170, 198, 208, 219, 244, 252, 285, 298, 328, 329, 440, 442, 481, 497, 512, 513, 514, 517, 521, 523, 533, 542, 544, 553, 559, 560 | 1 each | 1 each (6 for 168) | Unlicensed single-entry boards (`168` is RacerMate Challenge II; `285` and `560` use submapper 1) |

### Missing submappers of mounted mappers (`console type="0"`)

| Mapper.submapper | Category | Entries | Dumps | Notes |
| --- | --- | ---: | ---: | --- |
| 4.5 | Unlicensed | 9 | 9 | MMC3 with the T9552 scrambling chip |
| 178.1 | Unlicensed | 2 | 4 | Waixing FS305 variant |
| 1.8 | Licensed | 1 | 1 | Single patched dump |
| 91.1 | Unlicensed | 1 | 1 | J.Y. Company JY830623C variant |
| 163.1 | Unlicensed | 1 | 1 | Nanjing FC-001 variant |
| 178.2 | Unlicensed | 1 | 1 | Waixing FS305 variant |

### Entries outside `console type="0"`

| Console type | Entries | Dumps | Notes |
| --- | ---: | ---: | --- |
| Vs. System (`type="1"`, `Vs. System\` folder) | 53 | 53 | 39 on mapper 99, 8 on 206, 2 each on 2 and 75, 1 each on 1 and 67; tracked in #315 |
| PlayChoice-10 (`type="2"`) | 54 | 55 | Deferred arcade hardware; tracked in #316 |
| Famiclone w/ decimal (`type="3"`) | 2 | 2 | Mapper 0 |
| UM6578 (`type="11"`) | 7 | 7 | Mapper 405 (5) and 602 (2); different console chip, not a cartridge board |
| Famicom Network System (`type="12"`) | 15 | 26 | Mapper 1.6 (2ME board with modem) |
