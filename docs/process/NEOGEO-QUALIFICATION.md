<!-- SPDX-License-Identifier: MPL-2.0 -->
# Neo Geo AES/MVS stock firmware qualification (I-NG-BOOT1)

Qualification matrix and procedure for real Neo Geo AES and MVS firmware rows
(issue #886, ADR-0021). This page mirrors
[NGCD-BASELINES.md](NGCD-BASELINES.md) for the cartridge family.

> **Status (BIOS and cart-boot qualified):** 136 of the 156 available BIOS and
> board-variant rows are `qualified` and pinned in
> [`neogeo-boot-matrix.tsv`](neogeo-boot-matrix.tsv) (90/102 empty-slot plus
> 46/54 cart-boot with normalized unprotected cartridge SHA-256
> `ca9e030bc35438f392d6e4f9742e1a876fd79d8bdf5b2787e2c6d6618c3ec6e3`). The
> remaining 20 available rows are `unqualified`. The AES-PAL empty-slot row
> awaits a stock firmware run. The other 19 match MAME 0.289, including
> 10 UniBIOS 2.0–4.0 `mvs-service-menu` rows
> (`unibios2+-dip1-empty-crosshatch`), 1 UniBIOS 1.3 `aes-empty` row
> (`unibios13-aes-empty-black-screen`), and 8 UniBIOS 1.0–2.0 cart-boot rows
> (`unibios10-20-firstboot-prompt`, waiting on the first-boot setup prompt:
> `PC=0xc1c516..0xc1c522` observed in MAME 0.289 for UniBIOS 2.0 MVS and
> `PC=0xc055ea..0xc056fa` on AES in our harness). Two board-variant rows
> remain `TODO:unavailable:` and 1 BIOS (`neopen.sp1`) remains `unadopted`.
> Never invent digests or mark a row `qualified` without running the
> corpus-gated harness.

## Gates

Each path has its own gate (one success criterion does not fit all BIOS paths).
Field timeout per gate: **3,600 fields** (ADR-0021).

| Gate key | Board row | Media | Pass criterion |
|---|---|---|---|
| `aes-empty` | `aes`, `aes-dev` | empty slot | Runs without fault to stable non-blank, non-black video (16 consecutive identical frames; non-zero solid pass backdrop when empty AES has no fix ROM, or >= 2 palette words). |
| `aes-cart-title` | `aes` | unprotected cart | 68000 reaches cartridge `USER` entry (`$000122`) and produces >= 30 non-blank frames with >= 2 distinct frames or >= 4 palette words. |
| `mvs-empty-crosshatch` | `mvs`, `mvs-game` | empty slot | `detect_crosshatch` detects the grid (8–32 H lines, 10–40 V lines, >= 50% dark background) held for 16 consecutive fields. |
| `mvs-service-menu` | `mvs`, `mvs-game` | empty slot, DIP 1 ON (`0xfe`) | Backup RAM initializes from zeros, changes after menu input, and at least half of the modified bytes survive a fresh reboot. |
| `mvs-game-boot` | `mvs`, `mvs-game` | unprotected cart | 68000 reaches cartridge `USER` entry (`$000122`) and produces >= 30 non-blank frames with >= 2 distinct frames or >= 4 palette words. |

## Shared system ROMs (CORPUS0)

Every image is matched strictly by SHA-1 (`crates/top-content/src/firmware/neogeo.rs`).
The 128 KiB `000-lo.lo` zoom ROM feeds its first 64 KiB (`ZOOM_BYTES`) to the
cartridge LSPC lookup table, matching Neo Geo CD.

| Role | Reference name | SHA-1 | Stored bytes | Rows |
|---|---|---|---:|---|
| SM1 | `sm1.sm1` | `42f9d7ddd6c0931fd64226a60dc73602b2819dcf` | 131072 | `MVS`, `MVS_GAME` |
| SFIX | `sfix.sfix` | `fd4a618cdcdbf849374f0a50dd8efe9dbab706c3` | 131072 | `MVS`, `MVS_GAME` |
| L0 | `000-lo.lo` | `5992277debadeb64d1c1c64b0a92d9293eaf7e4a` | 131072 | `ALL_ROWS` |

## Firmware row status table

Machine-readable matrix: [`neogeo-boot-matrix.tsv`](neogeo-boot-matrix.tsv).
This table reports base-row status (`aes`, `aes-dev`, `mvs`, `mvs-game`);
explicit board-variant rows (`<row>:<variant>`) are summarized in the board
variant table below. Every adopted row reports `qualified` or `unqualified`
separately per gate. Recorded digests (`cart_sha256`, `video_digest`,
`audio_digest`, `backup_sha256`) for qualified empty-slot and cart-boot rows
are pinned in the matrix, while honestly `unqualified` rows remain `-`.

| Name (hint) | SHA-1 | Bytes | Class | Rows | `aes-empty` | `aes-cart-title` | `mvs-empty-crosshatch` | `mvs-service-menu` | `mvs-game-boot` | Recorded digests |
|---|---|---:|---|---|---|---|---|---|---|---|
| `sp-s2.sp1` | `4f5ed7105b7128794654ce82b51723e16e389543` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-s.sp1` | `09576ff20b4d6b365e78e6a5698ea450262697cd` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-45.sp1` | `cdf1f49e3ff2bac528c21ed28449cf35b7957dc1` | 524288 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-s3.sp1` | `720a3e20d26818632aedf2c2fd16c54f213543e1` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-u2.sp1` | `5c6bba07d2ec8ac95776aa3511109f5e1e2e92eb` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-e.sp1` | `5dbff7531cf04886cde3ef022fb5ca687573dcb8` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp1-u2` | `62d372269e1b3161c64ae21123655a0a22ffd1bb` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp1-u4.bin` | `866817f47aa84d903d0b819d61f6ef356893d16a` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp1-u3.bin` | `73d774746196f377111cd7aa051cc8bb5dd948b3` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `vs-bios.rom` | `ecf01eda815909f1facec62abf3594eaa8d11075` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-j2.sp1` | `b6f97acd282fd7e94d9426078a90f059b5e9dd91` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp1.jipan.1024` | `18a987ce2229df79a8cf6a84f968f0e42ce4e59d` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `japan-j3.bin` | `e92910e20092577a4523a6b39d578a71d4de7085` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp1-j3.bin` | `46b2b409b5b68869e367b40c846373623edb632a` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-j3.sp1` | `52c21ea817928904b80745a8c8d15cbad61e1dc1` | 524288 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `sp-1v1_3db8c.bin` | `fe1c6dd3dfcf97d960065b1bb46c1e11cb7bf271` | 131072 | Stock | mvs | n/a | n/a | qualified | qualified | qualified | all pinned |
| `236-bios.sp1` | `de369cb4a7df147b55168fa7aaf0b98c753b735e` | 131072 | GameCarried | mvs-game | n/a | n/a | qualified | qualified | qualified | all pinned |
| `236-bios_japan_hack.sp1` | `f4aa64bfe0b93e5df07b4fe2e0f638d91c7f2e71` | 131072 | GameCarried | mvs-game | n/a | n/a | qualified | qualified | qualified | all pinned |
| `neo-epo.bin` | `1b3b22092f30c4d1b2c15f04d1670eb1e9fbea07` | 131072 | Stock | aes | qualified | qualified | n/a | n/a | n/a | all pinned |
| `neo-po.bin` | `4e4a440cae46f3889d20234aebd7f8d5f522e22c` | 131072 | Stock | aes | qualified | qualified | n/a | n/a | n/a | all pinned |
| `neodebug.rom` | `081c49aa8cc7dad5939833dc1b18338321ea0a07` | 131072 | Development | aes-dev | qualified | n/a | n/a | n/a | n/a | all pinned |
| `uni-bios_4_0.rom` | `938a0bda7d9a357240718c2cec319878d36b8f72` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_3_3.rom` | `0ad92efb0c2338426635e0159d1f60b4473d0785` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_3_2.rom` | `c92f18c3f1edda543d264ecd0ea915240e7c8258` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_3_1.rom` | `29329a3448c2505e1ff45ffa75e61e9693165153` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_3_0.rom` | `97a5eff3b119062f10e31ad6f04fe4b90d366e7f` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_2_3.rom` | `5b02900a3ccf3df168bdcfc98458136fd2b92ac0` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_2_3o.rom` | `1b8a72c720cdb5ee3f1d735bbcf447b09204b8d9` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_2_2.rom` | `5241a4fb0c63b1a23fd1da8efa9c9a9bd3b4279c` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_2_1.rom` | `c23732c4491d966cf0373c65c83c7a4e88f0082c` | 131072 | Universe | mvs, aes | qualified | qualified | qualified | unqualified | qualified | partial |
| `uni-bios_2_0.rom` | `37bcd4d30f3892078b46841d895a6eff16dc921e` | 131072 | Universe | mvs, aes | qualified | unqualified | qualified | unqualified | unqualified | partial |
| `uni-bios_1_3.rom` | `eca8851d30557b97c309a0d9f4a9d20e5b14af4e` | 131072 | Universe | mvs, aes | unqualified | unqualified | qualified | qualified | unqualified | partial |
| `uni-bios_1_2.rom` | `682e13ec1c42beaa2d04473967840c88fd52c75a` | 131072 | Universe | mvs | n/a | n/a | qualified | qualified | unqualified | partial |
| `uni-bios_1_2o.rom` | `af88ef837f44a3af2d7144bb46a37c8512b67770` | 131072 | Universe | mvs | n/a | n/a | qualified | qualified | unqualified | partial |
| `uni-bios_1_1.rom` | `4153d533c02926a2577e49c32657214781ff29b7` | 131072 | Universe | mvs | n/a | n/a | qualified | qualified | unqualified | partial |
| `uni-bios_1_0.rom` | `3b4c0cd26c176fc6b26c3a2f95143dd478f6abf9` | 131072 | Universe | mvs | n/a | n/a | qualified | qualified | unqualified | partial |
| `neopen.sp1` | `11f95ee6c73b1bcc11d03d5b3127ba5948920c76` | 131072 | Unadopted | none | n/a | n/a | unadopted | n/a | n/a | unadopted |

## Board variant rows (I-NG-VARIANTS, #929)

Hardware variant definitions live in `crates/top-neogeo/src/variant.rs`.
In [`neogeo-boot-matrix.tsv`](neogeo-boot-matrix.tsv), column 2 accepts
`<row>:<variant>` (for example `mvs:mv-1fz` or `aes:aes-early`). Every new row
starts `unqualified` with `-` cart/video/audio/backup digests (BIOS SHA-1
stays populated). Unavailable rows are marked
`TODO:unavailable:...` and refused at boot with a clear message.

Select `--row aes --variant aes-pal` for the LSPC2-A2 PAL strap. Each field
covers 312 lines and the video digest includes all 320×256 pixels. Choosing
a European BIOS alone leaves the default AES board at 264 lines and 320×224.
Until the AES-PAL row is qualified, ordinary play is available but the session
refuses Hardcore, Ranked and Verify claims under ADR-0021.
The timer-stop window and sync phases still need hardware confirmation (U-2469).

| Variant key | Name | Family | TV | Slots | Chipset | Card slot | Audio (`top-opnb` §8.6) | Fit | Status / Reason | Representative BIOS |
|---|---|---|---|---:|---|---|---|---|---|---|
| `aes` | AES | aes | NTSC | 1 | LSPC2-A2+NEO-B1 | BuiltIn | stereo | n/a | available (qualified) | `neo-epo.bin` |
| `aes-early` | AES-early | aes | NTSC | 1 | LSPC-A0+PRO-B0+PRO-C0 | BuiltIn | stereo | n/a | available (qualified) | `neo-po.bin` |
| `aes-pal` | AES-PAL | aes | PAL | 1 | LSPC2-A2+NEO-B1 | BuiltIn | stereo | n/a | available (unqualified) | `neo-epo.bin` |
| `mv-1` | MV-1 | mvs | NTSC | 1 | LSPC-A0+PRO-B0+PRO-C0 | Header | stereo | JAMMA | available (qualified) | `sp-s2.sp1` |
| `mv-1f` | MV-1F | mvs | NTSC | 1 | LSPC2-A2+NEO-B1 | None | stereo | JAMMA | available (qualified) | `sp-s2.sp1` |
| `mv-1fz` | MV-1FZ | mvs | NTSC | 1 | LSPC2-A2+NEO-B1 | None | mono | JAMMA | available (qualified) | `sp-s2.sp1` |
| `mv-1a` | MV-1A | mvs | NTSC | 1 | NEO-MGA+NEO-GRC | None | unspecified | JAMMA (no lockouts) | available (qualified) | `sp-s2.sp1` |
| `mv-1ax` | MV-1AX | mvs | NTSC | 1 | NEO-MGA+NEO-GRC | None | unspecified | JAMMA (no lockouts) | available (qualified) | `sp-s2.sp1` |
| `mv-1b` | MV-1B | mvs | NTSC | 1 | NEO-GRC2 | None | unspecified | JAMMA (no lockouts) | available (qualified; U-2410) | `sp-s3.sp1` |
| `mv-1c` | MV-1C | mvs | NTSC | 1 | NEO-GRZ | None | unspecified | JAMMA (no lockouts) | available (qualified; U-2410) | `sp-45.sp1` |
| `mv-1t` | MV-1T | mvs | NTSC | 1 | unspecified | Unspecified | unspecified | unspecified (U-2440) | unavailable (U-2440) | `sp-s2.sp1` |
| `mv-1ach` | MV-1ACH | mvs | NTSC | 1 | NEO-MGA+NEO-GRC | Unspecified | unspecified | JAMMA (no lockouts) | unavailable (U-2440) | `sp-s2.sp1` |
| `mv-2b` | MV-2B | mvs | NTSC | 2 | LSPC-A0+PRO-B0+PRO-C0 | Header | unspecified | MVS edge | empty-slot qualified (I-NG-SLOTS1 #927) | `sp-u2.sp1` |
| `mv-2f` | MV-2F | mvs | NTSC | 2 | LSPC2-A2+NEO-B1 | BuiltIn | stereo | MVS edge | empty-slot qualified (I-NG-SLOTS1 #927) | `sp-u2.sp1` |
| `mv-4` | MV-4 | mvs | NTSC | 4 | LSPC-A0+PRO-B0+PRO-C0 | Header | unspecified | MVS edge | empty-slot qualified (I-NG-SLOTS1 #927) | `sp-s.sp1` |
| `mv-4f` | MV-4F | mvs | NTSC | 4 | LSPC2-A2+NEO-B1 | Header | stereo | MVS edge | empty-slot qualified (I-NG-SLOTS1 #927) | `sp1-u4.bin` |
| `mv-6` | MV-6 | mvs | NTSC | 6 | LSPC-A0+PRO-B0+PRO-C0 | Header | unspecified | MVS edge | empty-slot qualified (I-NG-SLOTS1 #927) | `sp-e.sp1` |
| `mv-6f` | MV-6F | mvs | NTSC | 6 | LSPC2-A2+NEO-B1 | Header | stereo | MVS edge | empty-slot qualified (I-NG-SLOTS1 #927; U-2440) | `sp1-u3.bin` |

## How to run BOOT1

### Synthetic checks (no private media)

```sh
tools/neogeo-baseline.sh public
```

### Corpus-gated integration tests

Set `TOP_CORPUS_DIR` (and optionally `TOP_NEOGEO_CART` for an unprotected
cartridge image, `.neo`, or set `.zip`, `TOP_NEOGEO_BIOS_ZIP` for split sets,
and `TOP_NEOGEO_BIOS_SHA1` to isolate one row). Note that `aes-dev`
(`neodebug.rom`) is classed as `Development`, so `resolve_default` skips it;
pass `--row aes-dev --bios-sha1 081c49aa8cc7dad5939833dc1b18338321ea0a07`
explicitly when qualifying it. Pass `--variant <key>` (for example
`--variant mv-1fz`) to qualify an explicit board variant row. Never commit local paths or media bytes.

```sh
TOP_CORPUS_DIR=/path/to/corpus \
TOP_NEOGEO_CART=/path/to/unprotected_cart.zip \
  cargo test -p top-content --test neogeo_boot -- --ignored
```

### Headless matrix runner

```sh
cargo build -p top-run --release
TOP_RUN=target/release/top-run \
TOP_CORPUS_DIR=/path/to/corpus \
TOP_NEOGEO_CART=/path/to/unprotected_cart.zip \
  tools/neogeo-baseline.sh private --print
```

After inspecting the output, record verified `qualified` / `unqualified`
statuses and SHA-256 / `xxh64` digests in both
[`neogeo-boot-matrix.tsv`](neogeo-boot-matrix.tsv) and the table above.
Without `--print`, the runner compares qualified rows against the first nine
TSV columns, including the variant, cartridge identity and field count. Only
the diagnostic text may change. The corpus integration test uses the same
comparison. Use `--print` for fresh measurements, including available
unqualified rows. Each gate then gets the full 3,600-field timeout even
when the previous run finished sooner.
Both modes skip unavailable variants and unadopted firmware.

## BOOT1 calibration

- Empty AES (`aes-empty`) calibrated against MAME 0.289: stock AES
  (`neo-epo.bin` / `neo-po.bin` / `neodebug.rom`) displays solid blue
  (`0x000e`, `PC=0xc15186..0xc1518a`) and UniBIOS displays solid white/colored
  backdrop (`0x0fff`, `PC=0xc05822..0xc0582a`), because AES motherboards carry
  no SFIX ROM.
- UniBIOS 1.3 (`eca8851d30557b97c309a0d9f4a9d20e5b14af4e`) on empty AES holds a
  solid black backdrop (`BG=0x0000`, `PC=0xc05882..0xc05884`) through frame 600
  on MAME 0.289, so its `aes-empty` row stays `unqualified`
  (`unibios13-aes-empty-black-screen`) rather than weakening flat-black
  rejection.
- UniBIOS 2.0–4.0 on empty MVS with DIP 1 ON (`mvs-service-menu`) routes to
  Hardware Test crosshatch (`PC=0xc1871c`, verified against MAME 0.289) rather
  than SNK Setting Mode; those 10 rows remain `unqualified` with `-` digests.
- UniBIOS 1.0–2.0 cart-boot (`unibios10-20-firstboot-prompt`): 6 MVS rows
  (`uni-bios_2_0.rom` through `uni-bios_1_0.rom`) and 2 AES rows
  (`uni-bios_2_0.rom`, `uni-bios_1_3.rom`) stay `unqualified` with `-` digests
  because fresh zeroed backup RAM stops at the first-boot region/setup prompt
  waiting for user input (`PC=0xc1c516..0xc1c522` observed in MAME 0.289 for
  UniBIOS 2.0 MVS; `PC=0xc1c516` on 2.0, `PC=0xc1c4d4` on 1.3, `PC=0xc1c1d0` on
  1.2/1.2o, `PC=0xc1c23a` on 1.1, `PC=0xc1c974` on 1.0 MVS, and
  `PC=0xc055ea..0xc056fa` on AES in our harness).
- `service_menu_inputs` in `crates/top-content/src/neogeo/qualify.rs` sends
  Start / A / Down / A / Right / B. All 30 qualified service-menu rows
  record a backup change and a successful reboot check. For example, on
  stock `sp-s2.sp1` the base MVS row retained 36 of 39 changed bytes.
  The check requires at least one changed byte and at least half the changes
  to survive a reboot. It does not identify which setting changed.
- `detect_crosshatch` thresholds (8–32 H lines, 10–40 V lines, >= 50% dark,
  75% line coverage, brightness >= 20/31) are derived from the 320x224 grid
  geometry. The base MVS row for `sp-s2.sp1` records 28 horizontal and 40
  vertical lines with 76% dark background for the final frame of a 16-field
  streak. See the [BOOT1 matrix](neogeo-boot-matrix.tsv) for each BIOS.
- MV-1B SM1 absence and the upper quarters of the 512 KiB MV-1C BIOS dumps
  remain tracked under U-2410.

## Per-revision cartridge qualification (I-NG-QUAL, #925)

Support labels are earned per exact software-list revision (plan D13), never per
family. This pipeline reuses BOOT1 (`top-content::neogeo::qualify`), ORACLE0/1
(`tools/neogeo_oracle.py`), the static transform modules (`cmc`, `pcm2`, `sma`,
`k2k2`, `pvc`, `kof98`), and the runtime protection devices (`PROT1`, `SMA1`,
`PVC1`, `CARTRAM`).

> **Status (223 of 307 sets qualified):** **223 of 307 recipe rows** are
> `supported` in
> [`crates/top-content/data/neogeo/recipes.tsv`](../../crates/top-content/data/neogeo/recipes.tsv)
> and [`neogeo-qual-matrix.tsv`](neogeo-qual-matrix.tsv) against MAME 0.289
> with pinned SHA-256 region and evidence digests:
>
> - **51 / 51 official protected/encrypted sets** covering every `PRO-CT0`,
>   `Kof98`, `Mslugx`, `CMC42`, `CMC50`, `PCM2 V1`/`V2`, `SMA`,
>   `K2k2P A`/`B`/`C`, and `NEO-PVC` (8 MiB and 9 MiB) set (including
>   `jockeygpa`, accepted via fail-closed recipe-declared
>   `Fill:1048576:1048576:255` tail validation in
>   `check_content_hashes_for_recipe`).
> - **172 plain official/prototype sets** (including linkable boards `lbowling`
>   and `trally`).
>
> The remaining **84 rows** stay honestly `identified-by-catalogue` with
> `unrun` checks and `-` hashes:
>
> - `30` homebrew/aftermarket sets absent from the MAME merged corpus;
> - `1` official SNK clone (`roboarmya`, which omits `cloneof="roboarmy"` in
>   `neogeo.xml` so it has no standalone archive in a merged set);
> - `31` bootlegs on custom or reused protection slots (tracked by `#972`);
> - `9` plain bootleg/no-dump/demo sets (`crswd2bl`, `dragonsh`, `froman2b`,
>   `inthunt`, `ironclado`, `kof97pls`, `nitdbl`, `pbobblenb`, `zintrckb`);
> - `2` `MCU`-region linkable sets (`ridhero`, `ridheroh`): not imported yet;
>   the link model of `#1065` needs no MCU image;
> - `1` corpus dump mismatch (`baddudes`, missing `bdudes-p1.bin` SHA-1
>   `90a63f02ec8e242af776b55aaca7998fa493cc39`);
> - `1` arcade-name collision (`goldnaxe`, non-Neo-Geo machine in MAME 0.289
>   arcade driver);
> - `9` plain `neogeo.xml` vs MAME 0.289 arcade-driver region mismatches that
>   pass boot (`alpham2p`, `aof2a`, `burningfp`, `burningfpb`, `fatfurspa`,
>   `rbff1a`, `rbff1ka`, `samsho2k`, `stakwindev`).
>
> No row may be marked `supported` without running the pipeline against the
> pinned oracle.

### Three checks per catalogue row

1. **Content check:** hashes every post-transform normalized region (`P`, `S`,
   `M1`, `VA`, optional `VB`, `C`) by SHA-256 and compares against the pinned
   oracle manifest from `tools/neogeo_oracle.py --eval-set` (via
   `check_content_hashes_for_recipe`, accepting oversized normalized tails only
   when covered by trailing zero padding or an explicit recipe-declared `Fill`
   byte across the entire tail).
2. **Boot check:** reuses BOOT1 `run_gate` (`mvs-game-boot` or
   `aes-cart-title`).
3. **Device checks:** runs synthetic bus-visible protection vectors plus
   reset/restore invariants for every device or profile token on the recipe
   (`pro-ct0`, `kof98-overlay`, `mslugx-serial`, `sma-kof99`, `sma-garou`,
   `sma-garouh`, `sma-mslug3`, `sma-mslug3a`, `sma-kof2000`, `pvc`,
   `cart-ram-8k`, `vliner-io`, `link`). Recipes without devices report `n/a`.

A row may become `supported` only when `content_check == pass`,
`boot_check == pass`, `device_check` is `pass` or `n/a`, `oracle_rev` is
pinned, and `evidence_sha256` records the canonical evidence digest.

### Machine-readable outputs (for F-NG-COMPAT, #962)

- **Catalogue status columns** (`crates/top-content/data/neogeo/recipes.tsv`,
  format version 2): `R` records end with `qual_status`
  (`identified-by-catalogue` | `supported`) and `qual_evidence_sha256`
  (`-` or 64-hex SHA-256), driven by `qual` lines in `review.tsv`.
- **Per-row qualification matrix** ([`neogeo-qual-matrix.tsv`](neogeo-qual-matrix.tsv)):
  11 tab-separated columns (`recipe_id`, `set`, `source_rev`, `oracle_rev`,
  `content_check`, `boot_check`, `device_check`, `status`, `evidence_sha256`,
  `region_hashes`, `detail`).
- **JSON export:** `top-run --neogeo-qualify --qual-rows --format json`
  (via `top_content::neogeo::qualify::qual_rows_to_json`).

### How to run

The CLI and the corpus test look for the set ZIP and its optional split
parent, then a standalone `.neo`, then a merged parent ZIP. For a merged
archive they select the requested clone by its catalogue name.

```sh
# 1. Synthetic tests (no private media)
tools/neogeo-baseline.sh qual-public

# 2. Generate pinned oracle manifest for one exact set revision
python3 tools/neogeo_oracle.py \
  --eval-set <set> --set-dir /path/to/sets --bios-dir /path/to/bios \
  --work ~/.cache/topemu-scratch/oracle-<set> \
  --manifest /path/to/oracle/<set>.manifest

# 3. Evaluate rows and print machine-readable TSV or JSON
TOP_RUN=target/release/top-run \
TOP_CORPUS_DIR=/path/to/bios \
TOP_NEOGEO_SETS_DIR=/path/to/sets \
TOP_NEOGEO_ORACLE_DIR=/path/to/oracle \
  tools/neogeo-baseline.sh qual-private --print

# 4. Corpus-gated integration test
TOP_CORPUS_DIR=/path/to/bios \
TOP_NEOGEO_SETS_DIR=/path/to/sets \
TOP_NEOGEO_ORACLE_DIR=/path/to/oracle \
  cargo test -p top-content --test neogeo_qual -- --ignored
```

### Open notes for the final check

- **M-NG-2 demo (unverified):** one exact revision per protection recipe
  reaches gameplay — deferred to the owner's final general check.
- Full `System<NeoGeo>` save/restore (`save_neogeo_positional` /
  `load_neogeo_positional`) vectors for each protection device remain covered by
  `top-neogeo`'s `Pod` round-trip tests and `top-core::neogeo` tests.

## Clean room and NGCD baselines

- Written from our own specs (ADR-0021, CORPUS0, S-NG-MVS) and synthetic unit
  tests; no other emulator source was consulted.
- **NGCD unchanged:** this change does not touch `top-lspc`, `top-opnb`,
  `top-m68000`, `top-z80`, `top-time`, `top-core::ngcd`, `top-neogeo` or any
  pinned value in [NGCD-BASELINES.md](NGCD-BASELINES.md) (#833).
