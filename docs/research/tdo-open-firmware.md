<!-- SPDX-License-Identifier: MPL-2.0 -->
# Open 3DO firmware: design note

- **Date:** 2026-12-23
- **Tracking:** [#905](https://github.com/Tower-of-Power/topemu/issues/905), epic [#422](https://github.com/Tower-of-Power/topemu/issues/422). Implementation stays blocked by [#902](https://github.com/Tower-of-Power/topemu/issues/902).
- **Status:** design note. No firmware code.
- **First target:** the Panasonic FZ-1 USA board: discrete chipset, NTSC, no second ROM.

**Recommendation: write the missing boot specification first, then decide.** An open ROM is feasible for discs that supply their own Portfolio kernel. Its size is not known for discs that rely on modules in the console ROM, because that could mean writing a kernel, a filesystem and device drivers. Our specifications do not say how many discs are in each group. They also do not contain the boot record layout or the kernel's entry contract, so nobody can write the loader from main today.

**Update.** The [boot specification](../specs/3do-open-firmware-boot.md) (cut T1) now answers most items marked unknown below. Where the two differ, the specification is right. Its last section lists the go or no-go inputs for T3.

**Provenance.** This note uses only specifications, ADRs, unknowns and code on main. Its author did not open a console ROM, vendor source or another emulator's replacement firmware. Several specifications cited here were written by agents who read the archived Portfolio source, and those agents may not implement this ROM ([CLEAN-ROOM.md](../process/CLEAN-ROOM.md)). An implementer uses this note and the specifications only.

Each item below is marked:

- **Specified:** a specification on main says it.
- **Inferred:** it follows from specified facts, with the reasoning given.
- **Unknown:** our specifications do not say.

"Board note N" means the numbered note in the [board specification](../../crates/top-machine-tdo/src/board.rs). The same style is used for the [drive](../../crates/top-machine-tdo/src/drive.rs), [CLIO](../../crates/top-clio/src/lib.rs), [MADAM](../../crates/top-madam/src/lib.rs) and [ARM60](../../crates/top-arm/src/armv3/mod.rs) specifications. "OS spec" is the [Portfolio debugging specification](../specs/3do-portfolio-os-debug.md).

## Two jobs, not one

The console ROM does two different jobs (board note 11):

1. **Boot and DIPIR.** Bring up the board, identify the disc, check it, load its system software and enter it. DIPIR also runs again after a media change.
2. **Portfolio in ROM.** Some ROMs contain a kernel, operator, filesystem and folios, used by the built-in interface and by some disc boots.

The OS spec records both a disc kernel and a "ROM kernel booted over CD" flag (§1.3). U-1080 says many retail titles boot their own disc kernel. So these cases exist:

| Case | What the open ROM needs | Feasibility |
| --- | --- | --- |
| A. The disc supplies the kernel and every module it needs | Job 1 only | Feasible once the missing specification exists |
| B. The disc supplies a kernel but expects some module from ROM | Job 1 plus those modules | Unknown size. U-3814 |
| C. The ROM kernel runs the disc | Job 1 plus a compatible Portfolio | A project of its own, not proposed here |
| D. Audio CD or no disc | A player or a simple screen | Optional |

The first product is case A. The ROM must detect B and C where the boot records allow it, and say so on screen.

## State when control passes to the disc's system

| Item | State | Mark | Source |
| --- | --- | --- | --- |
| CPU at reset | SVC32, IRQ and FIQ masked, PC=0 through the ROM overlay | specified | Board note 8, ARM60 note 10 |
| CPU mode and masks at kernel entry | Supervisor with both masks set is the safe choice | inferred | The kernel installs the vectors itself, so no interrupt can be handled before that |
| R0–R14 at kernel entry | Arguments, stack and return address not recorded | unknown | U-3815 |
| Kernel address | The kernel's load address is stored at `0x00000028` before entry | specified, not confirmed for every ROM | OS spec §1.2, U-1082 |
| Kernel image header | 128-byte AIF header, then a 128-byte 3DO header | specified | OS spec §1.2 |
| Entry offset, relocation and zeroed data | Not recorded | unknown | U-3815 |
| Exception vectors | Installed by kernel startup | specified | OS spec §1.2, board note 11 |
| Reset overlay | Ended by a CPU store to `0x00000000–0x00FFFFFF` | specified | Board note 1 |
| DRAM and VRAM | 2 MiB at 0 and 1 MiB at `0x00200000`, `MSYSBits`=`0x29` | specified | Board note 1 |
| ROM1 and NVRAM | `0x03000000` and `0x03140000` | specified | Board memory map |
| RAM reserved by DIPIR | Location and lifetime not recorded | unknown | U-3816 |
| `MCTL`, `SLTIME`, fences | Fields specified, handoff values not | unknown | MADAM register map, U-3817 |
| CLIO interrupts | Clear after power-on. Stock handoff value not recorded | unknown | CLIO note 3, U-3817 |
| Timer slack | Firmware calibrates it against video. 336 gives a 16 µs lap | specified. CLIO note 7 names Portfolio, so whether the ROM must set it first is unknown | Board note 9, CLIO note 7, U-3817 |
| `CSTATBITS` | Cause bits are cleared by writing zeros. Whether the kernel reads the cause is not recorded | unknown | Board note 8, U-3817 |
| Watchdog | Inactive until the first `0xB` write. After that it resets the machine if it is not serviced | specified. Handoff state unknown | CLIO note 17, U-3817 |
| XBUS | `ARMCTL`=1 after reset. The drive latches a media-access flag at power-on and on bus reset | specified | CLIO notes 13 and 15, drive note 2 |
| Drive after boot | Speed, mode page, selected device and pending flags not recorded | unknown | U-3817 |
| Video | A valid VDL must be in VRAM before video DMA is enabled | inferred | The display list processor reads only VRAM and follows whatever address it is given |
| VDL address and display at handoff | Not recorded. Addresses in U-1078 are later observations | unknown | U-3818 |
| Audio output | `AUDOUT`=`0xC0050F0F`, which gives 44,100 Hz. Retail firmware writes it on every reset, and the audio folio normally keeps it | specified | CLIO note 16. The input clock is U-1058 |
| DSPP program and FIFOs | Not recorded | unknown | U-3818 |
| NVRAM | A formatted 32 KiB volume. Stock firmware changes the image early in boot | format specified, the bytes it changes are not | [NVRAM specification](../../crates/top-machine-tdo/src/pbus.rs) §§6 and 9, U-1079 |

## What an open ROM must provide

### Cold boot

Specified by board notes 1 and 11 and CLIO note 17:

1. Branch to the permanent ROM address and read the reset cause.
2. On power-on or watchdog reset, set safe MADAM controls, end the overlay, and prime refresh and VRAM.
3. Size memory. For FZ-1 USA the result must be `MSYSBits`=`0x29`.
4. Clear the acknowledged cause bits, set up a display, and write the retail `AUDOUT` word with the DSPP stopped.
5. Reset the expansion bus, find the drive and wait until it is ready.
6. Run the disc path.

Memory tests and other power-on diagnostics can be skipped. Their only observable results are the settings that later code uses.

### Disc path

Drive note 11 gives the retail order. The firmware reads the volume label and the boot record table, then authenticates a bootstrap stored on the disc. That bootstrap loads the system components, and the Portfolio shell then opens `LaunchMe`.

The open ROM should **take the place of the disc bootstrap**, not run it. The bootstrap block is protected and needs a firmware key to decode. The components are described as a payload followed by a 64-byte signature, and ordinary files are readable through the sector path. The proposed loader therefore:

1. reads and validates the volume label, whose layout is in the [OperaFS specification](../../crates/top-content/src/disc/operafs.rs);
2. reads the boot record table and finds the system components;
3. checks every address, length and overlap before copying;
4. copies the payloads and leaves the signature trailers out;
5. builds the documented handoff state and enters the kernel.

That a component is loadable without decoding is **inferred** from drive note 11. U-3813 must confirm it, and is the first go or no-go point. The record layout is U-3812.

### Warm DIPIR service

This part stays in use after the game starts. The Portfolio driver acknowledges the media-access flag, latches `DIPIR1` and requests a soft reset, expecting the ROM to handle it and resume (U-1078). It happens at cold boot too, so it is required even for a disc that is never changed.

The ROM must, on a reset with the DIPIR cause:

- save the interrupted PC and status, which arrive in `R14_svc` and `SPSR_svc` (U-1021);
- end the overlay without damaging DRAM owned by the running system;
- inspect the device named by the old-device latch;
- acknowledge the cause, restore what it changed, and return.

The return value, the RAM it may use and the treatment of a different disc are unknown (U-3816).

### Services and devices

| Service | Retail owner | Open ROM |
| --- | --- | --- |
| Kernel, folios, operator, filesystem, shell | Depends on ROM and disc (U-1014) | Taken from the disc in case A. Never copied from a console ROM |
| CD driver | Portfolio operator | None after handoff. The ROM has a private polled reader for boot |
| NVRAM filesystem | Portfolio, with formatting by the ROM or its storage manager | Leave a valid volume alone. Format an invalid one with the empty layout in the NVRAM specification §9. Only the retail comment and padding bytes are open (U-1074). TopEmu already formats a new image, so this is a fallback |
| Kernel signature check (`RSACheck`, OS spec §3.2) | Kernel | Not patched. Where the key comes from is unknown (U-3814) |
| Kanji font in ROM2 | Second ROM | Not provided. Japanese models are out of the first target |
| Audio CD player | ROM | Later and optional |
| Logo, sound, built-in interface | ROM | Original TopEmu screen, silent |

### Region and video standard

The catalogue row selects the board and video standard. The ROM sets up what the board has. The retail source includes a PAL check on the OS version as a build choice (drive note 11), but we do not know which ROMs use it. The NTSC target does not have one. PAL needs a decision after U-3819.

## Authentication

Retail firmware checks the bootstrap and the components with a key held in the ROM. The open ROM has no such key: none is in our specifications, and taking it from a dump would break the clean-room rule. The options are:

| Option | Result |
| --- | --- |
| 1. Load without a signature check, after structural validation, and record "not authenticated" | **Proposed.** Meets the goal of #905 |
| 2. Accept only project-signed media | Clean, but cannot start existing discs |
| 3. Ask the user for a key | Creates a new secret file to manage and does not make the ROM stock |

Option 1 does not match one phrase in [ADR-0026](../adr/0026-3do-family.md). Its row for #905 says "Portfolio handoff with authenticated media". An amendment must settle that wording before the loader is written. This note only proposes the reading: the user supplies ordinary retail media, and the ROM does not claim to have verified it.

Rules under option 1:

- **Bad structure** (missing label, records out of range, overlapping loads) stops on an original error screen that names the failed step.
- **A signature is never reported as valid.** The ROM did not check it.
- **Modules missing from the disc** are reported as unsupported by the open firmware, not as a bad disc.
- **No fallback.** A disc that a stock ROM refuses is never retried with the open ROM, nor the reverse.
- **No key, decoded block or patch offset** from retail firmware enters the repository.

### Identity and claims

- **The disc digest does not change.** ADR-0026 already binds the ROM1 SHA-256, firmware class and authentication policy beside it. "Not authenticated" is a new value of that policy.
- **States, movies and netplay** do not cross between stock, patched and open firmware.
- **Hardcore, Ranked and Verify are refused.** The refusal exists for `OpenFirmware` ([options](../../crates/top-session/src/tdo/options.rs)).
- **Selection is explicit.** The user opts in through `AllowOpenFirmware`, and automatic resolution stays stock only.
- **The class is too broad today.** `TdoFirmware::synthetic` labels every test image `OpenFirmware` ([config.rs](../../crates/top-tdo/src/config.rs)). The catalogue row must identify the project ROM by SHA-256. Fixtures need a separate label, so that the class alone never means "the TopEmu ROM".

This follows [firmware/a5200-open](../../firmware/a5200-open/README.md) for an embedded image with its own catalogue row, [firmware/gba-openbios](../../firmware/gba-openbios/README.md) for a stock or open source choice, and [firmware/snes-ipl](../../firmware/snes-ipl) for refused claims.

## Build and tests

| Topic | Decision |
| --- | --- |
| Directory | `firmware/tdo-open` |
| Language | ARM assembly, limited to ARMv3 instructions, big-endian |
| Tools | GNU Binutils 2.44 for `arm-none-eabi`, from [build-gba-binutils.sh](../../tools/build-gba-binutils.sh) |
| To check first | That this build assembles and links big-endian ARMv3 correctly. The existing user is little-endian ARM7TDMI, and nothing here was built |
| Instruction check | A script that rejects halfword transfers, `BX`, long multiplies and Thumb in the image |
| Output | 1,048,576 bytes, reproducible, with a checked-in `sha256` |
| Product build | Embed the image, so Cargo needs no assembler |
| Catalogue | ROM1 (`System`) role, `OpenFirmware` class, FZ-1 USA row only at first |

Assembly fits cases A and D. A ROM with its own Portfolio would need a compiler and a new toolchain decision.

Tests use only discs written for this repository. The [drive tests](../../crates/top-machine-tdo/src/drive_tests.rs) already build an OperaFS image in memory.

- **Handoff probe disc:** a fake kernel component records CPU, memory and readable device state.
- **Loader set:** records out of order, at the last sector, overlapping, too long, and pointing outside DRAM.
- **Refusal set:** no disc, audio disc, no label, no kernel record, disc that asks for a ROM module.
- **Warm DIPIR:** request the soft reset from a known PC with known registers and a RAM checksum, then verify the return. Repeat with the same disc, a changed disc and an open tray.
- **Memory:** sizing ends at `0x29`, and the overlay ends without losing the triggering store.
- **NVRAM:** a valid image is unchanged after boot, and an invalid one becomes the empty volume of the specification.
- **Audio:** `AUDOUT` holds the retail word at handoff on both reset paths.
- **Identity:** state mismatch, explicit selection and refusal of all three claims.

A synthetic disc proves the loader, not Portfolio. Starting Portfolio needs a disc from the maintainer's private set, named by hash in the test record.

## Cut list

Sizes are estimates of changed lines, excluding generated image bytes.

| PR | Content | Size | Blocked by |
| --- | --- | --- | --- |
| T1 | Boot specification: record table, component format, kernel entry, warm DIPIR, hardware handoff. Settles U-3812 to U-3818 where evidence allows | 500–1,000 lines of text | Nothing technical. Needs a research agent who will not implement |
| T2 | Survey of the maintainer's discs: kernel version, module names and origin, by hash only. Sizes cases A, B and C | 200–500, mostly a private-media tool and a table | T1 |
| T3 | ADR-0026 amendment: authentication policy, fixture label, scope of case A. **Go or no-go** | 60–150 lines of text | T1, T2 |
| T4 | Toolchain proof: big-endian ARMv3 image, instruction check, cold boot to a TopEmu screen | 600–1,000 | T3, #902 |
| T5 | Polled CD reader, label and record parser, loader, refusal screens, fixture discs | 1,200–2,000 | T4 |
| T6 | Handoff state and warm DIPIR service | 800–1,500 | T5, U-3815, U-3816 |
| T7 | Catalogue row, embedded image, explicit selection, identity and interface text | 400–800 | T6 |
| T8 | First case A disc reaches `LaunchMe`, then compatibility fixes. Decides whether #905 can close | 200–1,000. Low confidence | T7 |
| T9 | Optional: audio CD player | 800–1,500 | T7 |
| T10 | Optional: Anvil, PAL and Japanese rows | 400–1,000 per group | T8, U-3819 |
| — | Case B modules | Not estimated | T2 |
| — | Case C, an open Portfolio | Not estimated. Needs its own epic | T2 and an owner decision |

T1 to T3 cost little and answer the main question. No firmware code should start before T3.

## Where the specifications are too thin

- Boot record table: position, record fields, component types and flags (U-3812).
- Whether every component is loadable without the protected bootstrap (U-3813).
- Which modules the disc's system expects from ROM, and where the kernel's signature key comes from (U-3814).
- Kernel entry address, registers, stack and boot arguments (U-3815).
- Warm DIPIR return value, reserved RAM and changed-disc behaviour (U-3816).
- MADAM, CLIO, watchdog and drive state at handoff (U-3817).
- Display, DSPP and audio FIFO state at handoff (U-3818).
- PAL and per-model checks, by firmware hash (U-3819).

U-1014 already covers the module inventory of each retail ROM. U-3814 asks the reverse question: what the disc side needs.
