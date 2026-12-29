<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Dreamcast compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The Sega Dreamcast (`dc`, [ADR-0060](../adr/0060-dreamcast-family.md)) runs on
the exact SH-4 interpreter (`top-sh7750`), Holly system chip (`top-holly`),
software tile-based PowerVR2 renderer (`top-pvr2`, split across worker jobs
under ADR-0068), AICA sound chip and ARM7DI (`top-aica`, `top-arm`), GD-ROM
drive (`top-gdrom`), and Maple peripheral bus (`top-maple`).

## Requirements

- **Boot ROM:** 2 MiB image verified by SHA-1 (`dc-boot` in **Settings → BIOS**).
  Revision `1.01d` (`8951d1bb219ab2ff8583033d2119c899cc81f18c`) is catalogued in
  `crates/top-dc/src/firmware.rs`. All console regions use the same boot ROM
  image; region, language, and broadcast standard live in the generated flash
  ROM.
- **Flash ROM:** 128 KiB per-console flash image generated automatically for
  the chosen region, language, and broadcast standard, persisted to disk under
  ADR-0069 / ADR-0070, with the settings clock witness updated at launch.
- **Disc images:** GD-ROM (`.gdi`, compressed `.chd`) and MIL-CD (`.cdi`).

## Current status

### Implemented on `main`

- **Boot ROM and retail bring-up:** Boots retail boot ROM `1.01d` through the
  swirl animation, stereo audio jingle, date/time page (skipped automatically
  via the ADR-0069 clock witness), and main menu. Boots verified retail GD-ROM
  software past the licence screen and `GDCC_INIT` into rendered 3D game
  graphics.
- **Board, flash persistence, and expansion hooks:** Per-console 128 KiB flash
  generation and disk persistence, seeded AICA real-time clock, SH-4 general
  port cable sense (`BRD-08`, Composite / RGB / VGA and 50/60 Hz broadcast
  pins), SCIF serial connection point (`BRD-09`), and G2 expansion / modem
  connection point hooks (`BRD-10`).
- **PowerVR2 software renderer (`top-pvr2`):** Region-array walk, opaque /
  punch-through / translucent (submission-order and per-pixel sorted) passes,
  modifier volumes and two-volume polygons, direct / twiddled / palette / VQ /
  stride / YUV422 / bump-map textures (`PVR-15`, `PVR-16`), point / bilinear /
  trilinear and mip-level texture filtering (`PVR-17`), fog and colour clamp,
  surgical texture cache invalidation (`PVR-23`), and 9-category specification
  picture fixtures (`PVR-24`).
- **GD-ROM drive (`top-gdrom`):** ATA task file, packet commands, dual-density
  TOC, PIO and G1 DMA reads, CD-DA audio playback, drive timing (spin-up, seek,
  read rate under `GD-08`), disc-check responses, lid/disc swap, and MIL-CD
  multi-session layout.
- **Maple peripherals (`top-maple`):** Standard controller with two expansion
  sockets, protocol-level Visual Memory Unit (storage, 48×32 LCD screen,
  calendar clock, piezo beeper, ADR-0070 / ADR-0078 save and auxiliary screen
  wiring), Puru Puru vibration pack (`MPL-08`), keyboard (`MPL-09`), mouse
  (`MPL-10`), light gun with `SPG_TRIGGER_POS` latch (`MPL-11`), arcade stick
  and twin stick (`MPL-12`), fishing controller (`MPL-13`), maracas controller
  (`MPL-14`), and hot-plug port topology (`MPL-15`).
- **Verification suites (`TST-01`, `TST-02`):** Deterministic synthetic SH-4,
  MMU/TLB, PowerVR2 VRAM/TA/blend, ARM7DI/AICA stereo, Maple, and GD-ROM test
  programs with R-08 structured result reporting
  ([`test_programs.rs`](../../crates/top-machine-dc/tests/test_programs.rs)),
  plus per-cable video mode, overscan, interlace cadence, and audio-video sync
  checks ([`video_cables.rs`](../../crates/top-machine-dc/tests/video_cables.rs)).

### Not yet implemented (planned)

- **Play execution profile (`PERF-01`..`PERF-10`):** Block-timed scheduling,
  cached interpreter, and x86-64 / ARM64 SH-4 recompiler (Exact interpreter is
  the reference and does not yet run retail 3D titles at desktop real-time
  speed).
- **Exact GPU renderer (`GPU-01`..`GPU-08`):** Metal-first GPU draw path
  checked pixel-for-pixel against `top-pvr2`.
- **Rewind history:** 26 MiB volatile state blocks wait for ADR-0071 budget
  controls.
- **Later peripheral groups:** Standalone `LC86K87` VMU CPU emulation, modem /
  broadband / LAN network peers, microphone, Dreameye camera, racing wheel, and
  console-to-console serial bench link.

## Compatibility list entry format (`TST-03`)

Every Dreamcast compatibility entry records one tested disc/program edition in
one explicit hardware configuration. Never commit ROM data, BIOS images, disc
tracks, screenshots, raw captures, or local library paths. Identify all media
and firmware strictly by hash.

### Required fields

| Field | Format / allowed values | Purpose |
| --- | --- | --- |
| `Title` | Canonical title, region tag, and disc/revision label (e.g. `Example Title (USA) (Disc 1)`) | Identifies the exact release tested; multi-disc sets list the disc number or set |
| `Media` | Format (`GDI`, `CHD`, `CDI`) + full 40-hex `SHA-1` (track/container digest) | Pins the exact disc image without publishing private paths |
| `Boot ROM` | Revision + full 40-hex `SHA-1` (e.g. `1.01d` / `8951d1bb…`) | Separates BIOS-revision differences (`U-5281`) |
| `Region` | `Japan`, `NorthAmerica`, `Europe` | Console region written into the generated flash factory partition |
| `Video` | Cable (`VGA`, `RGB`, `Composite`) + broadcast (`60 Hz NTSC` / `50 Hz PAL`) + selected mode (`480p`, `480i`, `240p`, `576i`, `288p`) | Captures cable-sense (`BRD-08`), `SPG` cadence, and 50/60 Hz differences |
| `Peripherals` | Port `0..3` main device + socket `1..2` sub-devices (e.g. `P0: Controller [S1: VMU, S2: PuruPuru]`) | Records Maple topology (`top-maple`), VMU saves, and special-controller needs |
| `Profile` | `Exact` or `Play` + TopEmu commit SHA | Distinguishes exact interpreter runs from future `Play` / GPU runs |
| `Status` | Status tier from the table below | Standardized progress classification |
| `Observations` | Test-suite / verified observations, registered `HACK-NNNN`, or linked `U-NNNN` unknowns | Concrete video, audio, input, timing, or save notes |
| `Confidence` | `hw-measured`, `single-source`, `owner-verified`, `automated-sweep`, or `synthetic-self-test` | Provenance per [`CLEAN-ROOM.md`](../process/CLEAN-ROOM.md#confidence-levels) and [R-08](../research/dc/test-programs.md) |

### Status tiers

| Status | Meaning |
| --- | --- |
| `Playable` | Owner-verified through sustained gameplay with working picture, stereo audio, input, and saves (minor noted glitches allowed). |
| `In-game` | Reaches interactive gameplay past menus/licence screens, but hits a progression blocker, major rendering/audio defect, or crash. |
| `Menus` | Boots past the Dreamcast swirl and Sega licence screen into title screens or menus; does not enter playable gameplay. |
| `Intro` | Boots past the boot ROM into developer/licence logos or attract sequences, then stalls, loops, or returns to the BIOS menu. |
| `Boots` | Boot ROM recognizes the disc and begins loading, or a synthetic/homebrew payload runs without reaching title/menu output. |
| `BIOS only` | No-disc or rejected-disc observation reaching the boot ROM menu only. |
| `Nothing` | Black screen, halt, unimplemented instruction, or load error before visible output. |

### Entry table template

```markdown
| Title | Media (Format / SHA-1) | Boot ROM | Region | Video | Peripherals | Profile (Commit) | Status | Observations | Confidence |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Title (Region) | `CHD` `0123456789abcdef0123456789abcdef01234567` | `1.01d` (`8951d1bb219ab2ff8583033d2119c899cc81f18c`) | NorthAmerica | `VGA` / 60 Hz (`480p`) | `P0: Controller [S1: VMU]` | `Exact` (`<commit>`) | `In-game` | Passes `GDCC_INIT`, renders 3D intro; audio/input notes; `U-NNNN` | `owner-verified` |
```

## Recorded observations

### Hardware and retail observations

| Title | Media (Format / SHA-1) | Boot ROM | Region | Video | Peripherals | Profile (Commit) | Status | Observations | Confidence |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Boot ROM 1.01d (no disc) | — (empty drive) | `1.01d` (`8951d1bb219ab2ff8583033d2119c899cc81f18c`) | NorthAmerica | `Composite` / 60 Hz (`480i`) | `P0: Controller` | `Exact` (headless) | `BIOS only` | Reaches swirl animation, stereo jingle, ADR-0069 clock witness skips date prompt, main menu responds to pad | `owner-verified` |
| Retail US GD-ROM (unnamed) | `CHD` `991ba4a4b7eebdca178833e6daf380a23c67e28b` | `1.01d` (`8951d1bb219ab2ff8583033d2119c899cc81f18c`) | NorthAmerica | `Composite` / 60 Hz (`480i`) | `P0: Controller` | `Exact` (headless) | `In-game` | Passes licence screen and `GDCC_INIT` into rendered 3D game graphics; full playability unverified (`U-5260`) | `owner-verified` |

### Synthetic test-program suite observations (`TST-01`, `TST-02`)

Executed automatically in CI with zero external media via `top-machine-dc`:

| Suite / Test | Target coverage | Video / Config | Profile | Status | Observations | Confidence |
| --- | --- | --- | --- | --- | --- | --- |
| `T:synthetic-self-test` (`test_programs.rs`) | SH-4 ALU/FPU/TMU, MMU/TLB (`LDTLB` + Data TLB Miss), PowerVR2 VRAM 64/32-bit + TA Ch2 DMA + blend, ARM7DI mailbox + AICA left-only stereo, Maple controller + timeout, GD-ROM synthetic G1 DMA read | `Composite` / 60 Hz (`Japan`) | `Exact` | `Boots` (6/6 pass) | Deterministic re-run and canonical R-08 report verified; external R-08 suites skip cleanly when `$TOP_CORPUS_DIR/testroms/dc/` is absent | `synthetic-self-test` |
| `video_cables.rs` (`TST-02`) | `PDTRA` cable sense (`BRD-08`), offered `SPG` modes (`480p`, `480i`, `240p`, `576i`, `288p`), interlace parity, overscan bounds, A/V sync alignment | `VGA`, `RGB`, `Composite` × 50/60 Hz | `Exact` | `Boots` (8/8 tests pass) | All 6 cable/broadcast combinations verified; synchronized white flash and AICA audio cue align within half a field across all 3 cables | `synthetic-self-test` |

Note: `Exact` in these tables refers to the ADR-0076 Exact machine profile implemented by `top-machine-dc`; `top_core::Play` in the Rust integration tests is the non-debugger execution policy, distinct from the planned ADR-0076 `Play` performance profile.

## How to report

File issues on [the TopEmu issue tracker](https://github.com/Tower-of-Power/topemu/issues)
using the required fields above (commit SHA, media format and full SHA-1, boot
ROM revision SHA-1, region, cable/mode, attached Maple peripherals, profile,
and observed behaviour). Never attach BIOS images, disc images, or raw dumps.
