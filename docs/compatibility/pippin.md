<!-- SPDX-License-Identifier: MPL-2.0 -->
# Apple Pippin compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

**No retail Pippin console ROM and no commercial Pippin disc have been run.**
Everything verified on `main` uses synthetic PowerPC 603 programs, synthetic
Apple Partition Map / HFS disc fixtures, and deterministic host-session tests.
Desktop launch and the family settings page (`P-2`–`P-5`) are not yet wired,
and the `PIP` sidebar row remains hidden. Expect retail firmware bring-up
(`M-4`–`M-9`) and retail discs to expose unverified hardware behaviour once a
user-supplied ROM and retail media are tested.

## Console models and regions

| Model | Region | Observed / reported ROM revisions | On-board RAM | TopEmu status |
| --- | --- | --- | --- | --- |
| Bandai Pippin Atmark (`PA-82001`) | Japan (1996, NTSC/VGA) | `1.3` observed in Open Firmware ([README.md §2.9](../research/pippin/README.md#29-firmware)); `1.0` / `1.2` (`secondary`, unverified per-model pairing; `golden-master` is a pre-release flash image) | 5 MiB main RAM (4 MiB + 1 MiB banks) + 1 MiB frame buffer (6 MiB combined) | Modelled in host session (**synthetic only; retail boot unverified**); `pippin.rom` accepts any of the 4 catalogued revisions |
| Bandai Pippin @WORLD | United States (1996, NTSC/VGA) | `1.2` observed in Open Firmware ([README.md §2.9](../research/pippin/README.md#29-firmware)); `1.3` (`secondary`, unverified per-model pairing) | Unconfirmed (6 MiB vs. 8 MiB reported: [U-5022](../unknowns/U-5022-pippin-ram-per-model.md)) | Refused at launch pending `M-14` and `U-5022` |
| Katz Media KMP 2000 | Europe and Canada (1997, PAL/NTSC/VGA) | `1.3` (`secondary`, [README.md §2.10](../research/pippin/README.md#210-models-regions-and-library); optional external 50-pin SCSI) | Unconfirmed (8 MiB reported: [U-5022](../unknowns/U-5022-pippin-ram-per-model.md)) | Refused at launch pending `M-14` and `U-5022` |

## What is implemented (synthetic verification only)

- **Library and disc identification (`S-8`, `P-1`).** Read-only parsing in
  `top-disc` and `top-content` identifies Mode 1 CD-ROM tracks (`.iso`, `.cue`,
  `.chd`, and ordered multi-disc sets) carrying an Apple Driver Descriptor
  Record (`ER`), an Apple Partition Map (`PM`), a bootable `Apple_HFS` volume
  (`LK` boot blocks and `BD` Master Directory Block), and the Pippin
  authentication-file trailer words at MDB offsets `0x1F8..=0x1FF`
  ([disc-layout.md](../research/pippin/disc-layout.md)). Standard bootable
  Macintosh CDs without the Pippin MDB trailer are not claimed. Disc entries
  use profile `apple.pippin` (`PIP`) and content key
  `pippin-disc-<fingerprint>`.
- **Memory expansion (`M-13`).** Choose `pippin.expansion` per console or per
  disc at launch: `none` (default), `2mib`, `4mib`, `8mib`, or `16mib`. The
  module adds RAM to the Atmark's 5 MiB main RAM (`5` to `21 MiB` main RAM);
  video memory stays at 1 MiB (`6` to `22 MiB` combined). Synthetic programs
  probe the installed banks; verification against the retail ROM's sizing
  routine remains part of `M-5` ([U-5022](../unknowns/U-5022-pippin-ram-per-model.md)).
- **Video and audio.** Progressive VGA scan-out (8-bit indexed CLUT
  `Depth::Indexed8` and 16-bit big-endian 1-5-5-5 `Depth::Direct15` in
  `crates/top-pippin/src/video.rs`) with the vertical-blank interrupt (`0x1C`,
  [U-5023](../unknowns/U-5023-pippin-video-interrupt.md)), plus 44.1 kHz
  16-bit stereo AWACS codec output mixed with CD-DA audio tracks and resampled
  to the 48 kHz host output grid. Interlaced scan modes (`Unmodelled::Interlaced`)
  and NTSC/PAL television output with the vertical convolution filter (`B-21`)
  are not implemented and are explicitly refused
  ([U-5040](../unknowns/U-5040-pippin-video-timing.md),
  [U-5041](../unknowns/U-5041-pippin-convolution-filter.md)).
- **Console saves and real-time clock (`P-12`).** Persistent console-owned
  128 KiB flash (`pippin-flash-<model>.sav`,
  [U-5080](../unknowns/U-5080-pippin-flash-storage.md)) and 256-byte Cuda
  parameter RAM (`pippin-parameter-ram-<model>.sav` with its paired `.rtc`
  clock file under ADR-0069 / ADR-0070).
- **Saved states and deterministic movies (`M-11`, `M-12`).** Exact-profile
  saved states and TOPM movie recording/replay verify state hashes, field cuts,
  and picture/sound digests across ADB input, tray swaps, resets, saves, and
  clock state on synthetic workloads. Rewind remains disabled until large-state
  costs (`6`–`22 MiB`) are measured (plan D14, ADR-0071 §5.5).
- **Debugger (`P-6`–`P-9`).** Read-only session probe exposing PowerPC 603
  registers, disassembly, instruction stepping, effective and physical
  breakpoints, BAT/segment/TLB translation views, board device snapshots,
  exception/interrupt traces, and passive Classic Mac OS low-memory, trap-table,
  and heap-zone views.

## Firmware requirements (`M-3`)

A real 4 MiB Macintosh/Pippin Toolbox ROM is required. There is no free
replacement, and TopEmu never patches the ROM or bypasses its disc
authentication check (plan D5, D6).

Choose `pippin.rom` explicitly per console or per disc (`golden-master`, `1.0`,
`1.2`, or `1.3`). There is no implicit fallback to another revision. Place the
matching loose file(s) or ZIP members in the BIOS folder; images are verified
strictly by exact byte length and SHA-1 digest before console saves are opened.

| `pippin.rom` key | Revision | Files & size | Verified SHA-1 digest(s) | Disc signature check at boot |
| --- | --- | --- | --- | --- |
| `golden-master` | Golden Master (1996-01-28, pre-release flash) | 1 × 4,194,304 B | `eb8739cab1807c6c7c51acc7f4a3afc1f9c6ddbb` | No (`secondary`, [U-5082](../unknowns/U-5082-pippin-disc-authentication.md)) |
| `1.0` | Retail 1.0 (four interleaved 16-bit chips, bus order `341s0254`..`341s0251`) | 4 × 1,048,576 B | `7cbf5d6999e890f5e9ab2bc4b10ca897c4dc2016`, `d46ce4d87ca1120dfe2cf2ba01451f035992b6f6`, `e29c764816755662693b25f1fb3c24faef4e9470`, `2f63e215260a42fb7c5f2364682d5e8c0604646f` | Yes (`secondary`, [U-5082](../unknowns/U-5082-pippin-disc-authentication.md)) |
| `1.2` | Retail 1.2 (1996-06-28) | 1 × 4,194,304 B | `3fa02e9b0fa702ac6e02edc08911eac8b50e2d1f` | Yes (regional @WORLD exception unconfirmed: [U-5082](../unknowns/U-5082-pippin-disc-authentication.md)) |
| `1.3` | Retail 1.3 (1996-09-20) | 1 × 4,194,304 B | `8e512af6e34dd823f3defec77d43ecbff1ecad54` | No (`secondary`, [U-5082](../unknowns/U-5082-pippin-disc-authentication.md)) |

## Peripherals

| Peripheral | Port / bus | Current TopEmu support | Notes |
| --- | --- | --- | --- |
| AppleJack controller (13 mapped switches + relative trackball) | ADB port 1 or 2 (default on port 1) | Implemented (`B-13`, synthetic tests) | Base pointer hardware for all retail discs; remaining 5 switch bits and handler details in [U-5066](../unknowns/U-5066-pippin-applejack.md) |
| ADB keyboard | ADB port 1 or 2 (launch choice) | Implemented (`B-14`, synthetic tests) | Recommended for `BDB-*` browser/text/mail/online discs; strict hardware-keyboard requirement vs. on-screen fallback unverified ([U-5090](../unknowns/U-5090-pippin-library-list.md), [U-5067](../unknowns/U-5067-adb-keyboard-mouse.md)) |
| ADB mouse | ADB port 1 or 2 (launch choice) | Implemented (`B-14`, synthetic tests) | Optional pointer alternative to AppleJack trackball ([U-5067](../unknowns/U-5067-adb-keyboard-mouse.md)) |
| GeoPort dial-up modem (14.4 / 33.6 kbit/s) | ESCC serial port (`Z85C30`) | **Not implemented** (quiet absent line; deferred to `X-6`) | Required by 11 documented `BDB-*` network/browser/online discs and optional on 4 mail discs ([library.md](../research/pippin/library.md)) |
| Memory expansion module (2 / 4 / 8 / 16 MiB) | Internal expansion slot (`pippin.expansion`) | Implemented on Atmark (`M-13`, synthetic tests) | Launch-time board option; ROM sizing verification pending `M-5` ([U-5022](../unknowns/U-5022-pippin-ram-per-model.md)) |
| Dock floppy drive, PCI riser cards, external 50-pin SCSI | Underside PCI dock / external SCSI | **Not implemented** (absent; deferred to `X-7` / post-v1) | Not required to boot retail CD-ROM titles (plan D11) |

ADB port attachment is currently a launch-time choice; hot-plugging during play
waits for the `Attach` event (ADR-0065 step 9).

## Compatibility input (by media identity and region)

Pursuant to [CLEAN-ROOM.md](../process/CLEAN-ROOM.md) and
[library.md](../research/pippin/library.md) (`R-LIB`, #2878), this table
contains **no commercial title names**, **no third-party emulation-status
flags**, and **no ROM or disc bytes**. Every retail entry is keyed by disc
identity and reported honestly as unverified until tested against a
user-supplied ROM and disc image.

### Verification baseline

| Media / target | Region / model | ROM | Status | Evidence |
| --- | --- | --- | --- | --- |
| Synthetic PPC 603 test images & synthetic APM/HFS disc fixtures (`top-machine-pippin`, `top-session`, `top-runtime`, `top-content`) | Atmark (JP board model, VGA, `0`–`16 MiB` expansion) | Synthetic test ROMs only | **Synthetic pass (not retail)** | Automated unit/session tests on `main` (CPU, MMU, video/audio, ADB, flash/PRAM/RTC, TOPM replay, P-6..P-9 debugger) |
| Retail ROM boot with no disc (`M-4`–`M-6`, `M-10`) | Atmark (JP) | `golden-master`, `1.0`, `1.2`, `1.3` | **Unverified (no private ROM)** | Not run; requires user-supplied 4 MiB ROM image |
| Retail ROM boot with no disc / discs (`M-14`) | @WORLD (US) | `1.2`, `1.3` | **Unverified / refused at launch** | Blocked on [U-5022](../unknowns/U-5022-pippin-ram-per-model.md) and `M-14` |
| Retail ROM boot with no disc / discs (`M-14`) | KMP 2000 (EU / CA) | `1.3` | **Unverified / refused at launch** | Blocked on [U-5022](../unknowns/U-5022-pippin-ram-per-model.md) and `M-14` |

### Catalogued retail disc inventory (90 CHD SHA-1 digests)

The full 90-disc per-hash inventory (CHD container SHA-1 digests and catalogue
serials from `R-LIB`, pinned to `mamedev/mame` `hash/pippin.xml` `CC0-1.0`
commit `43299ee947b34307404b8c726a19cefd1357d1ad`) lives in
[library.md §3](../research/pippin/library.md#3-disc-inventory-by-chd-sha-1-hash).
Because `hash/pippin.xml` stores **CHD container SHA-1** rather than raw Mode 1
track SHA-1 and does not independently verify regional console locks per disc,
cross-matching against raw-track digests and regional packaging remains open in
[U-5090](../unknowns/U-5090-pippin-library-list.md).

| Serial prefix / group | Discs (unique CHD SHA-1) | Region / console scope | Peripheral notes (`R-LIB`) | Retail boot status |
| --- | ---: | --- | --- | --- |
| `BDB-*` (bundle/system: `BDB-001`..`BDB-026`) | 19 | Atmark (JP) / @WORLD (US) bundle discs (per-hash region unverified: `U-5090`) | Pointer: AppleJack (all 19). Modem: 11 required (`X-6` unimplemented), 4 optional, 4 none. Keyboard: 12 recommended, 3 optional, 4 none (`secondary`) | **Unverified (no private ROM/disc)** |
| `BDE-*` (first-party: `BDE-10003`..`BDE-70024`, incl. 2-disc `BDE-10004`) | 30 | Retail Pippin (Atmark / @WORLD / KMP 2000; per-hash region unverified: `U-5090`) | Pointer: AppleJack base. Keyboard & modem: `unknown` (`U-5090`) | **Unverified (no private ROM/disc)** |
| `BDS-*` (third-party: `BDS-20001`..`BDS-20033`, incl. 2-disc `BDS-20023`) | 24 | Retail Pippin (Atmark / @WORLD / KMP 2000; per-hash region unverified: `U-5090`) | Pointer: AppleJack base. Keyboard & modem: `unknown` (`U-5090`) | **Unverified (no private ROM/disc)** |
| `MUJ-*` (magazine hybrid: `MUJ-9701`, `MUJ-9703-1/2`) | 3 | Japan (`secondary`; per-hash verification open: `U-5090`) | Pointer: AppleJack base. Keyboard & modem: `unknown` (`U-5090`) | **Unverified (no private ROM/disc)** |
| `PEASE*` (dev/utility: `PEASE 2001`, `PEASE002`) | 2 | Unverified (`U-5090`) | Pointer: AppleJack base. Keyboard & modem: `unknown` (`U-5090`) | **Unverified (no private ROM/disc)** |
| Other numeric codes (`01338C`, `41018F`, `41028C`, `41458`, `41588`, `61528`, `71278C`) | 7 | Unverified (`U-5090`) | Pointer: AppleJack base. Keyboard & modem: `unknown` (`U-5090`) | **Unverified (no private ROM/disc)** |
| Unspecified (`?` / missing serial) | 5 | Unverified (`U-5090`) | Pointer: AppleJack base. Keyboard & modem: `unknown` (`U-5090`) | **Unverified (no private ROM/disc)** |
| **Total catalogued** | **90** | — | — | **0 verified / 90 unverified** |

Moving any retail row out of **Unverified** requires an owner-verified or
reproducible local run recording: build commit, console model, `pippin.rom`
revision and SHA-1, `pippin.expansion` setting, disc CHD and raw Mode 1 track
digests, peripherals attached, milestone reached (`M-4`–`M-9`), and observed
picture/audio/input issues.

## Achievements and cheats

**Neither RetroAchievements nor RAM/ROM cheats are supported for Apple Pippin.**
Upstream `rcheevos v12.5.0` assigns no console ID or memory map to Pippin, no
period cartridge cheat hardware exists, and Classic Mac OS System 7.5.2 runs
under PowerPC 603 virtual memory with dynamic Memory Manager heap relocation.
See the full technical analysis, integrity-gate policy, and future contract in
[achievements-and-cheats.md](../research/pippin/achievements-and-cheats.md)
(`P-11`).

## Known limits and open unknowns

- **Desktop integration (`P-2`–`P-5`).** Launch wiring, firmware/options UI,
  pointer capture, output switch, and Pippin locale strings remain open.
- **Performance (`X-1`–`X-5`).** Exact interpreter only; no Play profile or
  real-time speed measurement exists yet.
- **Rewind (D14, ADR-0071).** Disabled pending large-state (`6`–`22 MiB`)
  measurements.
- **Deferred hardware.** Interlaced NTSC/PAL television output and convolution
  filter (`B-21`), GeoPort modem (`X-6`), dock floppy drive (`X-7`), external
  SCSI, and PCI expansion cards are not implemented.
- **Hardware and media unknowns (`U-5001`–`U-5099`).** Boot- and
  compatibility-relevant open questions include:
  - [U-5020](../unknowns/U-5020-pippin-clock-tree.md) (clock tree and bus ratio)
  - [U-5021](../unknowns/U-5021-pippin-memory-map.md) (memory map independent proof)
  - [U-5022](../unknowns/U-5022-pippin-ram-per-model.md) (on-board RAM for @WORLD / KMP 2000 and bank aliases)
  - [U-5023](../unknowns/U-5023-pippin-video-interrupt.md) (vertical-blank interrupt bit)
  - [U-5024](../unknowns/U-5024-pippin-dma-descriptor.md) (DMA descriptor and channel count)
  - [U-5025](../unknowns/U-5025-pippin-unmapped-access.md) (unmapped bus access response)
  - [U-5040](../unknowns/U-5040-pippin-video-timing.md) & [U-5041](../unknowns/U-5041-pippin-convolution-filter.md) (video timing and convolution filter)
  - [U-5050](../unknowns/U-5050-awacs-details.md) (AWACS codec and CD-DA path)
  - [U-5055](../unknowns/U-5055-pippin-disc-scsi-controller.md) & [U-5056](../unknowns/U-5056-pippin-drive-identity.md) (SCSI controller and CD-ROM drive identity / vendor commands)
  - [U-5066](../unknowns/U-5066-pippin-applejack.md) & [U-5067](../unknowns/U-5067-adb-keyboard-mouse.md) (AppleJack and ADB keyboard/mouse details)
  - [U-5080](../unknowns/U-5080-pippin-flash-storage.md) (128 KiB flash layout and wiring)
  - [U-5082](../unknowns/U-5082-pippin-disc-authentication.md) (disc authentication and ROM 1.2 regional differences)
  - [U-5090](../unknowns/U-5090-pippin-library-list.md) & [U-5099](../unknowns/U-5099-pippin-disc-block-size-and-drivers.md) (library count, per-disc peripheral needs, disc block size, and driver partitions)

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build commit, console model, `pippin.rom` revision SHA-1,
`pippin.expansion` setting, attached ADB devices, and the disc by hash. Never
attach a ROM, disc image, or memory dump.

Owner-verified results: none recorded yet.
