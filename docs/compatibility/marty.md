<!-- SPDX-License-Identifier: MPL-2.0 -->
# FM Towns Marty compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

**No retail FM Towns Marty or Car Marty firmware set and no commercial CD-ROM
or floppy image have been run.** Everything verified on `main` uses synthetic
80386SX programs, synthetic System ROM images (including the `top-bench marty`
workload), synthetic disc and floppy fixtures, and deterministic host-session
tests. Desktop launch and the family settings UI (`DESK1`–`DESK3`) are not yet
wired (`DiscFamily::Marty` is import-only in `top-app`), and CD-ROM disc media,
IC cards, keyboard attachment, and live floppy swaps are not yet connected to
`top-machine-marty` / `MartySession`. Expect retail firmware bring-up
(`BOOT2`–`BOOT3`, `CENSUS2`–`CENSUS3`, `TEST1`–`TEST2`) and commercial media to
expose unverified hardware behaviour once a user-supplied firmware set and
retail media are tested.

## Console models and hardware options

| Model | `marty.model` | Region | Main RAM (`marty.ram`) | Drives & slots | Firmware set | TopEmu status |
| --- | --- | --- | --- | --- | --- | --- |
| FM Towns Marty (1993), Marty 2 (1994), TC Marty | `console` (default) | Japan (NTSC, 262.5-line field) | `2mib` (default) or `4mib` (`RAM1`; [U-4711](../unknowns/U-4711-marty-ram-expansion.md), [U-4764](../unknowns/U-4764-marty-ram-card-decode.md)) | CD-ROM drive, 3.5-inch floppy drive, IC card slot, 2 pad ports | 2 × 2 MiB mask ROMs (`m36`/`m37`) or Marty 2 split files | Modelled in host session (**synthetic only; retail boot unverified**; CD disc, IC card, keyboard, and live floppy swap not yet connected to `top-machine-marty`; TC Marty modem/printer add-ons unmodelled) |
| FM Towns Car Marty (1994) | `car` (`CAR1`) | Japan (NTSC, 262.5-line field) | `2mib` only (`4mib` refused at launch) | CD-ROM drive, IC card slot, 2 pad ports; **no floppy drive** (floppy attachment refused; `0200h`–`020Eh` open, IRQ 6 and DMA 0 inactive) | Car Marty split files (own System, Extension 0–3, and optional Serial ID; shared OS, Font, Dictionary) | Modelled in host session (**synthetic only; retail boot unverified**; car navigation, TV, and audio routing unmodelled: [U-4714](../unknowns/U-4714-marty-car-marty-hardware.md), [U-4765](../unknowns/U-4765-marty-car-decode.md)) |
| FM Towns desktop computers | — | Japan | — | — | — | **Out of scope** (different 32-bit/24-bit device map, SCSI, RGB monitor timings, second floppy drive) |

### RAM expansion (`RAM1`)

Choose `marty.ram` per console or per title at launch (`Console::open_with_options`):

- `2mib` (default): standard 2 MiB main RAM (`000000h`–`1FFFFFh`); addresses
  above 2 MiB and port `05E8h` read as open bus (`FFh`).
- `4mib` (`console` model only; refused on `car`): maps an additional 2 MiB
  linearly (`200000h`–`3FFFFFh`) with ordinary RAM waits and returns `04h` at
  read-only port `05E8h` ([U-4711](../unknowns/U-4711-marty-ram-expansion.md),
  [U-4764](../unknowns/U-4764-marty-ram-card-decode.md)). A reported 3 MiB
  aftermarket variant is not offered pending hardware decode evidence.

### Opt-in enhancements (`ENH1`)

All enhancements default to stock hardware and are classified as
`EnhancementClass::MachineAltering`. Enabling any of them binds into machine
and savestate identity (`Enhancements::identity_bytes`) and is explicitly
refused under `Hardcore`, `Ranked`, and `Verify` integrity claims.

| Option key | Stock default | Supported values | Effect |
| --- | --- | --- | --- |
| `marty.sprite_limit_off` | `off` | `off`, `on` | Lifts sprite-RAM-time sprite limits and CPU-access contention delays so all 1,024 entries finish in one field |
| `marty.cd_speed` | `1x` | `1x` (75 sectors/s), `2x` (150/s), `4x` (300/s), `8x` (600/s) | Scales CD-ROM seek, spin-up, TOC, and data-sector timing while keeping CD-DA audio playback and subcode cadence at stock 1× |
| `marty.cpu_clock` | `1x` | `1x` (16 MHz), `5/4` (20 MHz), `3/2` (24 MHz), `2x` (32 MHz), `3x` (48 MHz), `4x` (64 MHz) | Scales the 80386SX processor clock on exact divisors of the 34.56 GHz family grid; video, sound, timers, DMA, and drives stay on stock clocks |

## Subsystem status (synthetic verification only)

- **Processor and bus (`top-i386`, `top-marty`, `top-machine-marty`).** Full
  16 MHz Intel 80386SX without coprocessor (real mode, 16- and 32-bit protected
  mode, paging, virtual 8086 mode, hardware task switching, debug and test
  registers, prefetch queue, 16-bit bus cycles and waits, disassembler, and
  optional `census` counters). Verified on `main` against synthetic CPU/board
  tests and the 16 console bus-speed loop ranges
  (`crates/top-machine-marty/src/machine/speed.rs`, `single-source (FMT)`,
  [U-4718](../unknowns/U-4718-marty-test-run-logs.md)).
- **Video and sprites.** Fixed 262.5-line, 1,560-clock NTSC television field at
  270/11 MHz (16.683 ms/field), CRTC one- and two-layer 4-, 8-, and 16-bit
  scanout, 16- and 256-colour palettes, 32-bit write masks, FM-R planar window,
  text/kanji RAM and font ports, 24/31 kHz interlaced field mapping
  ([U-4704](../unknowns/U-4704-marty-high-rate-modes-in-ntsc-field.md)), and
  the timed 1,024-entry sprite engine with CPU-access contention
  ([U-4701](../unknowns/U-4701-marty-sprite-order.md),
  [U-4702](../unknowns/U-4702-marty-sprite-first-rows.md),
  [U-4747](../unknowns/U-4747-marty-sprite-entry-time.md),
  [U-4749](../unknowns/U-4749-marty-sprite-other-slow-down.md)).
- **Audio.** 8 MHz YM3438 FM with latched status, 20,833⅓ Hz 8-channel
  RF5C68 / RU6101MF PCM with 64 KiB wave RAM and block interrupts
  ([U-4706](../unknowns/U-4706-marty-ru6101mf.md)), two MB87078 electronic
  volumes, board mixer gates and filters
  ([U-4707](../unknowns/U-4707-marty-mixer-levels.md)), 19.2 kHz A/D FIFO,
  timer-2 buzzer, and CD-DA mixing path resampled to 48 kHz stereo PCM.
- **Media identification and title keys (`LIB1`).** Read-only inspection in
  `top-content` identifies FM Towns media by the `IPL4` boot-sector signature
  at byte offset 0 or 3 (`single-source (TOWNSROM)`):
  - **CD-ROM:** Mode 1 Track 1 LBA 0 carrying `IPL4`. Ordered playlists of
    1–99 discs (`.m3u` / ordered sets) require the first disc to identify as
    Marty; subsequent discs may be unidentified data or audio-only, never a
    competing system, with no duplicate fingerprints. Single discs key as
    `marty-disc-<64-hex-fingerprint>`; multi-disc sets use the shared set key.
  - **Floppy:** D88/D77 containers (recognized by header, including multi-disk
    containers where each disk carries its own SHA-256) and raw sector dumps
    (`.hdm`, `.ima`, `.img`, `.xdf`, `.2hd` — 2DD 80×8/9×512 at 300 rpm, 2HD
    77/80×8×1024 at 360 rpm, or 2HD 80×18×512 at 300 rpm). Bootable floppies
    require `IPL4` on cylinder 0, side 0, sector 1 and key as
    `marty-floppy-<64-hex-sha256>`. Explicitly attached data floppies need no
    boot code and do not alter a disc title's key.
  - Because `IPL4` identifies the FM Towns format rather than console-only
    hardware, computer-targeted FM Towns discs or floppies can still require
    hardware the Marty lacks (>2 MiB RAM, a second floppy drive, SCSI/hard
    disk, keyboard, or unsupported display modes).
- **Console saves, floppy overlays, and saved states (`MACH3`, `MACH4`).**
  Console-owned 8 KiB Settings RAM (`marty-settings-<model>.sav` with its
  paired `.rtc` clock file under ADR-0069 / ADR-0070) and 24 KiB Backup RAM
  (`marty-backup-<model>.sav`) are shared across titles per model (`console` or
  `car`). Floppy writes and the player's write-protection switch persist per
  image digest in `marty-floppy-<sha256>.topw` (ADR-0070 §2.6) as track-level
  XOR data and clock-bit differences without modifying the source image.
  Saved states hold up to ~5 MiB (~7 MiB with `4mib`, including the 2.2 MiB
  floppy write block; smaller on `car`, which uses board chunk `MTCB` and
  behaviour epoch 3 without floppy state). Because this exceeds ADR-0071's
  4 MiB limit, rewind is off by default and run-ahead is unlisted until
  measured.
- **Debugger (`DBG1`–`DBG5`).** Side-effect-free `Probe` / `MartyDebug`
  extension exposing 80386SX registers, modes, hidden segment caches,
  linear-to-physical translation, segmented/linear/physical breakpoints, and
  memory/port watchpoints (`DBG1`); GDT/LDT/IDT/TSS and page tables (`DBG2`);
  CRTC registers, layers, palettes, and sprites (`DBG3`); FM, PCM channels,
  wave RAM, and volumes (`DBG4`); and CD, floppy, timers, DMA, and interrupts
  (`DBG5`).
- **Not yet connected in `top-machine-marty` / `MartySession` / desktop.**
  Although `top-marty` models the CD controller, IC card slot, and keyboard
  controller, `top-machine-marty` currently runs with an empty CD tray, an
  empty IC card slot, and no keyboard attached. Only the floppy mounted at
  launch is connected (`MartySession::media()` returns `None`, so live floppy
  swaps are not yet wired). Desktop launch and family settings UI belong to
  `DESK1`–`DESK3`; library scanning lists bootable Marty discs and floppies
  under `fujitsu.marty` (`MRTY`), but desktop launch currently refuses them as
  import-only.

## Firmware requirements (`BOOT1`, `CAR1`)

A real Fujitsu firmware set for the selected `marty.model` is required. Zero
ROM bytes exist in the repository. `top_marty::firmware::Manifest::read`
identifies supplied files in any order strictly by exact byte length and SHA-1
digest (accepting both native and 16-bit byte-swapped order), never by
filename. Unknown, mixed-model, or incomplete sets are refused before console
saves are opened.

### Console (`marty.model = console`: Marty, Marty 2, TC Marty)

Both physical packagings are accepted:

#### 1. Mask ROM packaging (first console, 2 × 2 MiB)

| File | Size | Parts in file order | Catalogued SHA-1 digests (`[M-ROM]` / `[RB]`) |
| --- | ---: | --- | --- |
| `mrom.m36` | 2,097,152 B | OS ROM (512 KiB), Extension 0–2 (1,536 KiB) | `5721c5f9657c570638352fa9acac57fa8d0b94bd` / `ee44bb11ce65086e9a982a375d23b3a50e9c4517` |
| `mrom.m37` | 2,097,152 B | Extension 3 (512 KiB), 20-dot Font (512 KiB), Dictionary (512 KiB), 16-dot Font (256 KiB), System ROM (256 KiB) | `e273b5fa618373bdf7536495cd53c8aac1cce9a5` / `0f2ccf38a5e1b8d96251d66b61a953a3617546b4` |

Each individual part inside a mask ROM is verified against its split SHA-1 in
either byte order; the whole-file digest pair decides only for the optional
20-dot font ([U-4716](../unknowns/U-4716-marty-mask-rom-hashes.md),
[U-4722](../unknowns/U-4722-marty-font-20-window.md)).

#### 2. Split file packaging (Marty 2)

| Role (`Part`) | Size | Required | Verified SHA-1 digest |
| --- | ---: | --- | --- |
| `System` (System ROM, reset vector) | 262,144 B | Yes | `7b1c97fa778986134104a6964c8fe13e3654f52e` |
| `Os` (Operating system ROM) | 524,288 B | Yes | `99cd51c5677288ad8ef711b4ac25d981fd586884` |
| `Font` (16-dot font) | 262,144 B | Yes | `a216482ea3162f348fcf77fea78e0b2e4288091a` |
| `Dictionary` (Dictionary ROM) | 524,288 B | Yes | `7564020dba71deee27184824b84dbbbb7c72aa4e` |
| `Extension0` (Extension ROM 0) | 524,288 B | Yes | `1611fc4683dab72e56a5d0ee0f757e5878900b31` |
| `Extension1` (Extension ROM 1) | 524,288 B | Yes | `167d8ae47312cdaa30b8597144f60f54ce9f74d3` |
| `Extension2` (Extension ROM 2) | 524,288 B | Yes | `b2ed2ba42b8132d139480484fe116ba7774e1604` |
| `Extension3` (Extension ROM 3) | 524,288 B | Yes | `19b669aa6488bdaf8569e89b1b1067e51246a768` |
| `Font20` (20-dot font) | 524,288 B | No | None standalone (mask-ROM only; map window unknown: [U-4722](../unknowns/U-4722-marty-font-20-window.md)) |
| `SerialId` (Serial identification ROM) | 32 B | No | `e4d3be54e66931c947993ded9ddbae716ad51ca5` (falls back to blank console serial ROM) |

### Car Marty (`marty.model = car`, split files only)

No 2 MiB mask ROM packaging is known for the Car Marty.

| Role (`Part`) | Size | Required | Verified SHA-1 digest |
| --- | ---: | --- | --- |
| `System` (Car System ROM) | 262,144 B | Yes | `e6c359177e4e9fb5bbb7989c6bbf6e95c091fd88` |
| `Os` (Operating system ROM) | 524,288 B | Yes | `99cd51c5677288ad8ef711b4ac25d981fd586884` (shared with `console`) |
| `Font` (16-dot font) | 262,144 B | Yes | `a216482ea3162f348fcf77fea78e0b2e4288091a` (shared with `console`) |
| `Dictionary` (Dictionary ROM) | 524,288 B | Yes | `7564020dba71deee27184824b84dbbbb7c72aa4e` (shared with `console`) |
| `Extension0` (Car Extension ROM 0) | 524,288 B | Yes | `0ce89952a7901dd4d256939a6bc8597f87e51ae7` |
| `Extension1` (Car Extension ROM 1) | 524,288 B | Yes | `4b3378c772302622f8e1139ed0caa7da1ab3c780` |
| `Extension2` (Car Extension ROM 2) | 524,288 B | Yes | `1cd8c39f3b940e03f9fe999ebcf7fd693f843d04` |
| `Extension3` (Car Extension ROM 3) | 524,288 B | Yes | `a77d8014e41e9ff0f321e156c0fe1a45a0c5e58e` |
| `SerialId` (Car serial identification ROM) | 32 B | No | `483087d823c3952cc29bd827e5ef36d12c57ad49` (falls back to blank console serial ROM) |

### Free replacement firmware (`FW1`)

The Free FM Towns Project (`TOWNSROM`) cannot boot console software as
published: it reports a non-386SX computer model, reads the OS ROM at
`C2014800h` (which wraps into Main RAM on the Marty's 24-bit bus), probes open
ports `05E8h` and SCSI `0C32h`, and provides no replacement for the 2 MiB
Extension ROM ([U-4717](../unknowns/U-4717-marty-free-firmware.md)). Original
firmware remains required.

## Peripherals

| Peripheral | Port / bus | Current TopEmu support | Notes |
| --- | --- | --- | --- |
| Marty pad (D-pad, A, B, Run, Select, Zoom) | Pad port 1 or 2 (`04D0h`/`04D2h`/`04D6h`; default on port 1) | Implemented in `MartySession` (`PAD1`, synthetic tests) | Zoom bit polarity consensus of Geartowns and FPGA core ([U-4715](../unknowns/U-4715-marty-zoom-button.md)) |
| Six-button pad (D-pad, A, B, C, X, Y, Z, Run, Select) | Pad port 1 or 2 | Implemented in `MartySession` (`PAD1`, synthetic tests) | Timing and edge behaviour tracked in [U-4754](../unknowns/U-4754-marty-six-button-pad.md) |
| Towns mouse (relative X/Y + Left/Right) | Pad port 1 or 2 | Implemented in `MartySession` (`PAD2`, synthetic tests) | 150 µs nibble-counter timeout ([U-4755](../unknowns/U-4755-marty-mouse-timing.md)) |
| Towns keyboard (8042-type controller) | `0600h`–`0604h`, IRQ 1 | Modelled in `top-marty` (`KEY1`/`KEY2`); **not attached in `top-machine-marty` / desktop** | Host binding waits for `DESK2` ([U-4756](../unknowns/U-4756-marty-keyboard-line.md)–[U-4758](../unknowns/U-4758-marty-keyboard-keys.md)) |
| Internal 3.5-inch floppy drive (MB8877A) | `0200h`–`020Eh`, IRQ 6, DMA 0 | Launch-time disk wired on `console` (`MACH4`, `.topw` overlay); **absent on `car`**; live swap not wired | Side-bit polarity tracked in [U-4703](../unknowns/U-4703-marty-floppy-side-bit.md) |
| Internal CD-ROM drive | `04C0h`–`04CDh`, IRQ 9, DMA 3 | Controller/drive modelled in `top-marty`; **empty tray in `top-machine-marty`** | Connecting `CdMedia` belongs to `BOOT3`; seek curve and undocumented codes in [U-4708](../unknowns/U-4708-marty-cd-seek-times.md), [U-4709](../unknowns/U-4709-marty-cd-unknown-commands.md), [U-4750](../unknowns/U-4750-marty-cd-subcode.md), [U-4752](../unknowns/U-4752-marty-cd-de-emphasis.md) |
| IC card slot | `D00000h`–`DFFFFFh`, `048Ah`/`0490h`/`0491h` | Slot modelled in `top-marty`; **empty slot in `top-machine-marty`** | Card images and TC Marty modem belong to `PCC1` ([U-4753](../unknowns/U-4753-marty-card-registers.md)) |
| RAM expansion card (2 MiB add-on) | `marty.ram = 4mib` (`console` only) | Implemented (`RAM1`, synthetic tests) | Refused on `car`; decode and timing in [U-4711](../unknowns/U-4711-marty-ram-expansion.md), [U-4764](../unknowns/U-4764-marty-ram-card-decode.md) |
| Serial port and SCSI | `0A00h`–`0A0Bh`, `0C30h` | **Absent on console hardware** (open bus, no IRQ 2/3/8) | Open-bus readback tracked in [U-4759](../unknowns/U-4759-marty-serial-ports.md) |

## Performance baseline (`PERF1`)

Measured on **Shiki** (Intel N100, logical CPU 3, Linux 7.3.10-6-omarchy
x86-64, rustc 1.98.1, locked release build at commit `242599605`, landed in
`#4921` / `4e7d3c679`; full protocol in
[docs/tools/top-bench.md](../tools/top-bench.md#fm-towns-marty)).

- **Workload:** `top-bench marty` (Exact profile, `Model::Console`, `2mib`,
  `Enhancements::STOCK`, synthetic 256 KiB System ROM SHA-1
  `3c17fa57c80a16d014dd4c9d3e36f97f6bcd7b15`): 15 kHz 256 × 240 two-layer CRTC
  video, 64 timed 16 × 16 sprites, YM3438 FM, two-channel RF5C68 PCM, and an
  active 386SX main loop with no CD-ROM DMA or desktop presentation.
- **Window:** 120 warm-up + 600 measured fields (345,945,600,000 ticks at
  34,560,000,000 Hz = 10.01 emulated seconds; nominal field budget 16.683 ms).

| Workload | Run | ms/field | × real time | % of 16.683 ms budget | Host instr/field | Host instr/emu s | Final state hash |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| `marty` | Baseline | 15.9067 | 1.05× | 95.3% | 184,979,139 | 11,087,660,671 | `f8c7f6e0a943fa92` |
| `marty` | Repeat | 16.2259 | 1.03× | 97.3% | 184,978,961 | 11,087,650,002 | `f8c7f6e0a943fa92` |

**Play decision:** Exact leaves under 0.8 ms/field of headless margin on Intel
N100 before desktop rendering, CD-ROM transfers, or 640 × 480 high-rate modes.
Milestone 5 therefore authorizes a **Play** profile (`PLAY1` predecoded 386SX
blocks and `PLAY2` line renderer with fallback to Exact) under
[docs/process/FAST-PATHS.md](../process/FAST-PATHS.md). Exact remains the
reference engine and is required for `Hardcore`, `Ranked`, and `Verify` claims.

## Compatibility table (keyed by media hash)

Pursuant to [CLEAN-ROOM.md](../process/CLEAN-ROOM.md) and
[docs/research/marty/README.md §12](../research/marty/README.md#12-library-and-compatibility),
this table contains **no commercial title names**, **no fabricated retail boot
claims**, and **no ROM, disc, or floppy bytes**. No complete public catalogue
distinguishes which FM Towns releases run on Marty hardware, so every tested or
tracked entry is keyed strictly by media hash (`marty-disc-<fingerprint>` for
CD-ROMs, `marty-floppy-<sha256>` for floppies, or SHA-1 for ROM/test targets).

### 1. Synthetic verified coverage (on `main`)

| Media / target | Media hash / key | Model & options | Status | Evidence |
| --- | --- | --- | --- | --- |
| `top-bench marty` synthetic 256 KiB System ROM | SHA-1 `3c17fa57c80a16d014dd4c9d3e36f97f6bcd7b15` | `console`, `2mib`, stock (`ENH1` off) | **Synthetic pass (not retail)** | `PERF1` (`#4921`, `4e7d3c679`): 720 fields (120 warm-up + 600 measured) with 2-layer CRTC video, 64 timed sprites, YM3438 FM, RF5C68 PCM, 48 kHz mix, final state hash `f8c7f6e0a943fa92` |
| Synthetic 80386SX, board, session, runtime, and media-identification suites (`top-i386`, `top-marty`, `top-machine-marty`, `top-session`, `top-runtime`, `top-content`) | Generated per test (no external files) | `console` (`2mib` / `4mib`, stock + `ENH1`), `car` (`2mib`, stock + `ENH1`) | **Synthetic pass (not retail)** | Automated unit/session tests on `main`: 16 console bus-speed loops (`machine/speed.rs`, `single-source (FMT)`), open-step save/restore cuts, battery/RTC/`.topw` overlays, `DBG1`–`DBG5`, `LIB1` `IPL4` disc/floppy identification |

### 2. Public third-party test suites (external media; not run on CI)

| Suite | Upstream revision (no data bundled) | Scope & harness | Status | Notes |
| --- | --- | --- | --- | --- |
| `SingleStepTests/80386` | `96d4dca7dca4111928391204e0bec7b15ebae757` | CPU-only (`crates/top-i386/tests/vectors.rs`, `#[ignore]`) | **Local harness only (not run on CI)** | Requires local `.MOO.gz` files via `I386_VECTORS`; public-domain data never committed |
| `barotto/test386.asm` | `cfd052d1e64d5375dea5a681c1eadeed64ceda2c` | CPU-only (`crates/top-i386/tests/selfcheck.rs`, `#[ignore]`) | **Local harness only (not run on CI)** | GPL-3.0 image assembled locally via `I386_IMAGE`; never committed |
| `drhelius/fmtowns-tests` (5 boot discs) | `248c37a0385aa92ca4736249ea8e3d1bfe500ee0` | `console`, `2mib`, retail firmware + CD boot (`TEST1`) | **Unverified (no private firmware; CD tray not wired in `top-machine-marty`)** | Disc 5 ranges act as `single-source (FMT)` contract ([U-4718](../unknowns/U-4718-marty-test-run-logs.md)); execution blocked on `BOOT2`/`BOOT3` |

### 3. Retail firmware and commercial media (unverified)

| Media / target | Media hash / key | Model & options | Status | Blocking reason / evidence |
| --- | --- | --- | --- | --- |
| Retail Console firmware boot (no disc/floppy; `BOOT2`, `CENSUS2`) | System ROM SHA-1 `7b1c97fa778986134104a6964c8fe13e3654f52e` or mask ROMs `mrom.m36`/`mrom.m37` (see [Firmware requirements](#firmware-requirements-boot1-car1)) | `console`, `2mib` / `4mib` | **Unverified (no private firmware)** | Not run; requires user-supplied console firmware set |
| Retail Car Marty firmware boot (no disc; `CAR1`) | System ROM SHA-1 `e6c359177e4e9fb5bbb7989c6bbf6e95c091fd88` + Car Extension 0–3 (see [Firmware requirements](#firmware-requirements-boot1-car1)) | `car`, `2mib` | **Unverified (no private firmware)** | Not run; car navigation/TV/audio extras unmodelled ([U-4714](../unknowns/U-4714-marty-car-marty-hardware.md), [U-4765](../unknowns/U-4765-marty-car-decode.md)) |
| Retail CD-ROM titles (single disc or 1–99 disc playlists; `BOOT3`, `CENSUS3`, `TEST2`) | Keyed by `marty-disc-<64-hex-fingerprint>` or set key (**0 recorded**) | `console` / `car` | **Unverified (no private firmware/disc; CD disc attachment not wired in `top-machine-marty`)** | 0 verified; requires connecting `CdMedia` to `top-machine-marty` (`BOOT3`) and user-supplied retail firmware and discs |
| Retail bootable & data floppy titles (`BOOT3`, `CENSUS3`) | Keyed by `marty-floppy-<64-hex-sha256>` (**0 recorded**) | `console` (`2mib` / `4mib`; refused on `car`) | **Unverified (no private firmware/floppy)** | 0 verified; launch-time floppy attachment is wired, but retail boot requires user-supplied firmware (`BOOT2`, `BOOT3`); live disk swap is not yet wired |

Moving any retail row out of **Unverified** requires an owner-verified or
reproducible local run recording: build commit, `marty.model`, `marty.ram`,
`ENH1` settings (`marty.sprite_limit_off`, `marty.cd_speed`,
`marty.cpu_clock`), firmware set SHA-1 digests, media hash (`marty-disc-*`
canonical fingerprint / raw track SHA-1 or `marty-floppy-*` SHA-256), attached
peripherals, milestone reached (`BOOT2` menu, `BOOT3` boot, ingame), and
observed picture, audio, or input issues.

## Known limits and open unknowns

- **Media and desktop gaps.** CD-ROM disc attachment (`BOOT3`), IC card images
  (`PCC1`), keyboard attachment (`DESK2`), live floppy swap, and desktop launch
  / settings UI (`DESK1`–`DESK3`) are not yet wired.
- **Performance and profiles.** Exact is the only profile today; `PLAY1` and
  `PLAY2` are authorized by `PERF1` for Milestone 5.
- **Rewind and cheats.** Rewind is disabled by default due to 5–7 MiB saved
  states (ADR-0071), and there is no cheat engine for this family.
- **Key open hardware unknowns (`U-4700`–`U-4765`).** Boot-, timing-, and
  compatibility-relevant questions include:
  - [U-4700](../unknowns/U-4700-marty-386-features-used.md) (which 80386 features console software uses: paging, v8086, task switching)
  - [U-4701](../unknowns/U-4701-marty-sprite-order.md), [U-4702](../unknowns/U-4702-marty-sprite-first-rows.md), [U-4747](../unknowns/U-4747-marty-sprite-entry-time.md), & [U-4749](../unknowns/U-4749-marty-sprite-other-slow-down.md) (sprite priority, clear rows, entry timing, and bus contention)
  - [U-4703](../unknowns/U-4703-marty-floppy-side-bit.md) (floppy side-bit polarity)
  - [U-4704](../unknowns/U-4704-marty-high-rate-modes-in-ntsc-field.md) & [U-4705](../unknowns/U-4705-marty-dot-clock-origin.md) (24/31 kHz placement in the NTSC field and dot-clock origin)
  - [U-4706](../unknowns/U-4706-marty-ru6101mf.md) & [U-4707](../unknowns/U-4707-marty-mixer-levels.md) (RU6101MF vs. RF5C68 and board mixer levels)
  - [U-4708](../unknowns/U-4708-marty-cd-seek-times.md), [U-4709](../unknowns/U-4709-marty-cd-unknown-commands.md), [U-4750](../unknowns/U-4750-marty-cd-subcode.md), & [U-4752](../unknowns/U-4752-marty-cd-de-emphasis.md) (CD seek/spin-up curve, undocumented commands `81h`/`86h`/`1Fh`/`9Fh`, subcode, and de-emphasis)
  - [U-4710](../unknowns/U-4710-marty-dma-address-translation.md), [U-4761](../unknowns/U-4761-marty-bus-waits.md), & [U-4762](../unknowns/U-4762-marty-dma-bus-share.md) (DMA high-byte translation, exact bus waits, and DMA bus sharing)
  - [U-4711](../unknowns/U-4711-marty-ram-expansion.md) & [U-4764](../unknowns/U-4764-marty-ram-card-decode.md) (4 MiB RAM expansion decode, waits, and factory vs. aftermarket evidence)
  - [U-4714](../unknowns/U-4714-marty-car-marty-hardware.md) & [U-4765](../unknowns/U-4765-marty-car-decode.md) (Car Marty hardware, identification, and unmodelled extras)
  - [U-4715](../unknowns/U-4715-marty-zoom-button.md), [U-4754](../unknowns/U-4754-marty-six-button-pad.md), [U-4755](../unknowns/U-4755-marty-mouse-timing.md), & [U-4756](../unknowns/U-4756-marty-keyboard-line.md)–[U-4758](../unknowns/U-4758-marty-keyboard-keys.md) (Zoom button, six-button pad, mouse timing, and keyboard details)
  - [U-4716](../unknowns/U-4716-marty-mask-rom-hashes.md), [U-4717](../unknowns/U-4717-marty-free-firmware.md), & [U-4722](../unknowns/U-4722-marty-font-20-window.md) (mask ROM hash pairs, free firmware limits, and 20-dot font window)
  - [U-4718](../unknowns/U-4718-marty-test-run-logs.md) (missing hardware run logs behind `fmtowns-tests` expected ranges)

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build commit, `marty.model`, `marty.ram`, `ENH1` settings, firmware
SHA-1 digests, attached controllers, and the disc or floppy by hash. Never
attach a firmware ROM, disc image, floppy image, or memory dump.

Owner-verified results: none recorded yet.
