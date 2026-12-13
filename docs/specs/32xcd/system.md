<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — 32X CD system composition

- System — `32xcd`, Mega Drive + Mega CD + 32X, prior discussion
- Status — draft, 2026-12-12
- Research — Codex, stage one under [CLEAN-ROOM](../../process/CLEAN-ROOM.md)
- Implementation — separate agent. No emulator code or firmware is included.

**Main** is the MD 68000, **Sub** the CD 68000. Master and slave are the
two SH-2s. Mode 2 means CD boot, Mode 1 means cartridge boot with CD
attached. These names are independent of CD sector format.

## 1. Scope and evidence

[MD bus](../md/bus.md) owns base decoding, arbitration and residue.
[32X system](../../../crates/top-core/src/x32/mod.rs) owns the adapter, SH apertures, DREQ and
interrupts. [CD gate array](../../../crates/top-core/src/mcd/gate.rs) §§1–9, [CD boot](../../../crates/top-core/src/mcd/mod.rs)
§§1–5 and [Mode 1](../../../crates/top-core/src/mcd/mod.rs) own CD banking, grants and
local resets. This spec resolves which board sees a cycle, which firmware
runs, which reset reaches which board, and when shared effects and output
become visible. It narrows [U-0058](../../unknowns/U-0058-x32cd-combined-interaction-regional-boot.md).

Per M6 D1–D9, ares decides
composition and 32X behaviour. Genesis Plus GX decides CD device behaviour.
The reference behaviour below is testable even where physical results are
open. D2 deliberately retains CD line slices in Play. Policy and proposed
tests are project decisions. Evidence applies to the whole paragraph or row.
Each emulator observation is **single-source** for that emulator unless
explicitly marked **consensus**. D and S are **single-source** reports,
including when D summarizes S. No new console measurements. Provenance
includes the published boot listing in the 32XDK manual edition and
firmware analysis notes. No binary firmware was inspected here.

| Key | Pinned source and path prefix |
|---|---|
| A | ref: archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558, `ares/md/`. A/ starts at repository root |
| G | ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0, `core/` |
| P | ref: notaz/picodrive@91a378c503e3ae7fa1966b19b55b18f234b98f60, `pico/` |
| M | ref: mamedev/mame@55479d2b9976f4116860f10cd951eeeda89597f9, `src/mame/sega/` |
| D | ref: archived project notes@7928a1d1da4e0d0620e85539629aee9c7418306f, `knowledge/platforms/`. D/ starts at repository root |
| S | ref: full-throttle-32xcd@dd5d4ec4b034ffabec8f87f24a7717c39f0ff913, `docs/design/s1-boot-design.md`, firmware analysis and homebrew observations, single-source |
| R | Sega 32X Hardware Manual MAR-32-R4-072294, printed pages. The additional master ROM listing in the 32XDK edition is treated separately below |
| H, B, F | Sega Mega-CD Hardware Manual v1.0, BIOS Manual v2.00 and Disc Format Specifications v2.00 respectively, printed pages |
| TB | Sega 32X Technical Bulletins [#13](https://drive.google.com/file/d/1z8JABipS0ibNQlEle68WB0sg6emqkavF/view) and [#33](https://drive.google.com/file/d/1QCZoLXwDU6gc0bS8I5OptI2UOu_ceLux/view), each p. 1, [catalogue](https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html#32x-documentation) |

## 2. Main bus and boot select

Resolve boot select **before** trying a vector, linear ROM, bank, Word RAM
or DMA shortcut. In A, bootability selects the low quadrant. A configured
32X supplies the adapter even with no child image. SH CART senses the
child image separately. The two supported combinations are below. A
non-bootable backup cartridge requires separate evidence (§8). A
`bus/inline.hpp:1–32,66–94`, `cartridge/cartridge.cpp:14–37,78–90`,
`cartridge/board/mega-32x.cpp:5–16`, `m32x/io-internal.cpp:4–22`.

| Address / signal | Pure disc, empty adapter | Mode 1, bootable 32X cartridge | Evidence |
|---|---|---|---|
| SH `$20004000` | CART=1 | CART=0 | R pp. 17–18, 28 **official**. A `m32x/sh7604.cpp:170–200`, `m32x/io-internal.cpp:4–22`, P `32x/32x.c:127–131`. Word bit 8 = even byte bit 0. Odd byte contains no CART. ADEN is word bit 9 |
| `$000000–$3FFFFF` | CD base **B=0**, including reset and H-INT, for every ADEN/RV combination | Cartridge-side rules below, including reset vectors at cold boot | H pp. 5–8 **official** for B. A `bus/inline.hpp:3–23,67–85`, P `32x/memory.c:2383–2409` for leaving CD low |
| `$400000–$7FFFFF` | Cartridge side with no storage. Reads preserve incoming bus data, writes discarded | CD base **B=`$400000`** regardless of ADEN/RV | A `bus/inline.hpp:15–23,77–85`, `cartridge/board/board.hpp:12–17`, `cartridge/board/mega-32x.cpp:22–50`. G `cd_hw/scd.c:1589–1660` agrees on B |
| B+`$000000–$01FFFF` / B+`$020000–$03FFFF` | BIOS / granted 128 KiB PRG bank at `$020000` | BIOS at `$400000` / PRG bank at `$420000` | Repeat pair every `$40000` to B+`$1FFFFF`. A `mcd/bus-external.cpp:1–15,51–61`, H pp. 5–8, 56–58 **official** for primary windows |
| B+`$200000–$3FFFFF` | Word RAM at `$200000` | Word RAM at `$600000` | Repeat every `$40000`. In 2M require Main ownership. In 1M the lower half is linear, upper half cell-mapped on Main's bank. A `mcd/bus-external.cpp:17–46,63–87`, H pp. 16–19 **official** for cell mapping |
| `$A10001`, `$A12000–$A120FF` | Disk attached, gate array | Same, even if tray empty | Version bit 5 clear. Gate mirror period `$40` in A. A `cpu/io.cpp:5–15`, `mcd/io-external.cpp:1–22,68–73` |
| `$A130EC–$A130EF`, `$A15100`, `$A15106` | MARS, adapter control, DREQ control | Same | ID readable before enable. ADEN bit 0 and RES bit 1 in control low byte, FM bit 15. RV bit 0 in DREQ control. R pp. 15, 21–23 **official**, A `m32x/io-external.cpp:1–41,176–224` |

This table describes external selects after any MD boot overlay. For CD-first
boot keep [CD boot §3](../../../crates/top-core/src/mcd/mod.rs) TMSS bypass. A has a separate
TMSS read override ahead of the low select when configured, even for CD
(A `cpu/cpu.cpp:107–123`, `bus/inline.hpp:3–12`). Preserve the normal
MD, Z80, VDP and work RAM targets elsewhere. In the I/O range A offers
the access to cartridge/adapter, CD, then MD in order
(A `bus/inline.hpp:34–63,96–123`, `cartridge/board/mega-32x.cpp:52–62`).

### Adapter and the two H-INT vectors

| ADEN | RV | Mode 1 low page `$00–$FF` | Mode 1 `$100–$3FFFFF` | `$880000–$8FFFFF` / `$900000–$9FFFFF` |
|---|---|---|---|---|
| 0 | either | Child | Child | No response |
| 1 | 0 | 32X vector ROM with writable H-INT | No response | First 512 KiB / selected 1 MiB bank |
| 1 | 1 | Same 32X overlay | Native child | No response |

A `cartridge/board/mega-32x.cpp:22–50`, `m32x/bus-external.cpp:1–41,65–71`,
`m32x/io-external.cpp:201–212`, R pp. 15–16, 22–23, 75 **official** for
the windows. The fixed high window reads, the banked window also forwards
writes. Bank bits 1–0 at `$A15104` select the MiB. On pure disc neither
high window supplies data even when enabled. RV never redirects either
window to CD. An external SH ROM read waits while RV=1 (A
`m32x/bus-internal.cpp:12–22`). P deliberately keeps native ROM mapped
(`32x/memory.c:2383–2409`). Keep the existing CPU/DMA distinction at
native RV holes in [32X system](../../../crates/top-core/src/x32/map.rs).

- **CD vector.** B+`$70/$72` follows the CD aperture and its mirrors.
  Only `$A12006` programs the low word. In pure disc, writing `$70` or
  `$72` cannot program a hidden 32X vector. In Mode 1 the CD copy at
  `$400070` cannot redirect the Main autovector at `$70`. A returns
  `$FFFF` high and initializes low to `$FFFF`. G at this pin writes
  **both** words to ones on hard reset. Tower's existing CD policy uses
  the BIOS high word and diagnoses a distinguishing synthetic ROM in
  strict mode. Keep that device distinction separate from responder
  selection. H p. 58 **official** for latch, A `mcd/bus-external.cpp:1–9,51–62`,
  `mcd/io-external.cpp:32–35,127–130`, `mcd/mcd.cpp:207–217`, G
  `cd_hw/scd.c:1801–1807`, [CD boot §2](../../../crates/top-core/src/mcd/mod.rs).
  Physical high word and byte writes **unknown**, [U-0222](../../unknowns/U-0222-mcd-hint-vector-bytes-and-high-word.md).
- **32X vector.** Only a selected, enabled cartridge low page directs
  `$70–$73` to the adapter's independent four writable bytes. Disable
  exposes the cartridge again. A `m32x/bus-external.cpp:1–8,33–42`,
  `cartridge/board/mega-32x.cpp:22–50`. M installs absolute CD handlers
  at `$70`, `$020000` and `$200000` in its CD device, insufficient evidence
  for a relocated Mode 1 map (M `megacd.cpp:1709–1750`).
- **Both modes.** ADEN enables draw RAM at `$840000–$85FFFF` and its
  zero-suppressing overwrite alias at `$860000–$87FFFF`. Main needs
  FM=0 and an available draw page. System/COMM/PWM occupy defined
  offsets in `$A15100–$A1517F`, VDP `$A15180–$A1518B`, palette
  `$A15200–$A153FF`. A gates external memory on ADEN but does not apply
  a blanket ADEN check to I/O. Preserve device-specific FM and busy
  checks. R pp. 15–16, 21–27, 36–45 **official** for locations, A
  `m32x/bus-external.cpp:1–15,44–63`, `m32x/io-external.cpp:1–170,271–383`.
  Pre-enable response **unknown**, [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md).

### Other MD initiators

**Z80.** The bank selects a 32 KiB Main page for `$8000–$FFFF`. Preserve
the low 15 bits, byte parity and originating master. Thus bank `$40`
reaches Word RAM on pure disc and native cartridge space in Mode 1,
where bank `$C0` reaches Word RAM. A passes external and `$A1xxxx`
accesses through the same map, seeding external reads with zero versus
Main's prefetch. R pp. 73, 76 and Sega MAR-41-R8 items 15, 22
(**official**) warn about lockup on adapter writes and transient bank
accesses. A's forwarded write is no proof of safety (A `apu/bus.cpp:1–76`,
`cpu/bus.cpp:1–15`). See [U-0206](../../unknowns/U-0206-x32-z80-writes-adapter-windows.md).

**MD VDP source DMA.** Each external source word takes the same live
select with both lanes. In Mode 1 RV=1 exposes native cartridge data,
including at `$200000` if backed. On pure disc that address remains CD.
Only admitted Word RAM DMA reads get A's one-read lag, returning the
previous latch then capturing the current word. G instead skips the
first destination and shortens the transfer in the selected Word RAM
quadrant. Neither is a reason to delay a Main load. A `vdp/dma.cpp:1–18`,
`bus/bus.hpp:13`, `mcd/bus-external.cpp:17–46`, G `vdp_ctrl.c:885–899`.
First word and end state **unknown**, [U-0021](../../unknowns/U-0021-mcd-gate-array-wordram-asic-timing.md).
Combined pin-level priority **unknown**, [U-0800](../../unknowns/U-0800-32xcd-selects.md).

## 3. Reset fan-out

Use the **A button action** for the composed reference. Keep an actual
VRES request and software reset writes distinct in traces. Neither a
software reset of Sub nor an adapter RES write means a second button
press. A `system/system.cpp:67–72,179–195`, `mcd/io-external.cpp:72–110`,
`m32x/io-external.cpp:176–191`.

| Event | MD | CD | 32X | Evidence |
|---|---|---|---|---|
| Cold power | Initialize bus, Main, Z80, FM, VDP and PSG. Main fetches SP/PC at 0/4 through §2 | Sub held, PRG bank 0, Main owns 2M Word RAM, vector latch all ones, communication cleared, devices initialized. G's Main control/memory words are 2/1. A starts halted with run and request bits both zero | Clear SDRAM, draw/display RAM, palette, COMM, DREQ and PWM. Both SHs start from own ROMs. A defaults ADEN=0, RES=1, REN=1, RV=FM=0 | A `system/system.cpp:179–195`, `cpu/cpu.cpp:30–38,107–123`, `vdp/vdp.cpp:124–149`, `mcd/mcd.cpp:207–233`, `mcd/mcd.hpp:82–98`, `mcd/io-external.cpp:5–21`, `m32x/m32x.hpp:215–246`, `m32x/m32x.cpp:46–66`, `m32x/sh7604.cpp:16–18,117–130`. G `cd_hw/scd.c:1789–1856`. H pp. 55–57 **official** for ownership |
| Front reset in A | Restart Main, bus, Z80 and FM, reset bank. Retain work/Z80 RAM and skip MD VDP/PSG initialization | Restart Sub into halt, reset I/O, counters, LEDs, communication, CDC, timer, graphics, PCM and drive. Clear CDC and PCM RAM. Keep PRG, Word RAM, BRAM and CD H-INT. The top-level IRQ group is cleared as a whole only on cold power | Repower both SHs and reset their IRQ state. Clear adapter state and memories as above except the saved 32X H-INT vector. No VRES assertion found on this path | A `system/system.cpp:67–72,179–195`, `bus/bus.cpp:16–18`, `cpu/cpu.cpp:107–124`, `apu/apu.cpp:82–99`, `mcd/mcd.cpp:207–239`, `mcd/cdc.cpp:388–396`, `mcd/pcm.cpp:122–126`, `mcd/cdd.cpp:714–727`, `m32x/m32x.cpp:46–66`, `m32x/vdp.cpp:13–30`, `m32x/pwm.cpp:70–90`, `m32x/sh7604.cpp:117–137` |
| Button as documented / VRES | Main restarts | G resets CD only at cold power, so standalone CD retains running state | Both SHs receive level 14, vector 71. Each clears its own request at `$20004014`. Software can take a hot path with ADEN/RES still set | R pp. 29, 71, 83–87 and TB #33 **official**. P `32x/32x.c:241–249` posts VRES. A `m32x/sh7604.cpp:19–30`, `m32x/io-internal.cpp:207–211` also clears on acceptance. G `genesis.c:276–289` |
| Adapter RES, `$A15101` bit 1 | Main continues. Same write updates ADEN | No CD reset | Zero restarts and holds both SHs, resets SH IRQ state. One permits execution. A does not clear board SDRAM, FIFO, COMM or PWM here. ADEN alone changes decode | R p. 21 **official**. A `m32x/io-external.cpp:176–191`, `m32x/sh7604.cpp:16–18,132–137` |
| Main SRES, `$A12001` bit 0 | Main continues | Zero holds Sub and requests its bus. On release Sub starts through PRG vectors 0/4, subject to SBRQ bit 1. SBRQ alone halts without re-vectoring. G pulses CPU reset on release, A queues reset on assertion | No adapter reset or DREQ flush | H pp. 7–8, 56 **official**, G `mem68k.c:710–750,1043–1075`, A `mcd/io-external.cpp:100–109`, `mcd/mcd.cpp:120–122,148–155,228–233` |
| Sub RES0, low lane `$FF8001` bit 0 written zero | No reset | Sub keeps executing. G resets CDC, CDD, graphics, PCM, timer/stopwatch, Sub IRQ and peripheral registers. Keep ownership, mailboxes, vector and persistent RAM. Ready reads one immediately. A resets only the drive path | No reset | G `cd_hw/scd.c:833–841,1185–1196,1858–1900`, A `mcd/io-internal.cpp:4–10,193–204`, `mcd/mcd.cpp:234–239`. H pp. 20–22 **official** describes about 100 ms instead |

**SH restart detail.** A takes the cold PC and SP from ROM offsets
0 and 4, the warm pair from 8 and 12. Both the front reset and a
low RES write select warm restart. The SH cache, on-chip DMA and timers
are reinitialized even when the adapter FIFO survives. A subsequent
push or pop updates the two DREQ0 inputs (§7). Restart through RES
preserves the SH scheduling clock. A `m32x/bus-internal.cpp:1–9`,
`m32x/sh7604.cpp:117–137`, A/ `ares/component/processor/sh2/sh2.cpp:32–64`,
`ares/component/processor/sh2/exceptions.cpp:1–15`,
`ares/ares/scheduler/thread.cpp:60–64`. A's initial REN is a model
value. The physical edge remains [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md)
(**unknown**, see [HACK-0019](../../hacks/HACK-0019-x32-reset-enable.md)
for existing cartridge scope).

Keep [CD boot §4](../../../crates/top-core/src/mcd/mod.rs) for reset *inside* the CD. Main's
forced gate initialization (word `$FF00` at `$A12002`, then bytes 3, 2, 0
at `$A12001`) targets Sub functions including refresh, interrupts and
timers. A recognizes a sequence but leaves ordinary CD handling incomplete
(H pp. 56–57 **official**, A `mcd/io-external.cpp:72–105`).
Retained state and outstanding grant/transfer behavior on physical
reset are **unknown**, [U-0801](../../unknowns/U-0801-32xcd-reset.md),
[U-0205](../../unknowns/U-0205-x32-reset-domain-retention.md),
[U-0550](../../unknowns/U-0550-mcd-front-panel-reset-fanout.md) and
[U-0220](../../unknowns/U-0220-mcd-reset-fanout-and-res0-ready.md).

## 4. Firmware handoff

1. **CD firmware.** Main starts in the CD BIOS. It initializes MD,
   uploads the CD system and boot programs into PRG RAM and releases Sub.
   The Sub firmware reads the system area, transfers the initial program
   (IP) to Main and runs the loaded system program (SP) on Sub. The IP
   and SP are disc software. B pp. 30–31, F §3-3 and pp. 18–19 **official**.
2. **Disc software.** In the documented homebrew path the SP loads a
   Sub application, which puts Main code into Word RAM and returns it.
   Main runs that code and probes MARS. The file loader and its mailbox
   protocol are application choices. The 32X 68000 BIOS is a vector ROM,
   supplied in the firmware set but outside the pure-disc low select.
   It does not initialize the adapter on behalf of the IP. D
   `sega-32x.md:613–625,628–635,642–649`, A `m32x/m32x.cpp:17–29`,
   `bus/inline.hpp:3–13`, `cartridge/board/mega-32x.cpp:22–36`.
3. **Main enables 32X.** The reported software sequence sets ADEN with RES
   low, waits about 10 ms, clears the two ready fields, releases both SHs
   with ADEN still high, and establishes FM=0. Initialize the display
   resources and check for SDRAM failure (`SDER`). The delay is a software
   example. Master initializes the bus and SDRAM. With CART=1 both boot
   ROMs take the CD branch. The cartridge security check and its `SQER`
   path are outside this branch. R pp. 81–84 **official**, D
   `sega-32x.md:597–618`, S lines 44–61, 65–83.
4. **Main stages and signals.** Write big-endian longwords in the normal
   draw page, then publish `_CD_` across the two words starting at
   `$A15120` (SH `$20004020`). Keep the page stable for both boot ROMs.
   Offsets below are from Main `$840000` / SH `$24000000`. S lines 65–83,
   D `sega-32x.md:608–618`, R pp. 17–18, 25, 33, 81–82 **official**
   for windows and CD signal.

| Offset | Meaning | Evidence |
|---|---|---|
| `$18`, `$1C` | SDRAM destination (example `$06000000`), byte length | S lines 69–77 |
| `$20`, `$24` | Master and slave initial PC | S lines 69–81 |
| `$28`, `$2C` | Master and slave VBR | S lines 69–81 |
| `$38` | First payload longword. Do not pack the payload directly after the sixth field | S lines 69–79 |

5. **Master takes FM**, confirms ownership and copies longwords from the
   page to SDRAM. It publishes `M_OK` at COMM byte offset 0, installs
   its VBR and enters its program. **Slave** waits for `_CD_` and then
   `M_OK`, takes its entry and VBR from the same page, publishes `S_OK`
   at offset 4 (`$A15124` / `$20004024`) and enters its program. Main
   waits for both and clears the fields for application startup. A wait
   for that clear can be in the SH application. Preserve separate word
   accesses. R pp. 81–82 **official** for handshake text, S lines 56–83,
   A `m32x/io-external.cpp:81–84,271–275`, `m32x/io-internal.cpp:73–78,237–243`,
   `m32x/sh7604.cpp:199–211,227–232`.

**Length boundary.** D `sega-32x.md:608–612` reports a `$1FFE0` byte
limit. The additional master listing in R, 32XDK edition pp. 93–94
(D/ `references/text/32xdk-official-documentation/32x-hardware-manual-mar-32-r4-072294.txt:3171–3206,3218–3224`,
**single-source** for that listing), indicates a **copy ceiling**.
For a positive multiple of four, copying ends at the earlier of requested
length and ceiling, with the same ready path. Its end test follows a
longword transfer, so zero or nonmultiples of four would run to the
ceiling. No up-front reject is shown. A 128 KiB page has only
`$20000 − $38 = $1FFC8` contiguous bytes available (R pp. 41–45
**official**). The last `$18` bytes of a ceiling-sized copy are beyond
that span. A aliases the next read addresses to page start
(`m32x/bus-internal.cpp:24–29`). Use aligned in-page fixtures.
Stock ROM variants, edge results and any COMM8 checksum implied by
Fig. 5.2 are **unknown**, [U-0802](../../unknowns/U-0802-32xcd-boot-boundaries.md).
Do not synthesize an acknowledgement, checksum or payload in the host.

**Mode 1.** The cartridge starts Main, which enables the adapter and
must survive the low-page remap. With CART=0 the SH boot ROMs use
cartridge security, initial data and entry fields. The same ready
tokens apply. No disc IP, SP or `_CD_` is required to start the SHs.
Cartridge code can upload its own Sub program or call the mapped BIOS.
R pp. 75, 81–84 and B pp. 29–31 **official**, D `sega-32x.md:2753–2773`.
P can substitute SH firmware and adjusts a delay specifically for the
cartridge-with-CD case (P `32x/memory.c:2224–2236,2274–2307`).
Keep that timing out of stock-firmware tests.

## 5. BIOS and region acceptance

**Launcher matrix.** Rows are resolved machine regions. Columns are
known regional CD BIOS slots. Each cell gives **pure disc / Mode 1**.
“Select” admits a catalog-eligible image to preflight. “Mismatch” is
a typed configuration diagnostic. **All hardware boot outcomes remain
unknown**, including the diagonal, [U-0803](../../unknowns/U-0803-32xcd-regions.md).
Project policy from M6 D8, [BIOS catalog §§1, 3](../../../crates/top-content/src/firmware.rs)
and [Mode 1 firmware](../../../crates/top-core/src/mcd/mod.rs).

| Machine | Japan BIOS | USA BIOS | Europe BIOS |
|---|---|---|---|
| NTSC-J | Select / Select | Mismatch / Mismatch | Mismatch / Mismatch |
| NTSC-U | Mismatch / Mismatch | Select / Select | Mismatch / Mismatch |
| PAL Europe | Mismatch / Mismatch | Mismatch / Mismatch | Select / Select |

Require a regional 128 KiB CD BIOS and the 32X vector, master and slave
images in both modes. The reference set sizes in that order are
128 KiB, 256 bytes, 2 KiB and 1 KiB (A `mcd/mcd.cpp:39–51`,
M `mdconsole.cpp:891–907,910–926,929–959`). Keep firmware identities, machine region and board
diagnostics separate from a disc's advertised territory. Carry over
catalog auto ranks for Model 1/2, explicit-only candidates and integrated
models, and LaserActive refusal. A matching slot does not certify the
board or the title. Do not reject an auxiliary Mode 1 data disc just
because its boot area would not boot on that machine. A Mode 1 BIOS can
be mapped without being executed. Same policy sources as the matrix.

| Reference | What gets selected or checked |
|---|---|
| A, disc | Select a preferred region among the disc candidates in §9, otherwise the first. Use the Mega CD firmware list in US/Japan/Europe order. The combined loader rejects an empty BIOS and supplies the same three adapter resources in every region. No region challenge or comparison of BIOS bytes with the disc here. Firmware execution remains necessary. A/ `desktop-ui/emulator/emulator.cpp:40–60`, `desktop-ui/emulator/mega-cd.cpp:13–20`, `desktop-ui/emulator/mega-cd-32x.cpp:48–91,151–155`, `mia/system/mega-cd-32x.cpp:14–35` |
| A, Mode 1 | Cartridge territory at `$1F0` (letters or bit codes, with a special case and three-region fallback) determines the selection before opening the companion. CD-capable cart requires CD firmware. Failure to load the companion can leave an empty tray. A/ `mia/medium/mega-32x.cpp:123–149`, `desktop-ui/emulator/mega-32x.cpp:46–99,122–127` |
| G | CD region heuristic (§9) or cartridge country codes and user override, regional BIOS file and positive load size, model-name checks. Missing BIOS fails CD boot. Optional MD cartridge attachment depends on add-on selection, media and BIOS success. No SH acceptance result. G `loadrom.c:400–441,719–784,1050–1076,1114–1118,1155–1161`, `system.h:49–68` |
| P | Requests regional firmware from frontend, also asks for a companion ROM. CD without either fails. Optional substitute 32X boot ROMs make success weaker evidence. P `media.c:239–256,287–333`, `32x/memory.c:2224–2236,2274–2307` |
| M | US, European and Japanese drivers select regional firmware sets, common adapter images and filtered disc lists. Japanese default v1.00G has a menu-specific rationale. All three are marked non-working. M `mdconsole.cpp:696–753,890–965,998–1001` |

D `sega-32x.md:628–649` reports a homebrew disc reaching SH output on
ares and PicoDrive, and stopping at the CD player in MAME 0.288.
That is **single-source** software evidence, without a complete set of
firmware hashes for a matrix cell. No cross-region or revision sweep
was performed.

## 6. Synchronization and visibility

The following is A's cooperative schedule, **single-source** throughout.
An offer means the target may run. It is neither an interrupt nor a
fixed maximum lag.

| Composition | Main full offer reload, Main CPU clocks | Evidence |
|---|---:|---|
| MD or MD + CD | 0 (every wait) | A `system/system.cpp:78–84,92–98` |
| MD + 32X cartridge | 14 | A `system/system.cpp:85–91` |
| MD + CD + 32X, either boot mode | 10 | A `system/system.cpp:99–105`, A/ `desktop-ui/emulator/mega-32x.cpp:59–89` |

- **Comparison.** Advance each participant in frequency-scaled local
  clocks. During ordinary execution resume a live target while strictly
  behind the caller, rechecking after return. Equal clocks do not switch.
  Power starts Main and seeds clocks with distinct registration IDs, so
  an oscillator tie need not compare equal. A full pass visits registration
  order. Among the add-ons this is master, slave, PWM, then CD. A target
  can itself offer another turn before that pass finishes. A/
  `ares/ares/scheduler/thread.cpp:48–64,72–96`,
  `ares/ares/scheduler/scheduler.cpp:16–22,43–67`, A
  `system/system.cpp:179–195`, `m32x/m32x.cpp:46–54`,
  `m32x/sh7604.cpp:117–119`, `m32x/pwm.cpp:70–72`, `mcd/mcd.cpp:207–209`.
- **Main.** At MD master frequency divided by seven, charge idle and
  waits, including whole stolen cycles. At a wait, offer Z80, cartridge,
  FM and MD VDP in that order. If due, reload the full counter and
  offer all participants. Start at zero on construction. Drop overshoot
  on reload. Idle alone never dispatches. For example, consecutive
  four-clock waits after reload 10 check at 4, 8 and 12, with the full
  offer at 12. A blocked bus can add one-clock waits. A
  `cpu/cpu.hpp:88`, `cpu/cpu.cpp:75–96,107–110`, `cpu/bus.cpp:1–15`,
  A/ `ares/component/processor/m68000/memory.cpp:1–51`.
- **Return to Main.** Z80, cartridge, FM, VDP, PSG and PWM offer Main
  as they advance. PWM's unit is its current period. A
  `apu/apu.cpp:57–63`, `cartridge/cartridge.cpp:73–76`,
  `opn2/opn2.cpp:25–37`, `vdp/main.cpp:1–4`, `vdp/psg.cpp:31–42`,
  `m32x/pwm.cpp:60–71`.
- **Sub.** One 12.5 MHz participant advances graphics, the 384-clock
  CDC/CDD/timer/PCM service, six-clock CDC DMA opportunities and fractional
  44.1 kHz audio service. A wait then offers Main, idle only advances.
  Halted service waits 16 Sub clocks, so devices can progress while
  the CPU is held. A denied 2M Sub write retries in seven-clock waits
  unless halted. A `mcd/mcd.cpp:120–122,174–209`, `mcd/mcd.hpp:76–80`,
  `mcd/bus-internal.cpp:82–90`.
- **SHs.** Each runs at three times Main frequency. At charged steps
  debit two counters, initially zero. Offer peer first when due (reload
  10 **SH** clocks), then Main (50 **SH** clocks), dropping overshoot.
  A reset-held turn can advance 1,000 SH clocks. Ordinary COMM and FIFO
  synchronization requests shorten a recompiled run. They do not force
  an immediate switch in the interpreter. Forced retries such as RV can
  expire the corresponding recompiler counter and charge pending clocks.
  A `m32x/m32x.hpp:45–47,71–74`, `m32x/sh7604.cpp:16–18,86–168`,
  `m32x/bus-internal.cpp:12–21`, `m32x/io-internal.cpp:64–78,237–243`.

**Visibility example.** The Sub can write status and return Word RAM.
Main sees the results when its reads execute after those effects. A
mailbox read does not itself run Sub. SHs cannot read that mailbox. Main
must perform a distinct adapter write. Its COMM write updates selected
lanes directly. SH COMM reads sample before requesting peer/Main service,
writes request before updating. An SH FIFO read requests Main service
before consuming. No direct Sub ↔ SH turn or automatic end-of-line
publication was found in these paths. A `mcd/io-internal.cpp:206–214,244–258`,
`mcd/io-external.cpp:50–65,112–121,145–159`, `mcd/bus-external.cpp:17–46`,
`m32x/io-external.cpp:251–275`, `m32x/io-internal.cpp:64–78,237–243`.

**Deliberate difference.** G `cd_hw/scd.c:1902–1969` runs Main then
Sub to line or earlier timer boundaries in its outer loop. P
`32x/32x.c:646–657` invokes its CD CPU pair and conditionally catches up
SHs on polling. M `mdconsole.cpp:696–753` chooses the Sub for scheduling
quantum. M6 D2 retains G-style line slices on the CD side and A's
10-clock Main cadence for 32X. A Sub reply may therefore miss a refill
opportunity. Compare the first differing effect (§11). Physical timing
is **unknown**, [U-0804](../../unknowns/U-0804-32xcd-visibility.md).

## 7. Word RAM to SH DMA

1. **Stage.** In 2M mode Main grants Word RAM by DMNA at `$A12002`
   bit 1. Sub writes `$080000–$0BFFFF` or arranges CDC delivery, then
   returns ownership with RET at `$FF8002` bit 0. In 1M use the Sub
   linear bank at `$0C0000–$0DFFFF` and exchange banks. Main reads its
   own linear window (§2). Commands go Main → Sub at gate offsets
   `$10–$1F`, status Sub → Main at `$20–$2F`. Establish ownership as
   well as readiness. H pp. 7–8, 16–25, 26–27, 55–58 **official**,
   A `mcd/cdc-transfer.cpp:1–25`, `mcd/bus-internal.cpp:16–42,82–123`,
   `mcd/io-internal.cpp:206–214,244–258`, `mcd/io-external.cpp:50–65,112–121,145–159`.
2. **Pump.** Neither Sub nor CDC has an SH SDRAM or FIFO destination.
   Main reads the granted data and writes words to `$A15112`. Program
   `$A15110` in words (low two bits cleared, zero encodes 65,536),
   enable 68S at `$A15106` bit 2 and check FULL bit 7 before each
   four-word group. Source/destination metadata alone moves nothing.
   H pp. 7–8, 26–27, R pp. 23–24, 32–33, 85–86 and Supplement 1 §2
   **official**, D `sega-cd.md:215–228`, `sega-32x.md:747–756`.
3. **Receive.** Arm one SH channel 0 for external DREQ0, fixed word
   source `$20004012`, incrementing aligned SDRAM destination and a
   separate DMAC count. Producer completion clears 68S on the last
   accepted write. Queued words can remain, so confirm consumer completion
   separately. R pp. 67, 85–86 and Supplement 1 §2 **official**,
   A `m32x/sh7604.cpp:48–52`, A/ `ares/component/processor/sh2/sh7604/dma.cpp:1–34,61–75`,
   A `m32x/io-external.cpp:245–262`, P `32x/memory.c:404–427`
   **consensus** on producer decrement.

**Reference versus documented FIFO.** The [32X device spec](../../../crates/top-core/src/x32/dreq.rs)
describes two four-word blocks. P triggers on groups of four. M alternates
blocks and defers a full write (P `32x/memory.c:404–427`, M
`../shared/mega32x.cpp:425–439,496–535`). For the
ares boundary, use one eight-word queue.
A drops inactive/full pushes, asserts both SH DREQ0 inputs on nonempty
after a push or pop, and returns incoming data on empty. Explicitly
disabling an active transfer waits one Main clock if Main is executing,
then flushes and clears both requests. Natural count exhaustion skips
that flush. A `m32x/m32x.hpp:236–246`, `m32x/io-external.cpp:33–40,208–224,245–262`,
`m32x/io-internal.cpp:31–38,64–71`. Physical abort and multiple consumers
**unknown**, [U-0203](../../unknowns/U-0203-x32-dreq-count-edge-abort.md)
and [U-0056](../../unknowns/U-0056-x32-dreq-fifo-dmac-failure-conditions.md).

**TB #13 p. 1, official.** Sega warns that the fetch timing of Word RAM
to VRAM **capture DMA** with CD gives undefined data. Keep that warning
specific to the named operation. It supplies neither a corruption pattern
nor a prohibition on CPU-fed DREQ0 or the framebuffer boot copy. Preserve
the ordinary MD VDP source model in §2. Exact affected cycles and values
are **unknown**, [U-0805](../../unknowns/U-0805-32xcd-capture.md).

## 8. Persistence and control panel

Internal BRAM is the CD unit's 8 KiB store on the Sub low lane at
`$FE0000–$FEFFFF`, with four aliases. It survives reset. Main has no
direct window. A `mcd/mcd.cpp:39–43,79–82,114–118,207–227`,
`mcd/bus-internal.cpp:51–56,130–133`, G `cd_hw/scd.c:399–431,1789–1900`
**consensus** on storage and retention. A/ `mia/system/mega-cd-32x.cpp:25–40`
prepares formatted defaults before loading its save. Tower keeps
[backup RAM §§1–3](../../../crates/top-core/src/mcd/bram.rs) unchanged, including one store
per CD BIOS region shared across standalone CD and both tower modes.
Keep game cartridge saves and optional expansion cartridge data separate.

**TB #33 p. 1, official.** Set RV=1 before the CD boot ROM backup
cartridge call. With RV=0 the routine cannot access the cartridge.
Reset during logo, title or demo returns to the CD control panel.
Set RV=1 before returning, including with ADEN=1. These are software
obligations. Do not have the host silently change RV on reset. CD-ROM
software is exempt from the RV=1 SH VRES workaround required of ROM
cartridge software. This gives no RV requirement for internal BRAM.

G installs a 512 KiB backup cartridge in CD boot and disables it for
Mode 1. Its low-lane ID, data and write-enable windows begin at
`$400001`, `$600001` and `$700001` respectively (G `cd_hw/cd_cart.c:42–174,179–244`).
A's pure-disc frontend supplies no child cartridge (A/
`desktop-ui/emulator/mega-cd-32x.cpp:151–155`). No combined backup
cartridge select or CART result is established by those two cases.
Keep it out of the empty-slot fixture. **Unknown**,
[U-0806](../../unknowns/U-0806-32xcd-backup-cart.md) and
[U-0223](../../unknowns/U-0223-mcd-backup-ram-high-lane-and-cart.md).

## 9. Identification

Work in **sector zero user-data offsets** after container and track
decoding ([disc media §1](../../../crates/top-content/src/disc/stream.rs)). A raw Mode 1 sector
has 16 bytes before that payload (P `media.c:218–245`, G
`cd_hw/cdd.c:610–635`, **consensus**). Keep the Sega family, target
hint and region evidence independent.

| Field | What it establishes |
|---|---|
| `$000–$00F` disc attribute | `SEGADISCSYSTEM` identifies a Sega system disc. `SEGADATADISC` describes a data disc. Neither identifies a 32X. F pp. 18–19 **official** |
| `$010` volume, `$020` system, `$030` IP and `$040` SP descriptors | Names and boot program location, size, entry and work-space information. No 32X flag specified here. F pp. 18–19 **official** |
| `$100–$10F` hardware designation | F pp. 20–21 **official** lists MD and Genesis designations. A padded `SEGA 32X` in this field on a Sega disc is positive target evidence in observation O below, **single-source** |
| `$180` product/version, `$190` I/O, `$1F0` territory | Separate metadata, F pp. 20–21 **official**. A `C` in a **cartridge** device list is a CD attachment hint in A, not a pure-disc requirement (A/ `mia/medium/mega-32x.cpp:42–50,101–110,175–182`) |

**O, single-source.** One Mode 1 raw track, CHD SHA-1
`672776292563c691e5dbf76d216946292b72d195`, first 2,048 user bytes
SHA-1 `a54ca19d8e9391c22e63790fb00430e73b74691a`. The system disc
identifier coexists with a generic system name, the 32X designation at
`$100`, joystick-only I/O and US territory. The IP starts at `$800`
with size `$800`, SP at `$1000` with size `$7000`. The US boot
fingerprint below matches. S lines 14–23 describe the same program
offsets and sizes in a homebrew boot block with multi-region metadata.
The descriptors alone do not discriminate. No title, code or sector
contents are needed for this test.

- **A** uses a selected combined system with the ordinary CD reader.
  It checks the Sega prefix, then system or boot-disc identifiers.
  It tests CRC32 starting at `$200` for Japanese (340 bytes, `4571F623`),
  European (1,390, `6FFB4732`) and US (1,412, `F361AB57`) boot areas.
  Unknown boot gives all three candidates. No 32X discriminator found
  in this reader. The cartridge path uses the device list described
  above. A/ `mia/medium/mega-cd.cpp:38–61,82–90`,
  `desktop-ui/emulator/mega-cd-32x.cpp:48–91`, `desktop-ui/emulator/mega-32x.cpp:59–80`.
- **G and P** use the Sega system signature in their direct-image
  paths and use byte `$20B` as a region heuristic (`$64` Europe,
  `$A1` Japan, otherwise USA). G also recognizes raw sector sync.
  G has no combined target in the inspected system list. P sets
  empty-cart state when a CD loads without ROM and can activate 32X
  on ADEN. No disc-specific 32X header gate found. G `cd_hw/cdd.c:602–635`,
  `loadrom.c:1050–1073`, `system.h:49–60`, P `media.c:218–256,436–447`,
  `32x/memory.c:1217–1259,1278–1291,1326–1338`.
- **M** uses explicit combined drivers with a CD drive and cartridge
  slot (§5). No disc-header target check found in M `mdconsole.cpp:696–753`.
  Its two SH status reads leave CART clear even for the empty case,
  and enabling the adapter installs low ROM and vector handlers
  without an empty-slot branch (M `../shared/mega32x.cpp:605–647,1151–1163,1194–1205`).
  This divergence alone does not diagnose the reported boot failure.

**M6 D9 policy.** Classify the observed designation as a 32X CD hint
within the Sega family. Keep evidence and per-game override across
raw files, cached scans, playlists and tray changes. Do not require
a filename, product list, I/O marker or code search. Other designations,
hybrid fallback and negative coverage are **unknown**,
[U-0807](../../unknowns/U-0807-32xcd-identification.md).

## 10. Picture and sound

**Picture.** The MD raster supplies the base pixels and backdrop. The
CD graphics unit writes Word RAM and contributes no independent video
plane. A samples the 32X front page after the MD active blocks on each
rendered line. Disabled or out-of-height 32X leaves MD unchanged.
Otherwise 32X wins over MD backdrop. Over MD artwork, with priority 0
the 32X wins for through bit 1, with priority 1 it wins for through bit
0. Indexed modes use the palette's bit 15, direct color the pixel's.
Changing FM controls access to the draw page, independently of this
priority. R pp. 39–51 and H pp. 41–53 **official** for functions,
A `vdp/main.cpp:180–191,246–257`, `m32x/vdp.cpp:33–84`,
`m32x/m32x.cpp:69–84`, `mcd/gpu.cpp:13–30,84–106`. Retain
[video mux](../../../crates/top-core/src/x32/video.rs) for placement and native layers.

**Sound.** The following levels describe A's streams at the mixer
boundary, **single-source**, with Fmd the regional MD master frequency.
They specify contributions, not measured output voltages. Keep G's
CD device semantics when deriving the inputs to this mix.

| Source | Input rate and level before stream resampling | A evidence |
|---|---|---|
| YM2612 | Stereo at Fmd / (7 × 144). Divide signed samples by 32768. First-order 20 Hz high-pass and 2840 Hz low-pass | `opn2/opn2.cpp:10–15,24–37` |
| PSG | Mono at Fmd / (15 × 16). Level n gives 2^(−n/3) for 0–14, 15 silent. Average four amplitudes and multiply by 0.625. Same filters as FM | `vdp/psg.cpp:1–8,17–49` |
| RF5C164 PCM | Stereo at 12,500,000 / 384 Hz. Each signed magnitude times envelope and side pan is shifted right five before summing. Saturate each sum to signed 16 bits, arithmetic shift right two, clear four low bits, divide by 32768. Range −0.25 to 8176/32768 | `mcd/pcm.cpp:1–6,18–46` |
| CD-DA | 44,100 Hz stereo, silent outside audio playback. Scale signed input by current fader divided by 16384 with integer truncation, shift right one, then normalize by 32768. Initial coefficient 16384 gives half scale. Move one coefficient unit toward target after each sample. Optional de-emphasis filter | `mcd/cdd.cpp:176–195,287–288`, `mcd/cdd-dac.cpp:3–41`, `mcd/io-internal.cpp:278–283` |
| PWM | Stereo at (3 × Fmd / 7) divided by period. Period is 12-bit cycle minus one with wrap, minimum one. Cycle 1 inhibits consumption. Route held signed 12-bit samples, divide by period, remove DC, locally limit each side to ±1 | `m32x/pwm.cpp:12–62,92–96`, [PWM §§1–2](../../../crates/top-audio/src/pwm.rs) |

A filters each stream and cubic-resamples to the output rate. At
input rates at least twice output rate, add anti-alias low-pass
filtering before resampling. Wait for one pending frame on **every**
stream. Sum one frame from each in stereo, duplicating PSG to both
sides. No source-count divisor. At default unity volume and centered
balance clamp each sum to [−1,+1] **after all five contributions**.
Local PCM saturation and PWM limiting above still apply. The desktop
also supports mute, master volume applied before the clamp and balance.
A/ `ares/ares/node/audio/stream.cpp:11–30,103–128`,
`ares/ares/node/audio/stream.hpp:38–47`, `desktop-ui/program/platform.cpp:1–22,197–233`,
`desktop-ui/settings/settings.hpp:55–56`.

G mixes PCM and CD-DA with a combined FM/PSG stream (G
`system.c:203–246`). P adds PCM, CD audio and PWM into the wide buffer
before 16-bit output (P `sound/sound.c:589–619`). M uses device routes,
including 0.50 for MD PSG, FM and CD PCM and 1.00 for 32X at the
speaker inputs (M `megadriv.cpp:866–884`, `megacd.cpp:305–306`,
`mdconsole.cpp:447–448,482–483,517–518`). These gains have different
input scales. Physical relative levels and overload **unknown**,
[U-0808](../../unknowns/U-0808-32xcd-audio.md) and
[U-0007](../../unknowns/U-0007-md-analog-audio-per-board.md).
No mechanism inferred for [Fahrenheit](../../unknowns/U-0081-unclassified-x32cd-009.md).
[Achievement identity](../../unknowns/U-0084-ra-32xcd-console-id.md)
is independent of the content hint.

## 11. Test expectations

These are proposed checks. Each inherits its section's evidence level.
Use authored fixtures for deterministic assertions. Keep observations
on stock firmware separate and bind them to firmware and media hashes.

| Probe | Expected observation |
|---|---|
| Decode (§2) | Distinct sentinels in BIOS, cartridge, PRG, Word RAM and both vector latches. Probe MARS before enable and CART as byte and word on each SH. Exercise all ADEN/RV combinations with Main, Z80 and DMA. Only the cartridge low page changes vector provider. Check DMA latch independently of CPU data |
| Reset (§3) | Assert the button, VRES request, adapter RES, SRES and RES0 separately with a pending PRG grant and partially filled FIFO. Compare retained RAM, both vectors, IRQ state, counts and first fetches with the corresponding row. Record disputed same-edge results without a hardware golden |
| Boot (§§4–5) | No preloaded SDRAM. Trace CD BIOS → IP/SP → staging → both ready tokens → both entry sentinels. Check VBR and payload digest. For Mode 1 verify cartridge entry and high CD window without a CD token. Separate missing firmware, launcher mismatch, BIOS rejection and application failure |
| Visibility (§§6–7) | Run one line with a Sub reply and RET near a timer edge, Main polling and a stalled SH consumer. Trace offer order, first observed status, grant, first data read, accepted pushes, DREQ and last DMAC write. Compare A and Play at the first divergence. Pause after 1, 4 and 8 pushes, test abort versus natural completion and compare the final delivered checksum in both modes |
| Storage and detection (§§8–9) | Confirm one regional BRAM image survives resets and mode changes. Preserve independent cartridge saves. Test field-only synthetic headers, absent and contradictory hints, raw/cooked offsets, playlist changes and override retention |
| Output (§10) | Cross backdrop, through and priority bits in each display mode. Isolate each audio source, then combine all five. At unity gain use normalized contributions +0.8, +0.5 and −0.4 on one channel with the others silent. Expect +0.9 within projection precision, detecting premature subtotal clipping. Repeat across a CD sector edge and restore |
