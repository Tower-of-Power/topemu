<!-- SPDX-License-Identifier: MPL-2.0 -->
# Neo Geo AES/MVS stock firmware qualification (I-NG-BOOT1)

Qualification matrix and procedure for real Neo Geo AES and MVS firmware rows
(issue #886, ADR-0021). This page mirrors
[NGCD-BASELINES.md](NGCD-BASELINES.md) for the cartridge family.

> **Status (fast mode):** All qualification machinery, detectors, CLI runner,
> corpus-gated tests and matrix slots are landed. No BIOS or cartridge was run
> during fast-mode implementation, so every adopted row is recorded as
> `unqualified` with explicit `TODO` / `-` digest placeholders. Never invent
> digests or mark a row `qualified` without running the corpus-gated harness.

## Gates

Each path has its own gate (one success criterion does not fit all BIOS paths).
Field timeout per gate: **3,600 fields** (ADR-0021).

| Gate key | Board row | Media | Pass criterion |
|---|---|---|---|
| `aes-empty` | `aes`, `aes-dev` | empty slot | Runs without fault to non-blank stable video (16 consecutive identical frames, >= 2 palette words). |
| `aes-cart-title` | `aes` | unprotected cart | 68000 reaches cartridge `USER` entry (`$000122`) and produces >= 30 non-blank frames with >= 2 distinct frames or >= 4 palette words. |
| `mvs-empty-crosshatch` | `mvs`, `mvs-game` | empty slot | `detect_crosshatch` detects the grid (8–32 H lines, 10–40 V lines, >= 50% dark background) held for 16 consecutive fields. |
| `mvs-service-menu` | `mvs`, `mvs-game` | empty slot, DIP 1 ON (`0xfe`) | Backup RAM initializes from zeros, changes after menu input, and modified bytes survive a fresh reboot. |
| `mvs-game-boot` | `mvs`, `mvs-game` | unprotected cart | 68000 reaches cartridge `USER` entry (`$000122`) and produces >= 30 non-blank frames with >= 2 distinct frames or >= 4 palette words. |

## Shared system ROMs (CORPUS0)

Every image is matched strictly by SHA-1 (`crates/top-content/src/firmware/neogeo.rs`).
The 128 KiB `000-lo.lo` zoom ROM feeds its first 64 KiB (`ZOOM_BYTES`) to the
cartridge LSPC lookup table, matching Neo Geo CD.

| Role | Reference name | SHA-1 | Stored bytes | Rows |
|---|---|---|---:|---|
| SM1 | `sm1.sm1` | `42f9d7ddd6c0931fd64226a60dc73602b2819dcf` | 131072 | `MVS | MVS_GAME` |
| SFIX | `sfix.sfix` | `fd4a618cdcdbf849374f0a50dd8efe9dbab706c3` | 131072 | `MVS | MVS_GAME` |
| L0 | `000-lo.lo` | `5992277debadeb64d1c1c64b0a92d9293eaf7e4a` | 131072 | `ALL_ROWS` |

## Firmware row status table

Machine-readable matrix: [`neogeo-boot-matrix.tsv`](neogeo-boot-matrix.tsv).
Every adopted row reports `qualified` or `unqualified` separately per gate.
Recorded digests (`video_digest`, `audio_digest`, `backup_sha256`, `cart_sha256`)
are `TODO` / `-` until the final general check runs the harness against real
media.

| Name (hint) | SHA-1 | Bytes | Class | Rows | `aes-empty` | `aes-cart-title` | `mvs-empty-crosshatch` | `mvs-service-menu` | `mvs-game-boot` | Recorded digests |
|---|---|---:|---|---|---|---|---|---|---|---|
| `sp-s2.sp1` | `4f5ed7105b7128794654ce82b51723e16e389543` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-s.sp1` | `09576ff20b4d6b365e78e6a5698ea450262697cd` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-45.sp1` | `cdf1f49e3ff2bac528c21ed28449cf35b7957dc1` | 524288 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-s3.sp1` | `720a3e20d26818632aedf2c2fd16c54f213543e1` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-u2.sp1` | `5c6bba07d2ec8ac95776aa3511109f5e1e2e92eb` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-e.sp1` | `5dbff7531cf04886cde3ef022fb5ca687573dcb8` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp1-u2` | `62d372269e1b3161c64ae21123655a0a22ffd1bb` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp1-u4.bin` | `866817f47aa84d903d0b819d61f6ef356893d16a` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp1-u3.bin` | `73d774746196f377111cd7aa051cc8bb5dd948b3` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `vs-bios.rom` | `ecf01eda815909f1facec62abf3594eaa8d11075` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-j2.sp1` | `b6f97acd282fd7e94d9426078a90f059b5e9dd91` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp1.jipan.1024` | `18a987ce2229df79a8cf6a84f968f0e42ce4e59d` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `japan-j3.bin` | `e92910e20092577a4523a6b39d578a71d4de7085` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp1-j3.bin` | `46b2b409b5b68869e367b40c846373623edb632a` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-j3.sp1` | `52c21ea817928904b80745a8c8d15cbad61e1dc1` | 524288 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `sp-1v1_3db8c.bin` | `fe1c6dd3dfcf97d960065b1bb46c1e11cb7bf271` | 131072 | Stock | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `236-bios.sp1` | `de369cb4a7df147b55168fa7aaf0b98c753b735e` | 131072 | GameCarried | mvs-game | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `236-bios_japan_hack.sp1` | `f4aa64bfe0b93e5df07b4fe2e0f638d91c7f2e71` | 131072 | GameCarried | mvs-game | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `neo-epo.bin` | `1b3b22092f30c4d1b2c15f04d1670eb1e9fbea07` | 131072 | Stock | aes | unqualified | unqualified | n/a | n/a | n/a | TODO |
| `neo-po.bin` | `4e4a440cae46f3889d20234aebd7f8d5f522e22c` | 131072 | Stock | aes | unqualified | unqualified | n/a | n/a | n/a | TODO |
| `neodebug.rom` | `081c49aa8cc7dad5939833dc1b18338321ea0a07` | 131072 | Development | aes-dev | unqualified | n/a | n/a | n/a | n/a | TODO |
| `uni-bios_4_0.rom` | `938a0bda7d9a357240718c2cec319878d36b8f72` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_3_3.rom` | `0ad92efb0c2338426635e0159d1f60b4473d0785` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_3_2.rom` | `c92f18c3f1edda543d264ecd0ea915240e7c8258` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_3_1.rom` | `29329a3448c2505e1ff45ffa75e61e9693165153` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_3_0.rom` | `97a5eff3b119062f10e31ad6f04fe4b90d366e7f` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_2_3.rom` | `5b02900a3ccf3df168bdcfc98458136fd2b92ac0` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_2_3o.rom` | `1b8a72c720cdb5ee3f1d735bbcf447b09204b8d9` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_2_2.rom` | `5241a4fb0c63b1a23fd1da8efa9c9a9bd3b4279c` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_2_1.rom` | `c23732c4491d966cf0373c65c83c7a4e88f0082c` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_2_0.rom` | `37bcd4d30f3892078b46841d895a6eff16dc921e` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_1_3.rom` | `eca8851d30557b97c309a0d9f4a9d20e5b14af4e` | 131072 | Universe | mvs, aes | unqualified | unqualified | unqualified | unqualified | unqualified | TODO |
| `uni-bios_1_2.rom` | `682e13ec1c42beaa2d04473967840c88fd52c75a` | 131072 | Universe | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `uni-bios_1_2o.rom` | `af88ef837f44a3af2d7144bb46a37c8512b67770` | 131072 | Universe | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `uni-bios_1_1.rom` | `4153d533c02926a2577e49c32657214781ff29b7` | 131072 | Universe | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `uni-bios_1_0.rom` | `3b4c0cd26c176fc6b26c3a2f95143dd478f6abf9` | 131072 | Universe | mvs | n/a | n/a | unqualified | unqualified | unqualified | TODO |
| `neopen.sp1` | `11f95ee6c73b1bcc11d03d5b3127ba5948920c76` | 131072 | Unadopted | none | n/a | n/a | unadopted | n/a | n/a | TODO |

## How to run (cleanup pass)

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
explicitly when qualifying it. Never commit local paths or media bytes.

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
Re-run without `--print` to check against pinned values.

## Open calibration notes for the cleanup pass

- `service_menu_inputs` in `crates/top-content/src/neogeo/qualify.rs` uses a
  deterministic placeholder button sequence (Start / A / Down / A / Right / B).
  Verify exact field timing against the real MVS BIOS menu screens and adjust
  if a row boots past the menu or requires a different button sequence to flip
  a setting byte.
- `detect_crosshatch` thresholds (8–32 H lines, 10–40 V lines, >= 50% dark,
  75% line coverage, brightness >= 20/31) are derived from the 320x224 grid
  geometry. Check the reported `h=`, `v=`, `dark=%` diagnostics on real MVS
  BIOS output during the cleanup pass.
- MV-1B SM1 absence and the upper quarters of the 512 KiB MV-1C BIOS dumps
  remain tracked under U-2410.

## Clean room and NGCD baselines

- Written from our own specs (ADR-0021, CORPUS0, S-NG-MVS) and synthetic unit
  tests; no other emulator source was consulted.
- **NGCD unchanged:** this change does not touch `top-lspc`, `top-opnb`,
  `top-m68000`, `top-z80`, `top-time`, `top-core::ngcd`, `top-neogeo` or any
  pinned value in [NGCD-BASELINES.md](NGCD-BASELINES.md) (#833).
