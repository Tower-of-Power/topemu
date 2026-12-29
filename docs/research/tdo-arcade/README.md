<!-- SPDX-License-Identifier: MPL-2.0 -->
# American Laser Games 3DO arcade hardware research

- 2026-12-29 · American Laser Games (ALG) 3DO arcade (`alg3do`) · [Implementation plan and reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md)
- First target is the **ALG 3DO Opera-based arcade cabinet** (Panasonic FZ-1 class mainboard paired with the custom **Coyote** arcade interface board, 2× CD-ROM drive, and either dual light guns or *Orbatak*'s trackball/arcade-pod harness).
- This study covers first-generation **Opera** (ARM60 + MADAM + CLIO/DSPP) hardware only. **Konami M2** (dual PowerPC 602) is explicitly out of scope ([§6](#6-boundary-vs-konami-m2)).

TopEmu already implements the retail 3DO console core across `top-arm`, `top-madam`, `top-clio`, `top-dspp`, `top-tdo`, and `top-machine-tdo` (including a working `0x4D` GameGun, `0x49` mouse/trackball, and `0xC0` *Orbatak* arcade pod on PBUS). What distinguishes an ALG 3DO arcade cabinet from a retail FZ-1 is the **cabinet integration layer**: the Coyote interface board bridging JAMMA / coin / service / test / gun signals, the arcade firmware (`alg3do` / `saot_rom2.bin`), cabinet-scoped NVRAM, heavy-duty CD-ROM media handling, and cabinet-specific PBUS device ordering and button assignments.

## Evidence and limits

Confidence levels follow [docs/process/CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):

- **O** (`official`) — Period 3DO Company / Panasonic documentation (*Opera Hardware Specification*, *Opera Hardware Addresses*, *FZ-1 Technical Guide*, *ARM60 Datasheet*) cited in TopEmu's existing module headers.
- **V** (`official (vendor source)`) — Period *Portfolio OS* source (`trapexit/portfolio_os` at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`) as cited in `crates/top-machine-tdo/src/pbus.rs`.
- **P** (`single-source (Opera)`) — Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, all legacy per-game hacks disabled/absent) as cited in TopEmu's 3DO module headers.
- **M** (`single-source (MAME)`) — MAME `src/mame/misc/3do.cpp` (`043dda967f580d5d926124c2f866b9e5ce46f663` cited in TopEmu's 3DO headers; live web references also note `alg3do`, `orbatak`, `sht3do`, and `saot_rom2.bin` on `master`).
- **W** (`single-source`, secondary) — Public arcade preservation pages (Dragon's Lair Project, Archive3DO, Spawn.link, RetroBat/Libretro docs).
- **T** — Audited TopEmu repository state at `2e19e69f4` (`main` base of this branch).
- **unknown** — Unresolved questions filed in `U-6230..U-6249` ([§7](#7-known-unknowns)).

No arcade PCB, Coyote board, firmware image, or disc image was examined or executed for this study. No ROM, BIOS, disc, or extracted asset is included.

---

## 1. Retail 3DO FZ-1 core vs ALG 3DO arcade delta

**O, T (`crates/top-machine-tdo/src/board.rs:1-45`, `crates/top-time/src/lib.rs:1158-1230`).** At the silicon core, ALG 3DO arcade cabinets use modified first-generation Panasonic 3DO (FZ-1 class) Opera hardware rather than a redesigned motherboard (**W**, Dragon's Lair Project).

| Subsystem | Retail 3DO FZ-1 | ALG 3DO Arcade Cabinet | Evidence / Delta |
|---|---|---|---|
| CPU | GEC Plessey ARM60 (ARMv3, 32-bit big-endian), 12.5 MHz stock (25 MHz B-clock) | Same ARM60 core and nominal clock | **O, W**; exact crystal tolerances & ASIC revision unconfirmed ([U-6230](../../unknowns/U-6230-alg3do-board-revisions.md)) |
| System ASICs | Discrete Green MADAM (`MN7A020UDA`) + Green CLIO (`MN7A021UDB`) + embedded DSPP | Same Opera ASIC family (FZ-1 class) | **O, W**; confirm no Preen/Anvil arcade revisions ([U-6230](../../unknowns/U-6230-alg3do-board-revisions.md)) |
| Main DRAM | 2 MiB (two 1 MiB sets) at `0x0000_0000..=0x001F_FFFF` | 2 MiB | **O, T**; no evidence of expanded RAM |
| VRAM | 1 MiB at `0x0020_0000..=0x002F_FFFF` (SPORT/SVF at `0x0320_0000..=0x032F_FFFF`) | 1 MiB | **O, T** |
| Boot ROM (`ROM1` / `ROM2`) | 1 MiB consumer BIOS at `0x0300_0000..=0x030F_FFFF` (reset shadow `0x0000_0000..=0x02FF_FFFF`); RSA disc check enforced; Kanji `ROM2` on JP units only | ALG arcade firmware (`alg3do`: `saot_rom2.bin` / `3do_arcade_saot.bin`, reported **512 KiB** / `0x80000`); no retail consumer attract/RSA gate reported | **M, W**; exact `0x0300_0000` decode, mirroring, and RSA/ROM2 role unresolved ([U-6231](../../unknowns/U-6231-alg3do-bios-rom-map.md)) |
| NVRAM | 32 KiB SlowBus SRAM at `0x0314_0000..=0x0315_FFFF` (mirrored `0x0316_0000..=0x0317_FFFF`), 1 byte per word on `D7:0`, `LinkedMemDisk` v2 | Same 32 KiB SlowBus SRAM hardware, used for coin/pricing/bookkeeping, high scores, and gun calibration | **O, M, T**; factory defaults and file layout unresolved ([U-6243](../../unknowns/U-6243-alg3do-nvram-defaults.md)) |
| Audio | DSPP inside CLIO; 16.9344 MHz / 384 = 44,100 Hz `AUDWS` | Same DSPP core; cabinet audio amplifier / mono-stereo routing via harness | **O, T, W**; amplifier routing & gain unresolved ([U-6244](../../unknowns/U-6244-alg3do-audio-video-routing.md)) |
| Optical drive | Matsushita/MEI CR-560 / CR-560B 2× CD-ROM on XBUS unit 0 (`0x0340_0500..=0x0340_05FF`, 32 KiB buffer, 150 sectors/s data, 75 sectors/s CD-DA) | Same 2× CD-ROM interface with heavy-duty commercial spindle motor replacement for daily arcade duty | **O, W**; seek/read timing deltas vs retail CR-560B unresolved ([U-6242](../../unknowns/U-6242-alg3do-title-manifest.md)) |
| Control / Cabinet I/O | DE-9 PBUS daisy-chain (`0x0330_0570..=0x0330_057F`, `MCTL[15]`, `CLIO INT1[0]`); no JAMMA, coin, or test inputs | **Coyote** interface board bridging JAMMA / cabinet harness, coin doors, service/test/start switches, and arcade light guns or trackballs | **W, M, P**; schematic and non-PBUS wiring unresolved ([U-6232](../../unknowns/U-6232-alg3do-coyote-wiring.md)) |
| Video output | Consumer NTSC/PAL composite, S-Video, RF (AV port) | Arcade CRT monitor RGB + sync via Coyote/cabinet harness | **W**; scan/sync buffering and monitor mode unresolved ([U-6244](../../unknowns/U-6244-alg3do-audio-video-routing.md)) |
| FMV cartridge slot | 68-pin rear AV I/O port (Woody/CL450 optional) | Not documented as populated on ALG 3DO cabinets | **T, O** |

### Core memory map (inherited from Opera)

Inclusive CPU byte addresses after the reset shadow is cleared (**O, T** `crates/top-machine-tdo/src/board.rs:27-46`):

| Physical range | Size / stride | Function |
|---|---|---|
| `0x0000_0000..=0x001F_FFFF` | 2 MiB | DRAM (two 1 MiB sets, `MSYSBits` decoded) |
| `0x0020_0000..=0x002F_FFFF` | 1 MiB | VRAM (set 0) |
| `0x0000_0000..=0x02FF_FFFF` | Reset R | Boot ROM shadow until a CPU write to `0x0000_0000..=0x00FF_FFFF` |
| `0x0300_0000..=0x030F_FFFF` | 1 MiB | Selected ROM bank (`ROM1` at reset; `ROM2` via CLIO `ADBIO` bit 2 on Green) |
| `0x0310_0000..=0x0313_FFFF` | 256 KiB | SlowBus slot 0 (Brooktree aperture on retail) |
| `0x0314_0000..=0x0317_FFFF` | 128 KiB + mirror | 32 KiB SlowBus SRAM (`D7:0`, 4-byte word stride) |
| `0x0318_0000..=0x031F_FFFF` | 512 KiB | SlowBus slots 2–3 (diagnostic / unpopulated on retail) |
| `0x0320_0000..=0x032F_FFFF` | 1 MiB | VRAM SPORT / SVF special functions |
| `0x0330_0000..=0x0330_07FF` | 2 KiB | MADAM registers (including PBUS DMA `0x0570..=0x057C`) |
| `0x0340_0000..=0x0340_3FFF` | 16 KiB | CLIO registers (including XBUS `0x0400..=0x05FF` and DSPP `0x17D0..=0x3FFF`) |

---

## 2. ALG arcade I/O board (Coyote), JAMMA, and switches

**W (Dragon's Lair Project, Archive3DO).** Earlier American Laser Games arcade cabinets (generations 1–2) paired an **Amiga 500** motherboard with a **Sony LDP-1450 LaserDisc player** and an optoisolator/audio board (**TAOS / TOAS**). When ALG moved to CD-ROM-based 3DO arcade cabinets, that stack was replaced by a modified Panasonic 3DO unit coupled to a custom **Coyote interface board**.

The Coyote board serves as the electrical and protocol bridge between arcade cabinet peripherals and the 3DO hardware:

- **JAMMA / cabinet harness:** Routes coin chutes, service, test, start, and panel inputs, plus speaker audio and CRT video sync/RGB.
- **Arcade peripheral translation:** Adapts commercial arcade light guns (different pinout and internal switch/optical wiring from retail orange `GameGun` peripherals — not directly interchangeable without the adapter) and, on *Orbatak*, dual trackballs and cabinet buttons.
- **No direct retail GPIO evidence:** Existing emulator references (**P, M**, cited in `crates/top-machine-tdo/src/pbus.rs:23-25,637-642,684-691`) expose ALG arcade coin, service, start, and holster inputs **inside PBUS serial packets** rather than on a separate SlowBus MMIO register map:
  - Light-gun cabinets: `0x4D` byte 1 bits `6:3` carry Service, Coin, Start, and Holster.
  - *Orbatak* cabinet: `0xC0` super-extended pad byte 2 carries Coin 1 (bit 5), Coin 2 (bit 4), Start 2 (bit 2), Start 1 (bit 1), and Service (bit 0).
- **What remains unknown:** No schematic, PCB photo survey, or logic-analyzer capture of the Coyote board has been reviewed here. Whether any cabinet switch (notably **Test** or **Tilt**), coin meter, coin lockout, or physical DIP bank sits outside PBUS (e.g. on SlowBus slots `0..3`, CLIO `ADBIO`, or XBUS) is tracked in [U-6232](../../unknowns/U-6232-alg3do-coyote-wiring.md) and [U-6233](../../unknowns/U-6233-alg3do-cabinet-dips.md).

---

## 3. Light gun (`0x4D`), trackball (`0x49`), and arcade pod (`0xC0`) protocols

All 3DO arcade controls ride on **MADAM's PBUS DMA channel 8** (`0x0330_0570..=0x0330_057F`, enabled via `MCTL` bit 15 `PLAYXEN`, completing on `CLIO INT1` bit 0 `INT1_PLYINT`).

**O, V (`crates/top-machine-tdo/src/pbus.rs:390-550`).** Per field during vertical blanking, MADAM emits an 8-scanline high `Load` framing pulse (~500 µs; `LOAD_CLOCKS = 12_500` on the 25 MHz B-clock grid) followed by MSB-first serial shifting at 8 bits/scanline (~8 µs/bit; `BIT_CLOCKS = 200`, 4 scan lines per 32-bit word). Beat 0 returns a leading 32-bit sludge word (`0xFFFF_FFFF` baseline); concatenated device packets follow from byte `+4`, padded with `0xFF` end-of-chain pull-ups. Outgoing 32-bit words shift MSB-first so the last bits sit latched in Pod 1 when the next `Load` fires.

### 3.1 Light gun packet (`0x4D` — 5 bytes in, 8 bits out)

**V, P, M, T (`crates/top-machine-tdo/src/pbus.rs:195-202,596-656`; `crates/top-tdo/src/pbus_chain/gun.rs:1-131`).**

```text
Byte 0: 0x4D (device ID)
Byte 1: [ 7:Trigger | 6:Service* | 5:Coin* | 4:Start* | 3:Holster/Option* | 2:0 | 1:0 | 0:Counter[19] ]
Byte 2: [ 7:0 = Counter[18:11] ]
Byte 3: [ 7:0 = Counter[10:3]  ]
Byte 4: [ 7:5 = Counter[2:0]   | 4:0 = LinePulseCount (0..31; 0 = off-screen / no hit) ]
Out 8b: [ 7:LED1 | 6:LED2 | 5:0 = unused ]
```

*Byte 1 bits `6:3` are documented as Service, Coin, Start, and Holster on ALG arcade cabinets, with bit 3 serving as Option/Calibration on the retail `GameGun` (**P, M**, `pbus.rs:616-619`). Exact bit-to-switch confirmation across every ALG cabinet revision is tracked in [U-6236](../../unknowns/U-6236-alg3do-lightgun-order-protocol.md).*

**Autonomous scan-time counter (vs Mega Drive `U-0014`).** Unlike Mega Drive light guns (`U-0014`), which pulse `TH` -> VDP `/HL` to latch the console's own H/V counters, MADAM and CLIO have **no `/HL` counter-latch pin and no optical external interrupt**. Instead, the gun houses an internal **~20 MHz 20-bit timer** reset each field by the PBUS `PBCLK` `VBlank` framing pulse. When the CRT scan beam crosses the photodiode, the gun captures the elapsed 20-bit count and increments the 5-bit `LinePulseCount` (`0..31`) over successive illuminated scan lines.

SDK conversion constants (**V**, `pbus.rs:607-615`):

| Standard | Width | `XSCANTIME` | `YSCANTIME` | `TIMEOFFSET` | Implied rate |
|---|---:|---:|---:|---:|---:|
| NTSC | 320 px | `1030` | `12707` | `-12835` | ~20.0 MHz |
| PAL | 388 px | `1051` | `12796` | `-58995` | ~20.0 MHz |

Forward synthesis: `counter = (y * YSCANTIME + (x * XSCANTIME * 10) / WIDTH) / 10 - TIMEOFFSET`, masked to 20 bits (`0x000F_FFFF`).

**Trigger, offscreen reload, holster, and reference divergences:**

- **On-screen hit:** Games flash the screen (e.g. ramping CLUT bright blue/white) across multiple fields after a trigger pull. Opera emits `LinePulseCount = 0x1F` (31); MAME emits `line_trigger = 1` (clearing outside `5970..308716`).
- **Off-screen reload vs arcade holster:** `LinePulseCount == 0` signals no CRT hit. Opera forces `counter = 0, hit_count = 0, trigger = 1` for retail reload (because some titles inspect `counter == 0` as well as `LinePulseCount == 0`), while emitting `counter = 12835, hit_count = 0` for arcade holster (**P**, `pbus.rs:624-631`). Exact arcade hardware behavior is tracked in [U-6237](../../unknowns/U-6237-alg3do-lightgun-holster-reload.md).
- **2-player arcade ordering quirk:** For 2-player ALG arcade shooters (*Crime Patrol*, *Mad Dog II*, *Shootout at Old Tucson*), MAME emits **Player 2 before Player 1** on PBUS; Opera's `pbus.txt:154-156` notes a corresponding single-gun-registers-as-Player-2 quirk (**M, P**, `pbus.rs:637-642`; [U-6236](../../unknowns/U-6236-alg3do-lightgun-order-protocol.md)).
- **Existing retail baseline:** TopEmu already has a passing hash-pinned retail *Mad Dog McCree* lightgun gate (`TOP_3DO_MADDOG_DISC`, `crates/top-machine-tdo/src/gameplay_tests.rs:330-369`), confirming the core `0x4D` packet and beam-gated latch path.

### 3.2 *Orbatak* arcade button pod (`0xC0`) and dual trackballs (`0x49`)

**V, P, M, T (`crates/top-machine-tdo/src/pbus.rs:175-189,564-567,578-595,684-691`).** *Orbatak* does **not** use light guns. It chains one super-extended arcade button pod (`0xC0`, 3 bytes in / 8 bits out) and two mouse-protocol trackballs (`0x49`, 4 bytes in / 2 bits out each) for 11 incoming payload bytes:

```text
Super-Extended Arcade Button Pod (0xC0, 3 bytes in, 8 bits out):
  Byte 0: 0xC0 (standard pad bits zeroed on Orbatak)
  Byte 1: 0x00
  Byte 2: [ 7:0 | 6:0 | 5:Coin1 | 4:Coin2 | 3:0 | 2:Start2 | 1:Start1 | 0:Service ]

Trackball (0x49, 4 bytes in, 2 bits out; Y precedes X in wire stream!):
  Byte 0: 0x49
  Byte 1: [ 7:L | 6:M | 5:R | 4:Shift | 3:0 = Y_delta[9:6] ]
  Byte 2: [ 7:2 = Y_delta[5:0]        | 1:0 = X_delta[9:8] ]
  Byte 3: [ 7:0 = X_delta[7:0]                             ]
```

Signed 10-bit deltas (`-512..+511`) clamp on `Load` and reset the accumulator. Note that Opera appends `0xC0` last while MAME places `0xC0` first, and MAME remarks that retail mouse axis polarity may be inverted relative to *Orbatak*'s trackballs (**M**, `pbus.rs:590-593`; `U-1073` and [U-6238](../../unknowns/U-6238-alg3do-orbatak-controls.md)).

---

## 4. BIOS, firmware, and NVRAM differences

**M, W.** MAME's `3do.cpp` defines the `alg3do` BIOS machine set with member **`saot_rom2.bin`** (distributed in some frontend setups as `3do_arcade_saot.bin`). Secondary hash databases report:

| Member | Reported size | CRC32 | SHA-1 | Confidence / note |
|---|---:|---|---|---|
| `saot_rom2.bin` / `3do_arcade_saot.bin` | 524,288 B (512 KiB / `0x80000`) | `b832da9a` | `520d3d1b5897800af47f92efd2444a26b7a7dead` | **W** (`single-source`, secondary); confirm against pinned MAME revision and real dump ([U-6231](../../unknowns/U-6231-alg3do-bios-rom-map.md)) |

Key deltas vs retail 3DO firmware:

1. **Size mismatch against `top-tdo::config::ROM_LEN`:** Retail 3DO `ROM1` images are 1,048,576 bytes (1 MiB, `crates/top-tdo/src/config.rs:18`). A 512 KiB arcade image cannot be loaded verbatim into a fixed 1 MiB slot without an explicit hardware-backed mapping rule (mirrored twice across `0x0300_0000..=0x030F_FFFF`, upper-half erased, or loaded alongside a 1 MiB `ROM1` in `ROM2`).
2. **RSA disc signature check & boot flow:** Secondary sources report `saot_rom2.bin` boots unencrypted arcade CD-ROM media without the consumer retail RSA check (**W**; exact ROM1 vs ROM2 boot vector and whether `alg3do` keeps a stock FZ-1 `ROM1` are unresolved in [U-6231](../../unknowns/U-6231-alg3do-bios-rom-map.md)).
3. **Cabinet NVRAM:** Physical hardware matches the retail 32 KiB SlowBus SRAM (`0x0314_0000..=0x0317_FFFF`, 1 byte per 32-bit word on `D7:0`, `LinkedMemDisk` v2). Unlike a retail console (`TdoNvramProfiles` keyed by `TdoProfile`), arcade cabinets must persist **cabinet-scoped** SRAM storing operator settings, coin/pricing/bookkeeping, high scores, and light-gun calibration under [ADR-0070](../../adr/0070-save-media.md). Fresh-power-on defaults remain [U-6243](../../unknowns/U-6243-alg3do-nvram-defaults.md).

---

## 5. Optical disc media and title classification

It is critical to separate **native ALG 3DO CD-ROM arcade cabinets** from **Amiga 500 + LaserDisc arcade originals** that were ported to home 3DO (and in some cases discussed alongside ALG 3DO conversion kits):

| Title | Year | Primary Arcade Hardware | 3DO Arcade Status | Input Device |
|---|---:|---|---|---|
| *Shootout at Old Tucson* (`sht3do`) | 1994 | **ALG 3DO CD-ROM** (limited run; Coyote board) | **Confirmed** MAME `3do.cpp` / `alg3do` disc target (**M, W**); rare home 3DO prototype also exists | Dual light gun (`0x4D`) |
| *Orbatak* (`orbatak`) | 1994/95 | **ALG 3DO CD-ROM** (rare/prototype) | **Confirmed** MAME `3do.cpp` / `alg3do` target (**M, W**); unreleased on home 3DO | Dual trackball (`0x49`) + arcade pod (`0xC0`) |
| *Mad Dog McCree* | 1990 | Amiga 500 + Sony LaserDisc (MAME `alg.cpp`) | Home 3DO retail port confirmed (`TOP_3DO_MADDOG_DISC`); ALG 3DO arcade kit/disc pairing **unverified** ([U-6242](../../unknowns/U-6242-alg3do-title-manifest.md)) | Light gun (`0x4D`) |
| *Crime Patrol* | 1993 | Amiga 500 + Sony LaserDisc (MAME `alg.cpp`) | Home 3DO retail port; referenced for 2P arcade gun order (**P, M**, `pbus.rs:638`); exact arcade SKU **unverified** ([U-6242](../../unknowns/U-6242-alg3do-title-manifest.md)) | Light gun (`0x4D`) |
| *Crime Patrol 2: Drug Wars* | 1994 | Amiga 500 + Sony LaserDisc (MAME `alg.cpp`) | Home 3DO retail port; ALG 3DO arcade kit/disc pairing **unverified** ([U-6242](../../unknowns/U-6242-alg3do-title-manifest.md)) | Light gun (`0x4D`) |
| *The Last Bounty Hunter* | 1994 | Amiga 500 + Sony LaserDisc (MAME `alg.cpp`) | Home 3DO retail port; ALG 3DO arcade kit/disc pairing **unverified** ([U-6242](../../unknowns/U-6242-alg3do-title-manifest.md)) | Light gun (`0x4D`) |

**Disc image format.** Arcade preservation sets distribute ALG 3DO optical discs as **CD-ROM CHD v5** images (e.g. `shootout at old tucson.chd`), not cartridges or raw ROM dumps (**W**). Under [ADR-0075 §3](../../adr/0075-arcade-family.md#3-media-contract), CHDs are opened read-only and searched under `<set>/<name>.chd`, `<parent>/<name>.chd`, and `<name>.chd`. Exact disc SHA-1s, TOC layouts, and verification of any *Mad Dog II* / *Space Pirates* / *Who Shot Johnny Rock?* 3DO arcade conversion discs are tracked in [U-6242](../../unknowns/U-6242-alg3do-title-manifest.md).

---

## 6. Boundary vs Konami M2

**Konami M2** (*Tobe! Polystars* 1997, *Battle Tryst* 1998, *Heat of Eleven '98*, *Evil Night*, *Total Vice*) is a **separate next-generation arcade system** based on The 3DO Company's cancelled **M2** console architecture, **not** Opera:

| Property | ALG 3DO Arcade (this study) | Konami M2 (out of scope) |
|---|---|---|
| CPU | Single ARM60 (ARMv3, 12.5 MHz) | Dual **PowerPC 602** |
| Chipset | MADAM + CLIO / DSPP | M2 BDA / CDE 3D ASICs |
| Memory / Media | 2 MiB DRAM + 1 MiB VRAM, 2× CD-ROM | Completely different architecture & memory map |
| TopEmu reuse | Reuses `top-arm` (`armv3`), `top-madam`, `top-clio`, `top-dspp`, `top-tdo` | Zero Opera silicon reuse; requires its own research study and family/chip crates |

Do not register Konami M2 boards under the `alg3do` driver or `top-tdo`.

---

## 7. Known unknowns

Board- and cabinet-specific questions are reserved in **`U-6230..U-6249`** (`arcade` tag in [RANGES.md](../../unknowns/RANGES.md)). Shared Opera core unknowns remain in `U-1000..U-1079` (notably `U-1070`, `U-1072`, `U-1073`, and `U-1074`).

- [U-6230](../../unknowns/U-6230-alg3do-board-revisions.md) — PCB revisions, ASIC markings, and clock tolerances.
- [U-6231](../../unknowns/U-6231-alg3do-bios-rom-map.md) — `saot_rom2.bin` (512 KiB) address decode, ROM1/ROM2 split, and RSA omission.
- [U-6232](../../unknowns/U-6232-alg3do-coyote-wiring.md) — Coyote board schematic, JAMMA pinout, and non-PBUS switch wiring.
- [U-6233](../../unknowns/U-6233-alg3do-cabinet-dips.md) — Physical DIP switches vs NVRAM menu settings and test-mode entry.
- [U-6236](../../unknowns/U-6236-alg3do-lightgun-order-protocol.md) — 2-player P2-before-P1 PBUS order and `0x4D` button bit assignments.
- [U-6237](../../unknowns/U-6237-alg3do-lightgun-holster-reload.md) — Arcade holster/off-screen counter report and CRT monitor flash timing.
- [U-6238](../../unknowns/U-6238-alg3do-orbatak-controls.md) — *Orbatak* `0xC0` pod ordering, trackball polarity, and outgoing bits.
- [U-6242](../../unknowns/U-6242-alg3do-title-manifest.md) — Confirmed 3DO-native vs LaserDisc-origin conversion-kit manifest, CHD hashes, and drive timing.
- [U-6243](../../unknowns/U-6243-alg3do-nvram-defaults.md) — Factory 32 KiB SlowBus SRAM contents and arcade file schema.
- [U-6244](../../unknowns/U-6244-alg3do-audio-video-routing.md) — Cabinet RGB sync buffering, audio amplifier routing, and PBUS output bits.

Spares reserved for implementation: `U-6234..U-6235`, `U-6239..U-6241`, `U-6245..U-6249`.

---

## 8. References

1. **TopEmu repository** (audited base `2e19e69f4`):
   - `crates/top-machine-tdo/src/board.rs:1-46,200-310,800-898` — Opera memory map, `MSYSBits`, SlowBus, and pinned 3DO bibliography.
   - `crates/top-machine-tdo/src/pbus.rs:1-250,390-550,560-800,800-924` — PBUS DMA timing, `0x4D` GameGun / ALG gun, `0x49` mouse/*Orbatak* trackball, `0xC0` arcade pod, 32 KiB `LinkedMem` NVRAM, and divergence table.
   - `crates/top-tdo/src/pbus_chain/gun.rs:1-131` and `crates/top-tdo/src/pbus_chain/devices.rs:1-283` — Current `GameGun`, `Mouse`, and `ArcadePod` implementation.
   - `crates/top-tdo/src/config.rs:1-180` — `ROM_LEN` (1 MiB) and retail `TdoProfile` table.
   - `crates/top-tdo/src/audio.rs:1-60` — 44.1 kHz → 48 kHz (`147/160`) FIR resampler.
   - `crates/top-machine-tdo/src/drive.rs:1-80`, `crates/top-machine-tdo/src/drive_impl.rs:1-60`, `crates/top-machine-tdo/src/xbus.rs:1-80` — MEI CR-560B XBUS CD-ROM stack.
   - `crates/top-machine-tdo/src/gameplay_tests.rs:330-369` — Hash-pinned retail *Mad Dog McCree* lightgun gate (`TOP_3DO_MADDOG_DISC`).
   - `docs/unknowns/U-1072-tdo-lightgun-timer-and-optics.md`, `docs/unknowns/U-1073-tdo-flightstick-mouse-arcade-edges.md`, `docs/unknowns/U-0014-md-light-gun-latch-timing.md`.
2. **Official period 3DO documentation** (cited via `board.rs` and `pbus.rs`):
   - Panasonic *3DO Interactive Multiplayer FZ-1 Technical Guide* (CPD9310013G0, 1992–1993) and FZ-1 schematics (`CN540`, `CN900`, `CN901`).
   - The 3DO Company, *Opera Hardware Specification* (1993-08-18 / 1993-11-16) and *Opera Hardware Addresses* (1993-10-20 / 1993-11-16).
   - GEC Plessey, *ARM60 Datasheet*, issue 0.81.
3. **Portfolio OS vendor source** (`trapexit/portfolio_os` at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`; cited via `pbus.rs`):
   - `src/app/oper/ControlPort.c`, `src/input/EventBroker.c`, `src/input/LightGunRom.c`, `src/examples/EventBroker/LightGun/lightgun.c`, `src/input/MouseDriver.c`, `src/app/oper/ramdevice.c`.
4. **Reference emulators**:
   - Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`; `libopera/opera_pbus.c`, `libopera/pbus.txt`).
   - MAME `src/mame/misc/3do.cpp` (`043dda967f580d5d926124c2f866b9e5ce46f663` cited in TopEmu; `alg3do`, `orbatak`, `sht3do`, and `saot_rom2.bin` metadata also corroborated on MAME `master` via web search).
5. **Secondary arcade preservation sources (`W`, `single-source`)**:
   - Dragon's Lair Project — ALG generation history, transition from Amiga/LaserDisc/TAOS to modified Panasonic 3DO + Coyote board + heavy-duty CD-ROM spindle motor.
   - Archive3DO — Coyote board input/gun translation notes (non-interchangeability with retail 3DO controllers/guns).
   - Spawn.link / Libretro/RetroBat documentation — `3do_arcade_saot.bin` / `saot_rom2.bin` reported 512 KiB size and checksum metadata (unverified against real hardware dump).
   - Wikipedia / 3DO World — *Orbatak*, *Shootout at Old Tucson*, and Konami M2 PowerPC 602 platform overview.
