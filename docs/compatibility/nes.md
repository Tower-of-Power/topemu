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

The staged loader and core implement 102 tier-2 mapper IDs. Together with the
19 Tier 1 Core IDs and five Tier 1 Expansion Audio IDs, these account for
126 cartridge mapper IDs.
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
