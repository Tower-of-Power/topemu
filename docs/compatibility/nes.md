# NES / Famicom / Famicom Disk System compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

NES, Famicom and Famicom Disk System support is in development (M-NES).

Owner-verified results: none recorded yet.

## Static board census

The census groups local files by the board families in the NES support plan.
A tier indicates header coverage for that plan. Runtime compatibility also
depends on the submapper, board configuration and emulation status.

| Support tier | Header evidence |
| --- | --- |
| Tier 1 Core | NROM (0), discrete boards (2, 3, 7, 11, 34, 66, 71), MMC1 (1), MMC3/MMC6/DxROM (4, 206), MMC2/MMC4 latches (9, 10), VRC2/4 (21, 22, 23, 25), FME-7 (69) |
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
