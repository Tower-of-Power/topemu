# External test corpus

This tree contains hashes, expected results and project-authored stimulus
scripts. Supply any external test media through the environment variables for
the test being run. `TOP_CORPUS_DIR` points to the local corpus root.

Chip oracle tests look under `$TOP_CORPUS_DIR/oracles/`. See the
[trace format](../docs/specs/ORACLE-TRACE-FORMAT.md), the
[CPU vector format](../docs/specs/CPU-VECTOR-FORMAT.md) and `corpus/oracles/*.sha256`.

## Atari 8-bit computer test media

The [Atari 8-bit catalogue](oracles/A8.md) covers firmware, the No-Intro
media inventory and Acid800 1.2.

## Atari Lynx test ROMs

The [Lynx hardware test catalogue](../testroms/lynx/README.md#public-hardware-tests)
lists pinned upstream releases, expected results and hardware evidence. The
[SHA-1 manifest](testroms/lynx.sha1) identifies the external cartridge images.
Keep the paths in the manifest under `$TOP_CORPUS_DIR/testroms/lynx/` and verify
them from the TopEmu checkout. Run this command against the complete set.

```sh
(cd "$TOP_CORPUS_DIR/testroms/lynx" && sha1sum --strict -c -) < corpus/testroms/lynx.sha1
```

## NES test ROMs

The [NES manifest](testroms/nes.sha256) lists third-party test ROMs and the
`nestest` reference log. Under `$TOP_CORPUS_DIR/testroms/nes/`, keep each
source in its named subdirectory (`nes-test-roms/`, `AccuracyCoin/`, and
`holy-mapperel/`). Preserve the upstream paths within each subdirectory,
including `testroms/` from the Holy Mapperel release archive.

Verify the files from the repository root:

```sh
(cd "$TOP_CORPUS_DIR" && sha256sum --strict -c -) < corpus/testroms/nes.sha256
```

## NES SingleStepTests

M-NES uses the [`nes6502` vectors from SingleStepTests/65x02](https://github.com/SingleStepTests/65x02/tree/2f6980a2d95757486c7bee24355c360e40e2a224/nes6502),
pinned at commit `2f6980a2d95757486c7bee24355c360e40e2a224`. Cut C1 will
download the vectors and add their hash manifest under `corpus/singlestep/`.

## Game Boy and Game Boy Color test suites

M-GB verifies against community test suites. They are never committed: fetch
them into `$TOP_CORPUS_DIR` and check them against the manifests here. All
manifests are SHA-1, list paths relative to the directory named in their header,
and ignore `#` comment lines.

The ROM suites come from one pinned bundle, the
[c-sp/gameboy-test-roms v7.0](https://github.com/c-sp/gameboy-test-roms/releases/tag/v7.0)
release (MIT, tag `v7.0`, commit `8e1f6d7f3a1d8683f11fdf23008d1b1b26e51b52`). It holds
compiled ROMs, reference screenshots and a per-suite `game-boy-test-roms-howto.md`
with the exit condition and the pass test. Its
[changelog](https://github.com/c-sp/gameboy-test-roms/blob/v7.0/CHANGELOG.md) is
the source of the upstream revisions below.

```sh
# REPO is the TopEmu checkout
mkdir -p "$TOP_CORPUS_DIR/testroms/gb" && cd "$TOP_CORPUS_DIR/testroms/gb"
curl --fail --location -O https://github.com/c-sp/gameboy-test-roms/releases/download/v7.0/game-boy-test-roms-v7.0.zip
echo 'b9a9d7a1075aa35a3d07c07c34974048672d8520dca9e07a50178f5860c3832c  game-boy-test-roms-v7.0.zip' | sha256sum --strict -c -
unzip -q game-boy-test-roms-v7.0.zip -d game-boy-test-roms-v7.0
(cd game-boy-test-roms-v7.0 && sha1sum --strict -c --quiet -) < "$REPO/corpus/testroms/gb.sha1"
```

| Suite | Upstream, pinned revision (as bundled) | Licence | Bundle directory | Use |
|---|---|---|---|---|
| Blargg's Game Boy tests | [retrio/gb-test-roms](https://github.com/retrio/gb-test-roms) `c240dd7d700e5c0b00a7bbba52b53e4ee67b5f15` | none stated in the mirror | `blargg/` | CPU instructions and timing, APU, OAM bug, HALT bug |
| Mooneye Test Suite | [Gekkio/mooneye-test-suite](https://github.com/Gekkio/mooneye-test-suite) `8d742b9d55055f6878a2f3017e0ccf2234cd692c`, built with [wla-dx](https://github.com/vhelin/wla-dx) `d8b51a99ff1d8c9cb64ba4db90191718508f9c98` | MIT | `mooneye-test-suite/` (`acceptance/`) | Hardware-accurate timing and behaviour by device |
| Mooneye (wilbertpol) | [wilbertpol/mooneye-gb](https://github.com/wilbertpol/mooneye-gb) `b78dd21f0b6d00513bdeab20f7950e897a0379b3` | GPL-3.0 | `mooneye-test-suite-wilbertpol/` | Extra timing tests, optional |
| SameSuite | [LIJI32/SameSuite](https://github.com/LIJI32/SameSuite) `f71b4b3c3773b771f94955f5081dd2b36aabe54d` | MIT | `same-suite/` | CGB APU, DMA, interrupts, PPU |
| Gambatte hardware tests | [pokemon-speedrunning/gambatte-core](https://github.com/pokemon-speedrunning/gambatte-core) `d819bad196942db6bc31fd4196b911584c415594` (`test/hwtests`; the original sinamas/gambatte repository is no longer public) | GPL-2.0 | `gambatte/` | Cycle-level PPU, timer, DMA and interrupt probes; the expected result is in the file name |
| Mealybug Tearoom Tests | [mattcurrie/mealybug-tearoom-tests](https://github.com/mattcurrie/mealybug-tearoom-tests) `70e88fb90b59d19dfbb9c3ac36c64105202bb1f4` | MIT | `mealybug-tearoom-tests/` | Mid-frame PPU register changes, screenshot compare per device |
| dmg-acid2 | [mattcurrie/dmg-acid2](https://github.com/mattcurrie/dmg-acid2) `8a98ce731f96dde032ffb22ec36dc985d78fdb18` | MIT | `dmg-acid2/` | DMG PPU rendering |
| cgb-acid2 | [mattcurrie/cgb-acid2](https://github.com/mattcurrie/cgb-acid2) `04c6ca40cf75b6a93513fe596de4ab797efaff97` | MIT | `cgb-acid2/` | CGB PPU rendering |
| rtc3test | [aaaaaa123456789/rtc3test](https://github.com/aaaaaa123456789/rtc3test) `80ae792bf1b3c3387929b912e6df001af3511e24` | Unlicense | `rtc3test/` | MBC3 real-time clock |
| MBC3 Tester | [EricKirschenmann/MBC3-Tester-gb](https://github.com/EricKirschenmann/MBC3-Tester-gb) `40065adab0e2a5597621bb7e7e4812d0e0f43da7` (from a 2003 original by HyperHacker) | none stated | `mbc3-tester/` | MBC3 bank count |

Also in the bundle, optional and not yet planned as gates: age-test-roms
(`cd3f654d13bf7137fa4f7fb7e5dd041d10f7098e`, MIT), cgb-acid-hell
(`107b7c5a875f26473ebc1193e32c59394bdd3049`, MIT), GBMicrotest
(`f3b55497c1d1202c784b8201dafc888c838b7302`, MIT), BullyGB
(`e24fe6fd7f3fbc6021e3ee7f0f29e9166fce5937`, MIT), scribbltests
(`96dd2f14bc8cce1fd5df25427056e059a175e9f7`, MIT), strikethrough
(`7cd01bf91665b85809379b71e655da751809994e`, MIT), TurtleTests
(`b341ff54ec1e6a501d37dd309c556b6968a07eec`, none stated) and parts of
little-things-gb (`9d168486e1210da23f7160043b224bba79f05c08`; see the readmes
in `little-things-gb/`).

The bundle's ROMs are built outside this repository. A suite whose ROM must be
rebuilt, or whose licence matters for redistribution, is rebuilt from the
upstream revision in the table with the [pinned RGBDS](../docs/tools/RGBDS.md)
or wla-dx as that suite requires.

### SM83 single-step vectors

M-GB uses the [`sm83` vectors from SingleStepTests](https://github.com/SingleStepTests/sm83)
(MIT), pinned at commit `f9c30210245dd691661db39f5ace022c465ecc2f`: 500 files in
`v1/` (one per defined opcode: `00`-`FF` without the undefined ones and the `CB` prefix, plus `CB 00`-`CB FF`), 1000 vectors each, counted per
M-cycle. Put the tree in `$TOP_CORPUS_DIR/singlestep/sm83/` and verify it with
[`singlestep/sm83.sha1`](singlestep/sm83.sha1):

```sh
mkdir -p "$TOP_CORPUS_DIR/singlestep/sm83" && cd "$TOP_CORPUS_DIR/singlestep/sm83"
curl --fail --location https://github.com/SingleStepTests/sm83/archive/f9c30210245dd691661db39f5ace022c465ecc2f.tar.gz \
  | tar -xz --strip-components=1
sha1sum --strict -c --quiet - < "$REPO/corpus/singlestep/sm83.sha1"
```

### Boot ROMs, oracles and game images

Boot ROM images, Super Game Boy firmware, the commercial game sets and the
reference-emulator oracles (SameBoy, Mesen, MAME) are not in this repository.
Their hashes, locations, versions, commands and limitations are in the private
corpus READMEs under `$TOP_CORPUS_DIR/games/` and `$TOP_CORPUS_DIR/oracles/gb/`.

### RGBDS

Game Boy test cartridges and firmware are assembled with the pinned
[RGBDS 1.0.4](../docs/tools/RGBDS.md). Run `tools/build-rgbds.sh` to install it.

## Atari Lynx

M-LYNX uses [Gearlynx](../docs/tools/LYNX-ORACLE.md) (pinned commit
`29d44b8045c45575d1b587188a3d3d2b8dc56ea9`) as its research-side headless
oracle for Atari Lynx I and Lynx II. The oracle binary, owner-supplied stock
512-byte boot ROM (`lynxboot.img`, SHA-1
`e4ed47fae31693e016b081c6bda48da5b70d7ccb` or byte-`$1F9` alternate dump
`de60f2263851bbe10e5801ef8f6c357a4bc077e6`), commercial `.lnx`/`.lyx` images,
and built [`drhelius/lynx-tests`](https://github.com/drhelius/lynx-tests)
(`a920f01164d37edff94939993fbc0551e5b7000b`) test ROMs stay outside this
repository under `$TOP_CORPUS_DIR/oracles/lynx/` and
`$TOP_CORPUS_DIR/testroms/lynx/`. See [LYNX-ORACLE.md](../docs/tools/LYNX-ORACLE.md)
for the reproducible Linux build recipe, headless flags, stock settings,
determinism caveat, and clean-room boundary.

## Game Boy Advance test ROMs

The [GBA manifest](testroms/gba.sha256) lists the built ROMs of five public
suites by SHA-256. They are never committed. Its comment lines give the pinned
upstream revision and licence of each suite. Fetch them from a shell whose
`REPO` is the TopEmu checkout.

```sh
mkdir -p "$TOP_CORPUS_DIR/testroms/gba" && cd "$TOP_CORPUS_DIR/testroms/gba"
fetch() { # directory repository commit
  mkdir -p "$1" && curl --fail --location --retry 3 "https://codeload.github.com/$2/tar.gz/$3" \
    | tar -xz -C "$1" --strip-components=1
}
fetch jsmolka jsmolka/gba-tests a7113b67e63f83a9b321696ddd7042ccfad6c881
fetch armwrestler destoer/armwrestler-gba-fixed 802e55ad61b421f4bbbc6f74f96aa4e5df4d630f
fetch fuzzarm DenSinH/FuzzARM a675329cd57da48e3e406216ba2d79dd7e09ee20
fetch nba-hw-test nba-emu/hw-test 3932a0e54dbb5d94b84798d2d5e462e080b95599
# The mGBA suite repository holds source only. This is its official build.
curl --fail --location --retry 3 https://s3.amazonaws.com/mgba/suite-latest.zip -o mgba-suite.zip
echo 'b802bb1a08566456f1820d09f8c5362ede30c838297fd05acdf862f1b1e790a5  mgba-suite.zip' | sha256sum --strict -c -
unzip -q mgba-suite.zip -d mgba-suite
sha256sum --strict -c --quiet - < "$REPO/corpus/testroms/gba.sha256"
```

`suite-latest.zip` moves with upstream. If its hash no longer matches, take the
copy of that hash from your local corpus or build commit
`e6942030d25ffe3ba76c72b73a86da073ec857cc` with devkitARM, and update the
manifest in a reviewed change.

## WonderSwan test programs

The [WonderSwan manifest](testroms/wswan.sha1) pins the processor and timing
test programs that the `cpu_programs` integration test of
`top-machine-wswan` runs. Its comment lines give each release page and the
SHA-1 of the archive. Extract the archives into the directories the manifest
names under `$TOP_CORPUS_DIR/testroms/wswan/`, then verify them from the
TopEmu checkout. A missing program is skipped with a message.

```sh
(cd "$TOP_CORPUS_DIR/testroms/wswan" && sha1sum --strict -c -) < corpus/testroms/wswan.sha1
```

## SNES SingleStepTests (`w65c816` and `spc700`)

M-SNES pins two SingleStepTests vector repositories (both MIT-licensed). Vector
files are never committed; fetch them under `$TOP_CORPUS_DIR/singlestep/` and
verify them against the sorted SHA-256 manifests here.

| Core | Upstream repository | Pinned commit | Licence | Corpus directory | Vector files | Manifest / exceptions |
|---|---|---|---|---|---|---|
| W65C816 (5A22) | [SingleStepTests/65816](https://github.com/SingleStepTests/65816) | `307c63f5673c8c6b861c52f71ddb89212a227480` | MIT | `$TOP_CORPUS_DIR/singlestep/w65c816/` | 512 JSON files in `v1/` (`00.e.json`–`ff.e.json` emulation mode, `00.n.json`–`ff.n.json` native mode; 10,000 tests per file except `MVN`/`MVP` with 200 each) | [`singlestep/w65c816.sha256`](singlestep/w65c816.sha256), [`singlestep/w65c816.exceptions.tsv`](singlestep/w65c816.exceptions.tsv) |
| SPC700 (S-SMP) | [SingleStepTests/spc700](https://github.com/SingleStepTests/spc700) | `67d15f492b2740964abd4efd1229e0ec9c342228` | MIT | `$TOP_CORPUS_DIR/singlestep/spc700/` | 256 JSON files in `v1/` (`00.json`–`ff.json`; excludes upstream `v1/simple_py_serve.py`) | [`singlestep/spc700.sha256`](singlestep/spc700.sha256), [`singlestep/spc700.exceptions.tsv`](singlestep/spc700.exceptions.tsv) |

Fetch and strictly verify both sets from the repository root (`REPO`):

```sh
# W65C816 (~453 MiB compressed, ~2.6 GiB unpacked)
mkdir -p "$TOP_CORPUS_DIR/singlestep/w65c816"
curl --fail --location --retry 3 \
  https://codeload.github.com/SingleStepTests/65816/tar.gz/307c63f5673c8c6b861c52f71ddb89212a227480 \
  | tar -xz -C "$TOP_CORPUS_DIR/singlestep/w65c816" --strip-components=1
(cd "$TOP_CORPUS_DIR/singlestep/w65c816" && sha256sum --strict -c --quiet - < "$REPO/corpus/singlestep/w65c816.sha256")

# SPC700 (~15 MiB compressed)
mkdir -p "$TOP_CORPUS_DIR/singlestep/spc700"
curl --fail --location --retry 3 \
  https://codeload.github.com/SingleStepTests/spc700/tar.gz/67d15f492b2740964abd4efd1229e0ec9c342228 \
  | tar -xz -C "$TOP_CORPUS_DIR/singlestep/spc700" --strip-components=1
(cd "$TOP_CORPUS_DIR/singlestep/spc700" && sha256sum --strict -c --quiet - < "$REPO/corpus/singlestep/spc700.sha256")
```

## NEC V20 instruction vectors

The `v30mz_v20` integration test of `top-vectors` runs the instructions the
V30MZ shares with the V20 against the MIT-licensed [SingleStepTests/v20 set at
`ac81c1125c0450da88b5bb420f015584afee58c9`](https://github.com/SingleStepTests/v20/tree/ac81c1125c0450da88b5bb420f015584afee58c9),
captured from a V20. It reads the compressed binary files directly (360 files,
about 560 MiB) and skips if they are absent. The test source lists what is
masked or left out. The first thousand cases of each file run by default;
`TOP_V20_CASES=10000` runs them all. Fetch and verify the files from the
repository root (`REPO`):

```sh
mkdir -p "$TOP_CORPUS_DIR/singlestep/v20/v1_native_binary"
cd "$TOP_CORPUS_DIR/singlestep/v20"
sed -n 's/^[0-9a-f]*  //p' "$REPO/corpus/singlestep/v20.sha256" \
  | xargs -P 8 -I{} curl --fail --location --retry 3 --silent --output {} \
    https://raw.githubusercontent.com/SingleStepTests/v20/ac81c1125c0450da88b5bb420f015584afee58c9/{}
sha256sum --strict -c --quiet "$REPO/corpus/singlestep/v20.sha256"
```

## HuC6280 instruction vectors

Place the MIT-licensed [SingleStepTests/huc6280 corpus at
`4ce378e04e243437e6f74dfe76c3cb7c70e45bf1`](https://github.com/SingleStepTests/huc6280/tree/4ce378e04e243437e6f74dfe76c3cb7c70e45bf1)
under `$TOP_CORPUS_DIR/singlestep/huc6280/` with its original
`v1/NN.json.bin` layout. The `top-huc6280` `singlestep` integration test
reads the files directly and skips if that corpus is absent. It compares
ordered stalls, dummy strobes, physical reads and writes, and architectural
state for complete cases. For block transfers with truncated traces, it
checks the recorded prefix and the nominal count encoded by the operands.

For the `top-huc6280` `goldens` integration test, place the assembled
`mailbox.pce`, `cpu-oracle.pce` and `irq-oracle.pce` under
`$TOP_CORPUS_DIR/testroms/pce/` following the [fixture build
instructions](../testroms/pce/README.md). The CPU replays those images on
a fixture bus and compares the committed traces. The test skips if the ROMs'
directory is absent.
