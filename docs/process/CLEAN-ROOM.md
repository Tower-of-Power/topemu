# Knowledge policy: learn from everyone, copy from no one

Tower of Power's code is written by us. Other emulators, FPGA cores and
documents are **evidence about hardware behaviour**, not a code source.

## The rule (owner, restated 2026-12-23)

We do not care where the information comes from. We do not copy and paste it,
and we do not use other people's code. We learn, and we write it our way.

- **Any source may be read to learn how the hardware behaves**: manuals,
  die-shot analyses, test ROMs, other emulators' source, FPGA HDL, forum
  threads, period or leaked vendor source, firmware disassembly, our own
  reverse engineering. What matters is that the system works and is accurate.
- **Whoever reads may implement.** There is no separation between a reader and
  an implementer, and reading a reference never disqualifies anyone from
  writing a component.
- **The one hard line: no copied code.** Never copy, paste or transliterate
  someone else's code into this repository, an issue or a pull request: no
  source text, no line-by-line translation into Rust, no comments, no
  identifiers that exist only in their code, no tables of their making. Tables
  that are hardware facts (values measured from silicon, a ROM's documented
  contents described by hash) are facts, and are cited.

## From research to code

1. **Research → spec.** Read the references and write a **behaviour spec**. For
   new hardware documentation, use the device's source comments as described
   below. A spec describes what the hardware does — registers, timings, edge
   cases, ordering — in prose, tables and pseudo-code, in our own words. Every
   claim carries a citation and a confidence level (below).
2. **Spec → code.** Write the code from that understanding and the tests, in
   our own structure. Closing the reference before writing is the simple way to
   keep the code ours; when the spec turns out to be insufficient, go back and
   read more, then update the spec.

The spec exists for accuracy and for the next reader, not as a legal barrier:
it records what we believe the hardware does and why.

## Writing hardware documentation

Start the device crate's main source file with a rustdoc module header
(`//!`), following the [Sega PSG pilot](../../crates/top-psg/src/lib.rs).
Use the following section order.

1. A title line with the chip name and part numbers.
2. **Used in** with systems and board revisions.
3. **Overview** with chip function, clock source and divider, and outputs.
4. **Register / port map** with a compact ASCII table of reads, writes and bit fields.
5. **Behaviour and quirks** with numbered notes, numbered citations such
   as `[3][5]`, and the evidence's confidence level when it is not official.
6. **Known unknowns** with one line per `U-NNNN` entry.
7. **References** with numbered titles, authors or publishers, URLs and
   pinned commits where applicable.

Put details specific to a function, type or constant in its `///` comment,
using the same citation numbers. Escape the opening bracket of numeric
citations in Rust comments (for example `\[3]\[5]`) so rustdoc displays
them as text. Put board routing and mixing evidence in the corresponding
audio source file. Git records research and review provenance.
Existing standalone specs can still use the [Markdown template](../specs/TEMPLATE.md).

## What a spec may and may not contain

- ✅ Behaviour, timings, register maps, state machines, truth tables,
  constants that are hardware facts (clock dividers, cycle counts, table values
  measured from silicon).
- ✅ Citations: `ref: <emulator>@<commit>:<path>:<lines>` / manual + page /
  test ROM + result / forum URL.
- ✅ Divergences: "ares does X, BlastEm does Y, the manual says Z".
- ❌ Pasted source code, or pseudo-code that is a line-by-line transliteration
  of someone's implementation.
- ❌ Copied comments or identifiers that only exist in one emulator's code.

## Existing emulators are the baseline (owner, 2026-12-09)

Decades of emulator work are the starting point, not something to rediscover.
When manuals are silent or incomplete:

- If accurate emulators agree, the spec adopts that behaviour as the
  contract (`consensus`) and implementation proceeds.
- If they differ, the spec adopts the **reference emulator** for that system
  (table below) as the contract (`single-source (<name>)`). It records the
  divergence and implementation proceeds.
- An `unknowns/` entry records only what no reference settles, or a choice
  that a hardware test should confirm later. It never blocks implementation
  when an emulator already models the behaviour.

Reference emulators (owner, 2026-12-09; Neo Geo CD row added by the orchestrator under the owner's delegation, 2026-12-11; Neo Geo Pocket and NES / Famicom / Famicom Disk System rows added the same way, 2026-12-17; Atari 2600 row added the same way, 2026-12-17; Neo Geo AES / MVS cartridge row added the same way, 2026-12-17; Game Boy row added the same way, 2026-12-17; 3DO row added the same way, 2026-12-20, #423; Atari Lynx row added the same way, 2026-12-20, #375; SNES / Super Famicom row added the same way, 2026-12-20, #677; Atari Jaguar row added the same way, 2026-12-21, #528; Atari 5200 and 7800 rows added the same way, 2026-12-21, #441 and #538; Game Boy Advance row added the same way, 2026-12-21, #459; ColecoVision row added the same way, 2026-12-24, #2818; FM Towns Marty row proposed 2026-12-24, #3207; WonderSwan row added the same way, 2026-12-24, #2963; Amiga CD32 row added the same way, 2026-12-24, #2979; Apple Pippin row added the same way, 2026-12-24, #2825):

| Scope | Reference | Then compare with |
|---|---|---|
| Mega Drive / Genesis | BlastEm | Genesis Plus GX, Exodus, ares |
| 32X | ares | PicoDrive, Ymir (SH-2), Genesis Plus GX fork |
| Mega CD / Sega CD | Genesis Plus GX | ares, BlastEm, MAME |
| 8-bit: SMS, GG, SG-1000, SC-3000 | Cega (https://gitlab.com/jgemu/cega) | Genesis Plus GX, MAME, Emulicious (black box) |
| Neo Geo CD / CDZ (and the shared Neo Geo chips: LSPC2, YM2610) | Geolith (https://github.com/libretro/geolith-libretro) | neocd_libretro, MAME (`neocd`/`neocdz`), FBNeo |
| Neo Geo Pocket / Pocket Color (TLCS-900/H, K1GE/K2GE, T6W28) | ares (https://github.com/ares-emulator/ares) | Mednafen (`ngp`), MAME (`ngp`/`ngpc`), RACE |
| NES / Famicom / Famicom Disk System | [Mesen2](https://github.com/SourMesen/Mesen2) ([`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2)) | puNES, Nestopia UE, ares, MAME |
| SNES / Super Famicom | [Mesen2](https://github.com/SourMesen/Mesen2) ([`20ba206cef5ba207c21203176d02cb9f43dda9fb`](https://github.com/SourMesen/Mesen2/commit/20ba206cef5ba207c21203176d02cb9f43dda9fb)) | ares, bsnes v115, MAME, and snes9x (its compatibility tweaks are excluded from the contract) |
| Atari 2600 (6507, TIA, RIOT and cartridge schemes) | Stella (https://github.com/stella-emu/stella) | Gopher2600, MAME (`a2600`). CPU vectors: SingleStepTests `6502` (NMOS, decimal mode). Supercharger with its real BIOS and tape signal: MAME and hardware documentation, because Stella loads Supercharger images at a high level. |
| Atari 5200 (SALLY, ANTIC, GTIA, POKEY and cartridge boards) | [Altirra 4.40](https://virtualdub.org/altirra.html) | Atari800, MAME (`a5200`). Documentation: [Altirra Hardware Reference Manual, 2026-01-02](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf). CPU vectors: SingleStepTests `6502`, shared with Atari 2600 and NES. |
| Atari 8-bit computers (400/800, XL, XE and XEGS) | [Altirra 4.40 source release](https://virtualdub.org/downloads/Altirra-4.40-src.7z) | [Atari800](https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936), [MAME](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726). Documentation: [Altirra Hardware Reference Manual, 2026-01-02](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf). |
| Atari 7800 (SALLY, MARIA and cartridge boards) | [A7800 v5.2](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2) | MAME (`a7800`), ProSystem, js7800. A7800 is a fork of MAME's Atari 7800 driver, so their agreement alone does not count as independent consensus. Stella remains the reference for Atari 2600 mode. |
| Neo Geo AES / MVS cartridge (cartridge board, protection, encryption, MVS-only parts) | MAME ([`7713cf7196a5f412c206117ce2c0d01320e5379f`](https://github.com/mamedev/mame/commit/7713cf7196a5f412c206117ce2c0d01320e5379f): `src/mame/snk/neogeo.cpp`, `neopcb.cpp`, the `neogeo` software list). Shared Neo Geo chips (68000, Z80, LSPC2, YM2610) follow the Neo Geo CD row: Geolith ([`b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43`](https://github.com/libretro/geolith-libretro/commit/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43)). | FBNeo as the third voice ([`c6e0c6995e71524e90757740645c857257cefd44`](https://github.com/finalburnneo/FBNeo/commit/c6e0c6995e71524e90757740645c857257cefd44)), with named revisions. Runnable oracle: MAME-for-ai ([`38d342ae00aeed50494d00697b8ca14d56c7bdc1`](https://github.com/paulomanrique/mame-for-ai/commit/38d342ae00aeed50494d00697b8ca14d56c7bdc1)). The MAME build it runs, its command line and the machine options are fixed per trace by ORACLE0 (M-NG plan, phase 0). Geolith runs only `.neo` files we export, so it confirms reproduction and never decryption. |
| Game Boy / Game Boy Color (SM83, DMG/CGB PPU and APU, cartridges). Super Game Boy is a later phase. | [SameBoy](https://github.com/LIJI32/SameBoy) | Gambatte, mGBA, Mesen2, ares. CPU vectors: SingleStepTests `sm83`. Super Game Boy: Mesen2 and ares (LLE with the SNES side). BGB and Emulicious count only as public feature documentation for the debugger, never as behaviour authority. |
| 3DO Interactive Multiplayer (ARM60, MADAM, CLIO/DSPP, XBUS/CD, PBUS) | [Opera libretro](https://github.com/libretro/opera-libretro) ([`ad9d717a44076282f059830ddf52f716bbd844d2`](https://github.com/libretro/opera-libretro/commit/ad9d717a44076282f059830ddf52f716bbd844d2)); the pinned revision exposes no per-game hack switches. Where Opera simplifies CEL engine or DSPP timing, period vendor documentation and hardware measurements take precedence and Opera serves as a comparison (M-3DO decision D1). | MAME `3do` ([`043dda967f580d5d926124c2f866b9e5ce46f663`](https://github.com/mamedev/mame/commit/043dda967f580d5d926124c2f866b9e5ce46f663), [`src/mame/misc/3do.cpp`](https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc/3do.cpp)), FreeDO/4DO, and Phoenix (closed-source, black-box behaviour oracle only). |
| Atari Lynx I / II (65SC02, Mikey, Suzy, ComLynx UART, cartridges and EEPROM) | [Gearlynx](https://github.com/drhelius/Gearlynx) ([`29d44b8045c45575d1b587188a3d3d2b8dc56ea9`](https://github.com/drhelius/Gearlynx/commit/29d44b8045c45575d1b587188a3d3d2b8dc56ea9)), with its accurate sprite-engine FSM (`LegacySpriteRendering=false`) and explicit Lynx I / Lynx II model selection. Because Gearlynx's author also wrote [`lynx-tests`](https://github.com/drhelius/lynx-tests) ([`a920f01164d37edff94939993fbc0551e5b7000b`](https://github.com/drhelius/lynx-tests/commit/a920f01164d37edff94939993fbc0551e5b7000b)), disputed claims need independent corroboration (see below). Headless automation oracle: [LYNX-ORACLE.md](../tools/LYNX-ORACLE.md). | [Felix](https://github.com/laoo/Felix) ([`f5a9cda3d056ac5484fc0a3600dae4d574c62dc9`](https://github.com/laoo/Felix/commit/f5a9cda3d056ac5484fc0a3600dae4d574c62dc9), Windows-only; useful second voice on bus-cycle and Suzy coroutine timing, disqualified as primary due to pinned-revision audio/timer/display-flip defects), [Holani](https://github.com/LLeny/holani) ([`7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338`](https://github.com/LLeny/holani/commit/7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338), Rust — comparison reference with a high transliteration risk (see below), and lacks Lynx I/II model separation). Legacy comparison only: Mednafen `lynx` (1.32.1, Handy-derived) and MAME `lynx` ([`043dda967f580d5d926124c2f866b9e5ce46f663`](https://github.com/mamedev/mame/commit/043dda967f580d5d926124c2f866b9e5ce46f663)). CPU vectors: SingleStepTests `65x02` (`wdc65c02`, accounting for Lynx I omitting Rockwell bit instructions). |
| PC Engine / TurboGrafx-16 / SuperGrafx / CD-ROM² / LD-ROM² (HuC6280, HuC6270, HuC6260, HuC6202, MSM5205) | [Mesen2](https://github.com/SourMesen/Mesen2) ([`20ba206cef5ba207c21203176d02cb9f43dda9fb`](https://github.com/SourMesen/Mesen2/commit/20ba206cef5ba207c21203176d02cb9f43dda9fb)) | Mednafen (`pce`, never `pce_fast`), Geargrafx, ares, MAME. Mednafen `pce` is the named secondary for CD behaviour that the Mesen oracle cannot exercise. |
| Atari Jaguar / Jaguar CD (68000, Tom, Jerry, Butch, cartridges, Memory Track) | [Virtual Jaguar libretro](https://github.com/libretro/virtualjaguar-libretro) v3.16.0 ([`128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`](https://github.com/libretro/virtualjaguar-libretro/commit/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)), GPL-3.0, with the settings below. Bus arbitration and timing come first from Atari's period technical documentation, because no reference models them completely. | MAME `jaguar` ([`492ba87b59b1c76884736f05c209c36cf4d59270`](https://github.com/mamedev/mame/commit/492ba87b59b1c76884736f05c209c36cf4d59270), `src/mame/atari/jaguar.cpp`), then BigPEmu as a black box only (closed source: captures, never code). |
| NEC PC-FX (V810, 2× HuC6270, HuC6272 KING, HuC6271 Rainbow, HuC6261, HuC6230 SoundBox) | [Mednafen](https://mednafen.github.io/) `pcfx`, release 1.32.1 (source archive SHA-256 `de7eb94ab66212ae7758376524368a8ab208234b33796625ca630547dbc83832`), with the settings [below](#nec-pc-fx-reference-settings-and-sources) | [PCFXemu](https://github.com/gameblabla/pcfxemu) ([`46e09734a9204c0bee09736bc54c68ba358abf55`](https://github.com/gameblabla/pcfxemu/commit/46e09734a9204c0bee09736bc54c68ba358abf55)) for behaviour it changed, and for the PC-FXGA. It derives from Mednafen, so agreement between the two is one voice. MAME `pcfx` only for specific points. |
| Nintendo Virtual Boy (NVC / V810, VIP, VSU, timer, game pad and link ports) | [Mednafen](https://mednafen.github.io/) `vb`, release 1.32.1 (the PC-FX archive above), read for what the hardware documentation leaves open | Guy Perfect, *Virtual Boy Sacred Tech Scroll*, which wins wherever it states a rule; MAME (`vboy`) |
| Game Boy Advance (ARM7TDMI, PPU, sound, DMA, timers, SIO, cartridge saves and GPIO, e-Reader) | [NanoBoyAdvance](https://github.com/nba-emu/NanoBoyAdvance) ([`55b5cf0ae3d929582ac5bfd486558173502b8354`](https://github.com/nba-emu/NanoBoyAdvance/commit/55b5cf0ae3d929582ac5bfd486558173502b8354)). Primary documentation: [GBATEK](https://problemkaputt.de/gbatek.htm) (no$gba 3.06 text, snapshot SHA-256 `d22096bb7a35d5ada5f345c9d8e38d011d6e39d7e9292b76d09509579865ac4d`). | Runnable differential oracle: [Mesen2](https://github.com/SourMesen/Mesen2) ([`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2)) through [Mesen-for-ai](https://github.com/paulomanrique/mesen-for-ai) ([`3856ee25a00e7afb98b70514f73dd87ccc32a603`](https://github.com/paulomanrique/mesen-for-ai/commit/3856ee25a00e7afb98b70514f73dd87ccc32a603)). Also compare [mGBA](https://github.com/mgba-emu/mgba) ([`c63a312f61a6e48ba3d10b63aa6e9344f0f7801c`](https://github.com/mgba-emu/mgba/commit/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c)), [ares](https://github.com/ares-emulator/ares) ([`99a40a48677075c4b6b120ef69c656fe48fbed98`](https://github.com/ares-emulator/ares/commit/99a40a48677075c4b6b120ef69c656fe48fbed98)), [SkyEmu](https://github.com/skylersaleh/SkyEmu) ([`c40cef7797143a37ae57dc771cd32899e02191f9`](https://github.com/skylersaleh/SkyEmu/commit/c40cef7797143a37ae57dc771cd32899e02191f9)) and MAME ([`043dda967f580d5d926124c2f866b9e5ce46f663`](https://github.com/mamedev/mame/commit/043dda967f580d5d926124c2f866b9e5ce46f663), `src/mame/nintendo/gba.cpp`). The NanoBoyAdvance organisation also publishes the [`hw-test`](https://github.com/nba-emu/hw-test) ROMs, so agreement between the two alone is one voice, not `consensus`. |
| ColecoVision (board, controllers, cartridge boards, Super Game Module) | [Gearcoleco](https://github.com/drhelius/Gearcoleco) ([`b67899a61853a2c2eae04223e24b966ae075c5b4`](https://github.com/drhelius/Gearcoleco/commit/b67899a61853a2c2eae04223e24b966ae075c5b4)). The video, sound and processor chips keep their existing specifications. | [JollyCV](https://gitlab.com/jgemu/jollycv) (`2f2d856909144d54cd7e6d558d84949d7c4e1ab9`), openMSX ([`4a718ba53c9014aa5b44ae56af87945dca98829f`](https://github.com/openMSX/openMSX/commit/4a718ba53c9014aa5b44ae56af87945dca98829f)) and MAME `coleco` ([`43299ee947b34307404b8c726a19cefd1357d1ad`](https://github.com/mamedev/mame/commit/43299ee947b34307404b8c726a19cefd1357d1ad), `src/mame/coleco/coleco.cpp`). MAME is the reference for the spinner one-shot: the others raise the interrupt when software reads the port, which is not how the board works. |
| Magnavox Odyssey² / Philips Videopac G7000, C52, G7400 / Brazilian Philips Odyssey (MCS-48, 8244/8245, The Voice, chess module, cartridge boards) | MAME ([`43299ee947b34307404b8c726a19cefd1357d1ad`](https://github.com/mamedev/mame/commit/43299ee947b34307404b8c726a19cefd1357d1ad): `src/mame/philips/odyssey2.cpp`, `src/devices/video/i8244.cpp`, `src/devices/cpu/mcs48/`, `src/devices/bus/odyssey2/`). Processor behaviour comes first from the Intel MCS-48 manual. | O2Hawk, part of [BizHawk](https://github.com/TASEmulators/BizHawk) ([`b477505714cbfb0656f2022e3c904c007dbe2ab1`](https://github.com/TASEmulators/BizHawk/commit/b477505714cbfb0656f2022e3c904c007dbe2ab1), `src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2`). |
| FM Towns Marty (386SX, console gate arrays, sprites, YM3438, RF5C68, CD and floppy) | [Geartowns](https://github.com/drhelius/Geartowns) ([`c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`](https://github.com/drhelius/Geartowns/commit/c2fcd462ea2c471ac5675fb8b00b38a5607a2acc)), with the settings [below](#fm-towns-marty-reference-settings-and-sources). Where [fmtowns-tests](https://github.com/drhelius/fmtowns-tests) ([`248c37a0385aa92ca4736249ea8e3d1bfe500ee0`](https://github.com/drhelius/fmtowns-tests/commit/248c37a0385aa92ca4736249ea8e3d1bfe500ee0)) has an expected range, that range is the contract. | [Tsugaru](https://github.com/captainys/TOWNSEMU) ([`778cfd689891dbc055a0403b5ea31cc10bae3410`](https://github.com/captainys/TOWNSEMU/commit/778cfd689891dbc055a0403b5ea31cc10bae3410)), MAME `fmtmarty` ([`938df4c2bfd607a4632619e2fa91a1e5145cda25`](https://github.com/mamedev/mame/commit/938df4c2bfd607a4632619e2fa91a1e5145cda25)) and the [Marty_MiSTer](https://github.com/MiSTer-devel/Marty_MiSTer) core ([`06075787a98427c88db447717e09fb4b066de097`](https://github.com/MiSTer-devel/Marty_MiSTer/commit/06075787a98427c88db447717e09fb4b066de097)). |
| Nintendo 64 and 64DD (VR4300, RCP signal and display processors, PIF, joybus, cartridges) | [ares](https://github.com/ares-emulator/ares) ([`99a40a48677075c4b6b120ef69c656fe48fbed98`](https://github.com/ares-emulator/ares/commit/99a40a48677075c4b6b120ef69c656fe48fbed98), ISC) for the whole system, and [Angrylion RDP Plus](https://github.com/ata4/angrylion-rdp-plus) ([`9c8b9ed3e7d7f00dff8bc872ccdd3fba1a3673fc`](https://github.com/ata4/angrylion-rdp-plus/commit/9c8b9ed3e7d7f00dff8bc872ccdd3fba1a3673fc), MAME License, non-commercial) for display-processor pixels and video filters. Console results outrank both: [n64-systemtest](https://github.com/lemmy-64/n64-systemtest) ([`196f5421173220eb2f63a7a99c64795dc0ea0698`](https://github.com/lemmy-64/n64-systemtest/commit/196f5421173220eb2f63a7a99c64795dc0ea0698), MIT) and [n64_pi_dma_test](https://github.com/rasky/n64_pi_dma_test) ([`fea460b063f6f3069c67ff8c6c200455f2224db0`](https://github.com/rasky/n64_pi_dma_test/commit/fea460b063f6f3069c67ff8c6c200455f2224db0)). | CEN64 and MAME `n64`. Documentation: the [N64brew wiki](https://n64brew.dev/wiki/Main_Page) and NEC's VR4300 user's manual (U10504E). |
| Sony PlayStation (R3000A, GTE, GPU, SPU, MDEC, CD-ROM controller, controller and serial ports) | Mednafen `psx`, read in [Beetle PSX](https://github.com/libretro/beetle-psx-libretro) ([`afb665d0b73fe47baac70106baf85802ac0f57a2`](https://github.com/libretro/beetle-psx-libretro/commit/afb665d0b73fe47baac70106baf85802ac0f57a2)) with the software renderer at 1x and no enhancements. Documentation comes first where it states a rule: [psx-spx](https://psx-spx.consoledev.net/). | PCSX-Redux, ares, MAME (`psx`), DuckStation |
| WonderSwan / WonderSwan Color / SwanCrystal (V30MZ, system chip, cartridge boards) | [Mesen2](https://github.com/SourMesen/Mesen2) ([`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2), `Core/WS`). Published counts and hardware measurements in the WSdev wiki come first; the reference decides where they are silent. | ares, the MiSTer WonderSwan core. Mednafen `wswan` only for specific points: it has no prefetch model. |
| Fairchild Channel F family (F8: 3850, 3851, 3853; console board, controllers and cartridge boards) | MAME ([`43299ee947b34307404b8c726a19cefd1357d1ad`](https://github.com/mamedev/mame/commit/43299ee947b34307404b8c726a19cefd1357d1ad): `src/mame/fairchild/`, `src/devices/cpu/f8/`, `src/devices/machine/f3853`, the `channelf` software list). Where the manufacturer's manuals or the console schematic state a behaviour, they win. | BizHawk's ChannelFHawk ([`b477505714cbfb0656f2022e3c904c007dbe2ab1`](https://github.com/TASEmulators/BizHawk/commit/b477505714cbfb0656f2022e3c904c007dbe2ab1)), FreeChaF ([`76c7a84f1f7e80f3e6f2bba96fe100cb24e99124`](https://github.com/libretro/FreeChaF/commit/76c7a84f1f7e80f3e6f2bba96fe100cb24e99124)), the latter without its high-level firmware and fast screen clear |
| Amiga CD32 (68EC020, Alice, Lisa, Paula, 8520, Akiko, CD drive) | [WinUAE](https://github.com/tonioni/WinUAE) ([`07491870b61a20a4b6febf977dacbc2bec25437e`](https://github.com/tonioni/WinUAE/commit/07491870b61a20a4b6febf977dacbc2bec25437e)) with its cycle-exact CD32 preset. For what the older chipsets also have: [vAmiga](https://github.com/dirkwhoffmann/vAmiga) ([`6691bdd8687f3762bad7cab25feca662964dfb01`](https://github.com/dirkwhoffmann/vAmiga/commit/6691bdd8687f3762bad7cab25feca662964dfb01)). The [table per component](../research/cd32/references.md) says which binds what. | Minimig-AGA for MiSTer, MAME (`cd32`). FS-UAE and Amiberry share WinUAE's core and do not count as another voice. |
| Apple Pippin (PowerPC 603 board: host bridge, I/O controller with DMA, video, SCSI, Cuda, audio, flash) | MAME ([`43299ee947b34307404b8c726a19cefd1357d1ad`](https://github.com/mamedev/mame/commit/43299ee947b34307404b8c726a19cefd1357d1ad): `src/mame/apple/pippin.cpp` and the Apple chips it uses, the `pippin` software list). For the processor, Motorola's manuals come first. The driver credits the DingusPPC team, so agreement between the two is one source. | [DingusPPC](https://github.com/dingusdev/dingusppc) ([`82aa59be4a51fd1c891925433d8afe2f6477fb49`](https://github.com/dingusdev/dingusppc/commit/82aa59be4a51fd1c891925433d8afe2f6477fb49)), also for what MAME leaves out: register names, bank sizes, 603 estimate instructions. [ClassicMac](https://github.com/amcchord/ClassicMac) ([`980eb68d488446e0c9ca05b80b48367bf3e62626`](https://github.com/amcchord/ClassicMac/commit/980eb68d488446e0c9ca05b80b48367bf3e62626), folder `pippin/`), largely derived from DingusPPC, for the vertical-blank interrupt and the controllers. QEMU `target/ppc` for the processor only. The Linux (`19ccdec18fd3`) and NetBSD (`4133890626cf`) drivers of the interrupt controller, for latched events (U-5026) |
| Cross-system composition (the "tower": MD + CD + 32X together) | ares | the per-system references above |

The per-system reference decides behaviour inside one system. ares decides how
the systems connect. A spec then lists where the reference differs from the
others and what our own research should check.

Afterwards, our own research looks for defects and missing behaviour in
that baseline: hardware measurements, test ROMs, owner reports. Code is
still ours: the rule above, no pasted or transliterated code, still applies.

### 3DO reference settings and sources

The [pinned Opera option definitions](https://github.com/libretro/opera-libretro/blob/ad9d717a44076282f059830ddf52f716bbd844d2/libretro_core_options.c)
no longer expose per-game hack switches. The
[historical option definitions](https://github.com/libretro/opera-libretro/blob/899ef5ea8b2c4c2265c65709ab7461d3257bef5e/libretro_core_options.c#L315-L384)
list the following switches, all off by default.

- `opera_hack_timing_1` adjusted timing for Crash 'n Burn.
- `opera_hack_timing_3` adjusted timing for DinoPark Tycoon.
- `opera_hack_timing_5` adjusted timing for Microcosm.
- `opera_hack_timing_6` adjusted timing for Alone in the Dark.
- `opera_hack_graphics_step_y` adjusted vertical CEL stepping for Samurai Shodown.

Keep these switches off on revisions that expose them. Record the revision,
hack settings, and accuracy-relevant core options in each reference trace
(using a fixed `opera_random_seed` rather than the time-based `random` default,
and confirming stock settings for CPU overclock, `opera_cel_speed`,
`opera_cd_speed`, `opera_swi_hle`, `opera_madam_matrix_engine`, and video/CLUT
options). Behaviour seen only with a hack or non-stock override enabled never
becomes part of the contract.

3dodev.com collects the period [Panasonic FZ-1 Technical Guide](https://3dodev.com/documentation/manuals_and_schematics),
[ARM60 datasheets](https://3dodev.com/documentation/hardware/opera/arm),
[3DO SDK documentation](https://3dodev.com/documentation/development/opera/pf25/welcome)
and [patents](https://3dodev.com/documentation/patents), along with
[Opera hardware pages](https://3dodev.com/documentation/hardware).
Period source code follows the [original vendor source rule](#original-vendor-source-owner-2026-12-11).
We learn from it and nothing from it is copied. Use `3do` as the knowledge
desk platform tag.

### Atari Lynx reference settings and sources

Gearlynx ([`29d44b8045c45575d1b587188a3d3d2b8dc56ea9`](https://github.com/drhelius/Gearlynx/commit/29d44b8045c45575d1b587188a3d3d2b8dc56ea9))
is the behavioural reference across both Atari Lynx I and Lynx II because it is
the only qualified candidate that separates the two hardware models (Rockwell
bit instructions on the CPU, `MAPCTL` bit-7 readback inversion, `MIKEYHREV`,
and Lynx I mono versus Lynx II stereo attenuation) and backs its CPU page-mode,
display DMA, `PBKUP`, and Suzy timing rules with published 100 MHz
logic-analyzer captures (`tests/logic-analyzer/*.dsl` and `*.vcd` in the pinned
repository).

Keep stock accuracy settings for every reference inspection and oracle capture:

- `LegacySpriteRendering=false` (never derive timing or behaviour from the
  optional bulk sprite renderer).
- `ConsoleType=1` (Lynx I) or `ConsoleType=2` (Lynx II), recorded explicitly
  per trace rather than relying on `Auto`.
- `RunAhead=0` and `SoftPatching=false`, with an owner-supplied stock 512-byte
  boot ROM (`lynxboot.img`, SHA-1 `e4ed47fae31693e016b081c6bda48da5b70d7ccb` or
  its byte-`$1F9` alternate dump `de60f2263851bbe10e5801ef8f6c357a4bc077e6`,
  normalized CRC32 `0D973C9D`).

Single-author corroboration rule: because Gearlynx's author also maintains
`drhelius/lynx-tests`, agreement between Gearlynx and `lynx-tests` alone does
not qualify as `consensus`. Record claims backed by published hardware captures
or real-console run logs as `hw-measured`, claims corroborated by an
independent emulator (Felix or Holani) as `consensus`, and Gearlynx-only rules
without independent capture confirmation as `single-source (Gearlynx)` (with a
known unknown when hardware confirmation is still wanted).

Holani is written in Rust, so the risk of transliterating it without noticing
is higher than with a C or C++ reference: read it as a comparison voice, close
it, and write our own structure. See
[docs/tools/LYNX-ORACLE.md](../tools/LYNX-ORACLE.md) for the pinned oracle
build and run recipe.

### SNES / Super Famicom reference settings and sources

Pin the emulator builds and record the options for every comparison. Use
deterministic RAM power-on settings (zero-filled RAM where configurable),
record the console region (NTSC or PAL), controller configuration and initial
save data, and disable overclocking, cheats and run-ahead.

Record emulator agreement as `consensus` and cite hardware measurements
separately. When the emulators diverge, follow the pinned Mesen2 build and
record the discrepancy as `single-source (Mesen2)`. Exclude
snes9x's compatibility tweaks from the contract.

The Nintendo source folder in the owner's corpus and the Catapult XBAND source
follow the [original vendor source rule](#original-vendor-source-owner-2026-12-11).
Keep vendor material out of project artifacts. Use `snes` as the
knowledge desk platform tag.

### WonderSwan reference settings

Take comparison runs with a boot ROM image when one is available and record
its hash; without one the reference starts from the state it assumes the boot
ROM leaves. Record the model, start with zero-filled RAM and a blank EEPROM,
turn off the frame blending, the panel icons and the colour adjustment, set
every channel volume to 100, and record whether the output is speaker or
headphones, because the two mixes differ.

### NEC PC-FX reference settings and sources

Take reference traces from Mednafen 1.32.1 with every value below recorded in
the trace. Several stock defaults must be changed.

- `pcfx.cpu_emulation=accurate`. The default is `auto`, which falls
  back to the fast mode for discs outside its database.
- `pcfx.cdspeed=2`, the speed of the real drive.
- `pcfx.nospritelimit=0`, `pcfx.rainbow.chromaip=0` and
  `pcfx.high_dotclock_width=1024`.
- `pcfx.adpcm.emulate_buggy_codec=0` and
  `pcfx.adpcm.suppress_channel_reset_clicks=0`. The second is a hack that is
  **on by default**.
- `pcfx.disable_bram=0`, `pcfx.fxscsi=0`, and both multitap settings at `0`
  (the multitap was never released).

Behaviour seen only with a hack or enhancement setting never becomes part of
the contract. Because the second voice shares the primary's lineage, record a
claim supported only by Mednafen and PCFXemu as `single-source (Mednafen)`, not
as `consensus`. Independent support has to come from NEC manuals, homebrew
documentation with hardware measurements, or an implementation with a separate
origin.

Firmware is identified by hash and is never part of the repository:

| Image | Size | SHA-1 |
|---|---|---|
| PC-FX console BIOS v1.00 | 1 MiB | `1a77fd83e337f906aecab27a1604db064cf10074` |
| PC-FX console BIOS v1.01 | 1 MiB | `8b662f7548078be52a871565e19511ccca28c5c8` |
| PC-FXGA debugger/IPL BIOS (required for the card board) | 1 MiB | `a9372202a5db302064c994fcda9b24d29bb1b41c` |
| `fx-scsi.rom` (role identified by the board specification) | 512 KiB | `65482a23ac5c10a6095aee1db5824cca54ead6e5` |

Use `pcfx` as the knowledge desk platform tag.

### Atari Jaguar reference settings and sources

Take reference traces from [Virtual Jaguar libretro v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
with these options, whose names and defaults come from its
[option definitions](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/libretro_core_options.h#L133-L884).
Some stock defaults have to be changed, so record every value with the trace.

Options that must stay off or at their stock value:

- `virtualjaguar_usefastblitter=disabled` (the accurate blitter).
- `virtualjaguar_risc_idle_skip=disabled` (**on by default**) and
  `virtualjaguar_blit_memo=disabled`.
- `virtualjaguar_m68k_clock_scale=1x` and `virtualjaguar_risc_clock_scale=1x`.
- `virtualjaguar_pertitle_defaults=disabled` (**on by default**),
  `virtualjaguar_enhancement_hooks=disabled`,
  `virtualjaguar_enhancement_profile=performance` (**`auto` by default**),
  `virtualjaguar_true_color=disabled`, `virtualjaguar_internal_resolution=1x`,
  `virtualjaguar_widescreen=disabled` and `virtualjaguar_texture_replace=disabled`.
- `virtualjaguar_frameskip=disabled`, `virtualjaguar_hw_hazards=disabled` and
  `virtualjaguar_cd_read_speed=2x`.

Options that select the real boot path instead of the high-level one:

- `virtualjaguar_bios=enabled` (**HLE by default**) with
  `virtualjaguar_bios_type=k` or `m`, recorded per trace.
- `virtualjaguar_cd_boot_mode=bios` (**HLE by default**) with
  `virtualjaguar_cd_bios_type=retail`, or `dev` when the trace says so.

Options that describe the emulated hardware. Set each one explicitly, never to
`auto`, and record it per trace:

- `virtualjaguar_pal` (NTSC by default).
- `virtualjaguar_jgd=disabled` and `virtualjaguar_jgd_sd=disabled` unless the
  trace is about the GameDrive (**`auto` and enabled by default**).
- `virtualjaguar_memory_track` (**enabled by default**).
- `virtualjaguar_p1_device` and `virtualjaguar_p2_device` (**`auto` by default**).

`virtualjaguar_dram_timing`, `virtualjaguar_gpu_pipeline_timing` and
`virtualjaguar_blitter_timing` are off by default, and the author describes them
as experimental. Behaviour comparisons keep them off. A timing comparison may
turn them on when the trace records it, but their numbers are one voice, never
the contract on their own.

Cite Atari's period technical documentation by title and revision, and record
where each copy came from. Period source code follows the
[original vendor source rule](#original-vendor-source-owner-2026-12-11). Use
`jaguar` as the knowledge desk platform tag.

### FM Towns Marty reference settings and sources

Take reference traces from the pinned Geartowns revision with these options,
and record every value with the trace. Three stock defaults have to be changed,
because `auto` lets a game database choose the machine.

- `geartowns_model=marty` (**`auto` by default**).
- `geartowns_cpu_clock=16` (**`auto` by default**).
- `geartowns_main_ram=2` (**`auto` by default**).
- `geartowns_cdrom_speed=1x`, the speed of the console's drive, and
  `geartowns_cdrom_fast_forward=Disabled`.
- `geartowns_floppy_multidrive=Disabled` and `geartowns_save_disk=Disabled`.
- `geartowns_up_down_allowed=Disabled`, and every volume at `100`.

Geartowns and fmtowns-tests have the same author, so their agreement is one
voice. A range that the author measured on a console is evidence from hardware.
Behaviour that only the emulator shows is `single-source (Geartowns)`. The
memory map of the MiSTer core cites MAME and Tsugaru, so its agreement with
them on the map is not independent support either.

The [research note](../research/marty/README.md#11-firmware) lists the firmware
by SHA-1. Record the hashes used with each trace. Firmware is never part of the
repository. Use `marty` as the knowledge desk platform tag.

## Original vendor source (owner, 2026-12-11)

Original source from the era — for example the Catapult XBAND source that has
circulated publicly for years — is evidence like any other reference: we learn
from it and never use it. It follows the rule at the top of this page, with
these notes:

- Anyone working on the component may read it, and may then implement the
  component. The spec cites it as
  `ref: <archive name> <path inside the archive>` with confidence
  `official (vendor source)` for what the vendor's own code does; whether the
  hardware behaves that way still follows the normal levels.
- Nothing from it enters the repository, issues or pull requests:
  no source text, comments, identifiers, file excerpts, tables, binaries or
  data files (ROMs, patches, resources). Specs describe behaviour in our own
  words, like every other spec.
- Data the vendor shipped to users (for example XBAND game patches) is user
  content: the emulator may load it from the user's own files at run time,
  never bundled.

## Third-party data in the repository (owner delegation, 2026-12-17)

First applied to the Neo Geo cartridge catalogue (plan decision D5). Emulator
projects publish more than code: software lists, ROM definition tables and DATs
carry hashes, sizes and names. That data is evidence about *media*, not code.
This section states what of it we may redistribute. It does not relax the
pipeline above: no driver code, comment or identifier is ever copied.

The catalogue has two layers:

1. **Inventory per source.** Hashes, regions and offsets, generated by a tool
   from the MAME `neogeo` software list, the MAME arcade ROM definitions and the
   FBNeo DATs, each at a pinned revision recorded in the output.
2. **TopEmu-reviewed recipes.** Load operations, parent and BIOS dependencies,
   board and mapper choice, and protection transforms. We write them, in our
   own words, from the specs, with provenance. They are our work.

### May be committed

Only facts about the media, in our own schema, with `source` and the pinned
revision on every row:

- set name, parent name, BIOS-parent name, title, year and manufacturer;
- per member: file name, size in bytes, CRC32 and SHA-1, region name, offset
  inside the region, and a flag for bad dump or no dump;
- the load operation (continue, reload, fill, interleave, word swap), written
  with TopEmu's own operation names rather than the source's macro names;
- layer-2 recipes (wholly ours).

Source basis. The MAME software list is licensed CC0-1.0. The MAME arcade ROM
tables live in BSD-3-Clause driver files; we extract the facts above and never
the file text, so no driver expression is redistributed. Rows still carry the
source and revision as attribution.

### Never committed (generate locally instead)

| Input or field | Why | What happens instead |
|---|---|---|
| FBNeo DATs and any bulk list derived from them | FBNeo is under a non-commercial licence, so a bulk copy cannot be redistributed under ours | The catalogue tool reads the user's own FBNeo DAT at run time, on the user's machine. Entries present only there are marked `fbneo-only`. A single hash may still appear in a spec as cited evidence. |
| Verbatim source files: XML, DAT or driver text, comments, identifiers, macro names, class or machine-config names | Expression, not fact | Not stored. The tool parses them in memory or in the user's scratch folder. |
| The source's emulation-status flags, compatibility notes and DIP or input definitions | Opinions or driver design, not media facts | We decide support per line ourselves (plan D13). DIP and input facts come from the S-NG-MVS spec. |
| Board and protection assignments taken from a driver | Driver logic | Written as layer-2 recipes from the specs, with citations. |
| ROM, BIOS and cartridge region bytes, in any form, including decrypted or transformed regions | Copyrighted media | Refer to media by hash. Oracle runs record per-region hashes only. |
| Any field a later review finds is not redistributable | Safety valve | Remove it from the committed inventory and add a local generation step. The recipe and the schema do not change. |

### Rules for the tool and the output

- The generator is ours and deterministic: same inputs, same output bytes. It
  records every source revision it read.
- A committed inventory file is reviewed like code. A change in a pinned
  revision is a reviewed change with the diff of facts it causes.
- Hashes in issues, pull requests and the games repository are fine; media are
  not. See [AGENTS.md](../../AGENTS.md).
- When a source has no stated licence for a field, treat the field as local-only
  until a review records a decision here.

## Confidence levels

| level | meaning |
|---|---|
| `hw-measured` | measured on real hardware (test ROM result, logic-analyser capture, die analysis) with a source |
| `official` | stated in Sega/Hitachi/Yamaha/Sanyo/Ricoh documentation |
| `consensus` | ≥ 2 independent, accuracy-focused implementations agree and nothing contradicts them |
| `single-source` | one implementation or one forum post; treat as a lead |
| `unknown` | nobody knows yet → also add to `docs/unknowns/` |

A test ROM's built-in expectations are `hw-measured` only when a run log on
named hardware is published (or archived by us) for those exact values.
Otherwise they are the author's claim: `single-source` (orchestrator rule,
2026-11-30, applied first to mcd-verificator).

When a die-derived model (fx68k, Nuked-*) and an emulator-generated vector
set disagree, the core follows the die-derived model by default, the
affected vectors become per-corpus exception entries naming the divergence,
and an unknown tracks silicon confirmation (orchestrator rule, 2026-11-30,
applied first to 68000 address-error frames).

Code may implement `single-source` behaviour, but the test that covers it is
tagged as such, so we know which green tests are only "agrees with X".

## Similarity scan

`tools/similarity_scan.py` compares this repository with the references of the
baseline table and reports the places that are suspiciously close. It is a
safety net behind the no-copied-code rule, not a replacement for it: a clean
scan does not prove that a component was written in our own words.

**What it compares.** The code pass compares functions after removing comments,
names, types and literal values, across C, C++ and Rust. The table pass looks
for runs of 16 or more equal numbers. Tables are listed apart from code because
hardware-defined values (a sine ROM, ADPCM steps, cycle counts) match by nature.
The module documentation of the tool lists what it cannot see.

**When it runs.** Before every release, and on demand when the architecture
guardian asks for it, for example after a new family lands. It does not run per
pull request.

**How it runs.** Someone checks out the references named in
`tools/similarity_references.toml`, at their pinned revisions, in a directory
outside the repository. The tool never downloads anything, and reference sources
never enter the repository.

```sh
python3 tools/similarity_scan.py --references <directory>
```

Exit status 0 means nothing to review, 1 means there are matches to review, and
2 means the scan did not run as asked, for example because a checkout is missing
or at another revision. Status 2 is never a pass. When a row of the baseline
table changes, change the manifest in the same pull request.

**Who may read what.** The report holds only paths, line ranges, scores, the kind
of match and an id, so anyone may read it. Anyone may also open the reference at
a reported range to judge the match, the author of the component included. The
verdict is written in our own words and never quotes the reference in an issue
or in a pull request.

**What happens to a match.**

- *Not a copy* (hardware-defined values, or a shape that the hardware forces):
  add an entry to `tools/similarity_allow.toml` with the printed id and the
  reason. For a table, the reason names the hardware source of the values. The
  id changes when our side changes, so an edited region is reviewed again.
- *Confirmed copy*: it blocks the release. File an issue that gives our path and
  lines, the reference and the score, without any source text. Remove the code,
  and have an agent that has read neither the reference nor the removed code
  write it again from the spec. If the spec carries the copied expression, fix
  the spec first. A confirmed copy never goes into the allow file.
- *Undecided*: treat it as confirmed.

## Licences of references

Reading is fine for every reference. Licences of references are informational
only: we use their knowledge, never their code, and every line is rewritten by
us (owner, 2026-11-29).

## Where knowledge goes

Record specs, divergence notes and hardware measurements in this repository.
Keep ROMs, BIOS files, disc images, extracted assets and dumps out of the project.
