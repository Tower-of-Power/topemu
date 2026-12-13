<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — md/bus: 68000 decode, arbitration, refresh and open bus

- System / chip: `md` / main 68000 bus, Z80 bridge, arbiter and board decode.
- Status: draft, revised 2026-11-30 against `docs/research/reviews/spec-bus-review-grok.md`.
- Tracking: S28 / #28. Mega Drive 16-bit mode only. Device internals belong to [68000](../../../crates/top-m68000/src/lib.rs), [Z80](../../../crates/top-z80/src/lib.rs), [VDP](vdp.md) and the add-on specs. Scheduling follows [ADR-0002](../../adr/0002-timebase-and-scheduling.md).

## Claims, citations and confidence

Table rows and paragraphs use these source keys. A measured result is scoped
to the hardware/access tested. Where a table gives a profile default, the
confidence is for the cited behavior or model, and the divergence remains
visible.

| Key | Evidence |
|---|---|
| Sega | [Genesis Technical Overview 1.00](https://segaretro.org/images/1/18/GenesisTechnicalOverview.pdf), pp. 4–10 (address map), 72–78 (version, I/O, memory mode, Z80 controls), 78–79 (Z80 map and bank register), and DMA section, pp. 37–42. `official`. |
| CM | Charles MacDonald, [Sega Genesis hardware notes](https://www.neperos.com/article/picov96e5792f069), §§1–1.3, 2.1–2.3. `hw-measured` where it reports a hardware result, otherwise `single-source`. |
| K | Kabuto, [hardware notes](https://plutiedev.com/mirror/kabuto-hardware-notes), “The bus system”, “The VDP ports”, “DMA speed”, and notes 1–3. `hw-measured` for stated measurements. Recollections and causal hypotheses are `single-source`. |
| M-BR | Motorola, [M68000 User's Manual, ninth edition](https://www.nxp.com/docs/en/reference-manual/MC68000UM.pdf), §§5.2.1–5.3, printed pp. 5-14–5-17, Figures 5-13–5-24. `official` for the CPU protocol; not a measurement of a Sega arbiter. |
| Sega-SW91 | Sega, *Genesis Software Development Manual*, v2.0, 1991-07-09, §3 “12 Mode on the Z80 Side” and §5.1 “Z80 Cannot Properly Access the Bus on the 68000”. [Accessible text conversion](https://manuals.plus/m/3b2fd5297e9f819d4e502fadc642703ad2ba7c2f42dffbccbc8ea6b50bce1c30). `official` for the text; the conversion is not evidence for subcycle positions in the original diagrams. |
| BR-G | [Genesis Plus GX@51348f65738b0c75f4b8b4488fbc67645e3769af](https://github.com/ekeeke/Genesis-Plus-GX/tree/51348f65738b0c75f4b8b4488fbc67645e3769af), `core/memz80.c:95–113,143–155,205–218`; `core/vdp_ctrl.c:745–800`. Inspected source baseline, not a hardware measurement. |
| BR-B | [BlastEm@1935a96634f89ff43ee43bcdbeb1d7257c70afdb](https://github.com/libretro/blastem/tree/1935a96634f89ff43ee43bcdbeb1d7257c70afdb), `genesis.c:1075–1093,1115–1127,1786–1845,2840,2849–2853`. Inspected source baseline, not a hardware measurement. |
| BR-X | Exodus@07fe89d6071f87c66cd763a227a9229534edaa6d, `Devices/MD1600IO/MDBusArbiter.cpp:619–803`; `Devices/M68000/M68000.cpp:643–680,746–752,999–1025,1671–1696`; `Devices/Z80/Z80.cpp:1447–1474`. Inspected Linux fork source baseline; CPU instruction-step limitations are noted below. |
| E | Eke, [Genesis Plus GX #407](https://github.com/ekeeke/Genesis-Plus-GX/issues/407), especially the 2022-02-06 RAM-phase observation and 2024-02-23 test results. `hw-measured` for the stated observations, `single-source` for emulator timing. |
| IO | Eke, Mask of Destiny and Sik, [Z80 bus + I/O mapping redux](https://gendev.spritesmind.net/forum/viewtopic.php?t=3021), 2019-04-27. `single-source` for schematic interpretations and decode hypotheses. |
| VA | [SEGAChips board and ASIC inventories](https://github.com/emu-russia/SEGAChips/blob/main/MDRevisions/Models.md), [chip part numbers](https://github.com/emu-russia/SEGAChips/blob/main/chips.md), and Sega [VA5/VA6 main schematic](https://retrosix.wiki/uploads/Mega%20Drive%20Schematic%20%28VA6.5%29-1.pdf). `official` for the schematic, `single-source` for inventory entries without a board photo or schematic. |
| VA5 | TmEE, [315-5402 board observations](https://gendev.spritesmind.net/forum/viewtopic.php?t=2191), 2015-10-24. `hw-measured` for the tested unit's version and lockup, `single-source` for the second die and regional generalization. |
| TD | Mask of Destiny, [Teradrive Hardware Notes](https://www.retrodev.com/blastem/trac/wiki/TeradriveHardwareNotes), “68K Memory Map” and “Bus switch registers”, and [earlier notes](https://www.plutiedev.com/mirror/teradrive-hardware-info). `hw-measured` where an observation is reported, `single-source` for the compiled address map. |
| FC | `ref: Nuked-MD@594ca2a:arbiter.c:260-280,476-536,670-696`, `fc1004.c:136-186`, `iochip.c:230-253,355-365,467-485`, `tmss.c:31-74,106-112`, board harness `md.c:83-90,145-155`. `single-source` when inferring behavior from the die-derived model. Its CPU/ASIC combination is a test oracle for short signal traces, with board-level differences still possible. |
| B | `ref: blastem@1935a96:genesis.c` and `z80_util.c` at the lines cited below. [Trac #24](https://www.retrodev.com/blastem/trac/ticket/24) and [#25](https://www.retrodev.com/blastem/trac/ticket/25) describe known approximations. `single-source`. |
| G | `ref: Genesis-Plus-GX@2499cd3:core/genesis.c`, `core/mem68k.c`, `core/memz80.c`, `core/m68k/m68kcpu.c` and `core/cd_hw/scd.c` at the lines cited below. `single-source` for core policy. |
| J | `ref: jgenesis@c00da91:backend/genesis-core/src/bus.rs` and `timing.rs` at the lines cited below. `single-source` for core policy. |

## Behaviour

### Address and bus cycle conventions

Use the low 24 address bits, with big-endian lanes `U = D15–D8` and
`L = D7–D0`. A word is one even-aligned beat with both strobes. A byte at an
even/odd address selects U/L respectively. A 68000 byte store also presents the
byte on both data halves. Targets that ignore one strobe can therefore still
observe the duplicate if their write enable fires. A longword makes two word
beats and each is decoded separately, in the order given by the CPU spec.
An odd word or longword address faults in the CPU before the target receives a
strobed transfer. An interrupt acknowledge uses the function-code path and
the CPU spec's /VPA timing. [68000 §§3.1, 7](../../../crates/top-m68000/src/engine.rs), MC68000UM §§5.1,
5.4, `official`.

For one 68000 beat, first-eligible /DTACK gives four CPU clocks (28 MCLK,
84 ADR ticks). Each missed sample extends the cycle by one CPU clock (7
MCLK, 21 ticks). Decode and readiness independently determine /DTACK.
A floating data lane on an acknowledged read is sampled normally. An
unacknowledged beat remains in the CPU wait loop. The base board's /BERR is
inactive, so neither an address range hole nor an unready device raises a
bus error by itself. A stalled 68000 has no instruction boundary at which
to take an interrupt. [68000 §§3.1, 7.4](../../../crates/top-m68000/src/engine.rs), FC `md.c:145-155`,
CM §1, `official` for CPU timing, `hw-measured` for observed hangs,
`single-source` for this modeled board wiring.

### Complete baseline 68000 decode

Intervals are inclusive. This is the bare, 16-bit-mode baseline, with board
overrides below. **Base** means a four-clock beat in the absence of a
listed wait, a provisional timing baseline for control/register targets
without measured pin timing. **Float** means acknowledge with undriven
lanes. **Open wait** means no /DTACK from the base hardware. Add-on or
cartridge logic can supply a reply where its connector and hardware permit.
The identified /DTACK providers are the arbiter, VDP, TMSS or an external
responder, as exemplified by FC `arbiter.c:268-280,531-536`,
`fc1004.c:176-186`. Do not implement decode as a global /DTACK tie.

| Address | Target, mirror or hole | Termination and source |
|---|---|---|
| `$000000–$3FFFFF` | Low external window. Normal cartridge boot selects cartridge /CE0. A TMSS boot overlay or CD composition can supply this window. A cartridge's own ROM lines, RAM and mapper determine which data it drives. | Arbiter /DTACK in the base map, base + eligible external-window refresh. ROM writes have no array effect, but external write strobes still reach the device. Float where the selected hardware leaves lanes undriven. Sega pp. 4–5 `official`, FC, CM §1 and G `genesis.c:159-173`. |
| `$400000–$7FFFFF` | High external window. Normally expansion with a cartridge present. An add-on can swap the external windows as below. There is no motherboard ROM-size mirror rule. | Base + eligible external-window refresh. Empty expansion reads float; CM reports a zero low byte on its sample, see [open bus](#open-bus). CM §1 `hw-measured`, E, FC. |
| `$800000–$9FFFFF` | Reserved, 32X overlay possible. | Open wait on bare MD. CM §1 `hw-measured`. |
| `$A00000–$A0FFFF` | Z80 aperture. Mask to 15 bits, so `$A08000–$A0FFFF` repeats the lower half. | With access admitted, +1 CPU clock for the Z80 bridge in the baseline model. With access denied, float/discard write and do not enter the inner decode. The 15-bit mirror is CM §§1, 2.2 (`hw-measured` on the notes' sample). The +1 C is `consensus` of B `genesis.c:1311-1312`, G `mem68k.c:144,178` (charged only while the granted handlers are installed) and J `timing.rs:170-173`. It is not a CM measurement. G and J do not charge a denied access; B charges denied reads, so that edge stays open below. |
| `$A10000–$A1001F` | Version/general-purpose I/O, 16 byte registers. | Base, width rules below. Sega pp. 72–75 `official`, G `mem68k.c:324-335,639-649`. |
| `$A10020–$A100FF` | I/O select page tail. Baseline float/discard write. A 32-byte register mirror is a discrete-board possibility. | Base. FC `arbiter.c:680`, `iochip.c:355-365`, G `mem68k.c:324-335,639-649`; IO mirror hypothesis. See [divergences](#divergences). |
| `$A10100–$A10FFF` | Outside I/O select. | Open wait. FC `arbiter.c:680-682`, IO. |
| `$A11000–$A110FF` | Development memory mode. Write D8 at even byte or word. 0 selects ROM, 1 selects DRAM development mode. | Base; read floats. The control's effect is board-dependent. Sega p. 76 `official`, B `genesis.c:1430-1434,1580-1583`, K note 3. |
| `$A11100–$A111FF` | Z80 BUSREQ write and BUSACK read. All word addresses in the page select the same control in FC and G. | Base, D8 only. Odd reads float and odd writes are ignored in the baseline. Sega p. 76 `official` at canonical address, FC `arbiter.c:670-682`, G `mem68k.c:337-355,652-661`. |
| `$A11200–$A112FF` | Z80 RESET, same select granularity as BUSREQ. | Base, D8 write. Baseline reads float and odd writes are ignored. Sega p. 76 `official`, G `mem68k.c:663-671`, [Z80 §20 D-5](../../../crates/top-z80/src/lib.rs). |
| `$A11300–$A113FF` | Unused control page. | Base, float/discard. FC `arbiter.c:531-536,670-682`, B `genesis.c:1430-1434,1580-1584`. |
| `$A11400–$A11FFF` | Outside control decode. | Open wait. FC `arbiter.c:682-684`, B `genesis.c:1430-1434,1590-1592`. |
| `$A12000–$A120FF` | Expansion /FDC. | Baseline without a responder is float/discard. Attached hardware supplies driven bits and any additional readiness. FC `arbiter.c:531-536,684`, B `genesis.c:1881-1884,1954-1958`. |
| `$A12100–$A12FFF` | Outside /FDC. | Open wait on bare MD. FC `arbiter.c:684-686`; J's CD register aperture is wider. |
| `$A13000–$A130FF` | Cartridge /TIME. | Baseline float/discard unless a cartridge or adapter responds. FC `arbiter.c:531-536,686`, B `genesis.c:1881-1884,1954-1958`. |
| `$A13100–$A13FFF` | Outside /TIME. | Open wait on bare MD. FC `arbiter.c:684-686`; J's mapper-write dispatch is wider. |
| `$A14000–$A14003`, `$A14100–$A14101` | TMSS signature and boot source, conditional on ASIC and transfer size. | Base when recognized; open wait for the canonical accesses on boards without TMSS. See [TMSS](#io-width-version-and-tmss). FC, VA5, B `genesis.c:1885-1901,1944-1988`, [68000 §7.4](../../../crates/top-m68000/src/engine.rs). |
| `$A14004–$A140FF`, `$A14102–$A14FFF` | Other addresses in TMSS pages. | Open wait baseline. Exact FC acknowledgement of the rest of `$A140xx` by arbiter versus security circuit requires a trace, see [U-0141](../../unknowns/U-0141-md-asic-decode-dtack-edges.md). FC `arbiter.c:675`, `tmss.c:44-52`, B `genesis.c:1885-1901`. |
| `$A15000–$BFFFFF` | Reserved, cartridge/add-on may decode a subset. Includes `$A151xx` 32X controls, `$A152xx` 32X VDP controls, `$A153xx` 32X palette; TD has other overrides. | Open wait on bare MD. CM §1, IO, Sega 32X Hardware Manual §3.1 Fig. 3.1. |
| `$C00000–$DFFFFF` | VDP / PSG window with sparse decode. | See VDP table. CM §1.1 `hw-measured`, B `genesis.c:1044-1053,1191-1233`. |
| `$E00000–$FFFFFF` | 64 KiB work RAM, 32 aliases; physical offset is address bits 15–0. | Base + work-RAM refresh collision when due. CM §1 `hw-measured`, G `genesis.c:101-113`, E. Sega's programmer map marks the aliases prohibited. |

The upper half of the aperture repeats the local Z80 map. After masking bit 15,
use the following decode for a **granted** cycle. A word read duplicates one byte
and a word write forwards U once. Byte accesses forward the addressed byte,
including odd addresses. Each successful beat occupies the bridge once.
[Z80 §16](../../../crates/top-z80/src/lib.rs), CM §§1, 2.1–2.3, G `mem68k.c:141-224` and J
`bus.rs:451-462,574-587` (`consensus`).

| Offset in `$A00000` aperture after masking | Read | Write |
|---|---|---|
| `$0000–$3FFF` | Z80 RAM byte, mask to 13 bits. | Same. TD has a distinct 16 KiB RAM. |
| `$4000–$5FFF` | YM status/register read according to YM variant and low two address bits. | YM port, low two address bits. |
| `$6000–$60FF` | Z80 floating byte. | Serial bank bit D0. See [Z80 §12](../../../crates/top-z80/src/lib.rs) and [U-0125](../../unknowns/U-0125-md-z80-bank-partial-sequence.md). |
| `$6100–$7EFF` | Z80 floating byte. Baseline `$FF`. | Ignored. |
| `$7F00–$7FFF` | Open wait, attempted return to the occupied main bus. | Open wait. A denied bridge access never invokes this inner decode. CM §§1, 2.2 `hw-measured`, G `mem68k.c:153-160,199-203`. |

For a VDP access, require `address AND $E700E0 = $C00000`. A8–A15,
A19 and A20 are ignored. Equivalently, the valid 32-byte blocks are at
`$C00000`, `$C80000`, `$D00000`, `$D80000` plus multiples of
`$100` from `$0000` through `$FF00`. All other addresses in the
VDP window yield an open wait. This is the CM/BlastEm board decode
(`hw-measured` / `single-source`). The G map agrees on the four outer
banks (`genesis.c:81-99`). Use low five address bits for the next table.

| Offset | Read | Write |
|---|---|---|
| `$00–$03` | One VDP data-port read and corresponding side effects, wait for valid data. | One data-port write, wait for free FIFO entry. A byte reaches the VDP as a word with both bytes equal. |
| `$04–$07` | One status read; D15–D10 float. The VDP handles the command latch. | One command/control beat. A byte reaches the VDP as a word with both bytes equal. |
| `$08–$0F` | HV counter, V on U and H on L. | Open wait per CM/B. |
| `$10–$17` | Open wait on PSG reads per CM/B. | One PSG byte from L. Odd byte writes and word writes select it. Even byte writes leave PSG unchanged. |
| `$18–$1B` | Float. | No ordinary device write effect. BlastEm has a debug select here (see divergences). |
| `$1C–$1F` | Float. | VDP debug/test write; byte duplication is the G model (`mem68k.c:1492-1495`). See [VDP debug register](vdp.md#debug-register), [U-0003](../../unknowns/U-0003-md-vdp-debug-register-per-revision.md) for revision-dependent effects. |

Data/status/HV byte reads do one underlying read, then select U or L.
Control and data byte replication follows the CPU's duplicate bus data
and the VDP's word access, evidenced by B `genesis.c:1158-1161,1251-1258`
and G `mem68k.c:1362–1536`. Waits are from the VDP's ready
condition, not a fixed VDP surcharge. See [VDP address map, FIFO and DMA](vdp.md)
and K “The VDP ports” (`hw-measured` for the FIFO wait and open data
observations, `consensus` for the byte replication and repeated read
ports, CM/B for prohibited accesses).

### I/O width, version and TMSS

The following offsets are the byte addresses inside `$A100xx`. Sega pp.
72–75 (`official`) defines the odd addresses. Read a decoded byte on
either parity, and duplicate it for a word read (G/J agree on the first
16 register pairs). Write once from L for a word, or use an odd byte.
An even byte write is ignored under the /LWR wiring in IO and FC
`iochip.c:355-379`. Preserve a register's read side effect once per bus
beat even when the byte is replicated on both lanes.

| Offset | Function |
|---|---|
| `$01` | Version, read-only. |
| `$03,$05,$07` | Parallel data A/B/C. |
| `$09,$0B,$0D` | Parallel direction/control A/B/C. |
| `$0F,$11,$13` | Port A transmit data, receive data (read-only), serial control. |
| `$15,$17,$19` | Same for port B. |
| `$1B,$1D,$1F` | Same for port C/EXT. |

Version byte at `$A10001`: D7 is overseas (1) / domestic (0), D6 is
PAL (1) / NTSC (0), D5 is no disk unit (1) / disk unit present (0).
D4 is reserved (baseline 0), D3–D0 are the board's version nibble.
Sega p. 72 (`official`) calls out the FDD input. Mega CD uses the disk
detect connection in the composition (FC `iochip.c:230-253`, CD manual
below). Thus no-disk domestic NTSC/overseas NTSC/overseas PAL bases are
`$20/$A0/$E0` plus the version nibble. The nibble is a board fact
and firmware convention, with 0 on early boards and often 1 on TMSS boards
(Nemesis [version observations](https://gendev.spritesmind.net/forum/viewtopic.php?t=1658),
`single-source`). VA5 disproves using it as a universal proxy for effective
TMSS. Keep straps, version value, lock circuit and boot overlay as separate
profile inputs.

On a conventional TMSS boot, initial reads in the cartridge-selected
window come from the internal ROM and /CE0 is suppressed toward the cart.
A select write of bit 0 = 1 on D0 (`$A14101` byte or `$A14100` word)
selects the external cartridge. Bit 0 = 0 selects the internal source when
the overlay condition is met. The FC die model's ROM address is A1–A10
(2 KiB repeated inside the selected window), with cartridge-present and mode
qualifiers. Preserve mapping independently of the security signature.
At reset use the selected board's overlay and reset behavior. A cartridge
boot passthrough profile and a supplied TMSS firmware boot are distinct reset
configurations. FC `tmss.c:31-74,106-112` (`single-source`), B
`genesis.c:1944-1988,3022-3085`, G `genesis.c:428-455`.

Two signature word writes, `$5345` to `$A14000` and `$4741` to
`$A14002`, provide the ASCII signature. Reset invalidates prior
authorization. Conventional software checks the version nibble before
issuing these writes (Sega p. 82, startup security example, `official`; G
`genesis.c:394-425`). A forbidden VDP access hangs on the usual emulator
profile. FC's derived circuit instead exposes region-qualified CPU-reset
logic: it samples signature match on the signature-write edge and captures
the result at the VDP-select boundary, with region gating. Timing at that
boundary, held-reset versus missing /DTACK observability, later re-lock
behavior, and guarantee of a reset value for the two raw signature words
need a hardware trace. The FC decode requires both strobes even on
signature reads, and word reads can return the latch. Use aligned words
on the FC profile. On the select register FC qualifies /LDS and does
not expose a dedicated select-bit read mux. [U-0011](../../unknowns/U-0011-md-tmss-per-revision-lockout.md);
FC `tmss.c:35-74,106-112`; B and G differences below.

### Board profiles

The baseline covers the common retail map. A row inherits the other baseline
addresses, with inheritance of unmeasured board edges provisional
(`unknown`). CPU/ASIC identification alone cannot prove a mirror, wait,
or floating-data rule. VA and the Sega service manuals identify hardware,
while the linked ledger records the missing per-board measurements.

| Board | Bus ASIC / composition | Profile overlay and evidence |
|---|---|---|
| MD1 VA0 | 315-5308 + 315-5309, discrete EDCLK. | Early no-TMSS, version 0 profile. Internal memory and expansion decode use baseline; A110 mode and edge timing need measurement. VA, Sega p. 72. |
| MD1 VA1 | Same arbiter/I/O, 315-5339 EDCLK. | Same documented programmer map as VA0. Electrical timing/open bits unverified. VA, Sega pp. 4–10. |
| MD1 VA2 | Same arbiter/I/O, 315-5345 EDCLK/PSRAM fix. | Same programmer map. Refresh strobe differences possible, VDP VRAM refresh remains a separate mechanism. VA, Sega pp. 4–10. |
| MD1 VA3 | 315-5364 + 315-5309. | Early no-TMSS profile. Do not inherit VA0's PSRAM circuit by timing equivalence. VA. |
| MD1 VA4 | 315-5364 + 315-5309. | Early no-TMSS profile. K note 3 has a report of a large slowdown in development RAM mode on early boards. VA, K. |
| MD1 VA5 | 315-5402. | Reported nibble 1 on two variants. One tested 315-5402 gives no TMSS screen and `$A14100` hangs. Another reportedly shows TMSS only on overseas setting. Keep these profiles distinct. VA5, [U-0011](../../unknowns/U-0011-md-tmss-per-revision-lockout.md). |
| MD1 VA6 / VA6.5 / VA6.8 | 315-5433, with 5402/5433 alternatives identified in the VA5/VA6 board schematic. | Conventional TMSS where enabled. K describes a pre-TMSS VA6 unit, so choose by actual ASIC/revision/mode evidence. 68000 floating lane anomalies reported for VA5/VA6, without a calibrated mask. VA, K note 3, [revision thread](https://gendev.spritesmind.net/forum/viewtopic.php?t=2943), `single-source`. |
| MD1 VA7 | FC1004 family. | Apply FC-specific signature and select strobe policy, subject to board qualifiers. VA, FC. |
| MD2 VA0, VA1, VA1.8 | FC1004/FF1004 family. | Same programmer-visible baseline with TMSS, population-dependent PSRAM and ASIC. Sega MD2 [VA0](https://consolemods.org/wiki/images/b/b5/Sega_Genesis_Model_2_VA0_Service_Manual.pdf) schematic, [VA1](https://consolemods.org/wiki/images/9/9e/Sega_Genesis_Model_2_VA1_Service_Manual.pdf) parts changes, VA. |
| MD2 VA2, VA2.3 | Toshiba T9N13BF/TC6158AF plus discrete FM. | TMSS family baseline; exact byte strobes and arbitration are unverified on Toshiba. VA. |
| MD2 VA3 | FC1004 or FF1004. | TMSS family baseline; identify ASIC before importing FC edge timings. VA. |
| MD2 VA4 | FJ3002, including the CPUs. | Common software-facing map with a distinct internal arbitration profile. No evidence here for pin timing equivalence with discrete ASICs. VA. |
| Nomad | FF1004 family, compact handheld. | Standalone cartridge profile with TMSS and no stock CD side connector. Use board options for region/disk straps. Timing and float/readback differences are unverified. VA and [Nomad board reproduction](https://github.com/RGBeter/SegaNomad_MAIN_ReproductionPCB), `single-source`. |
| CDX / Multi-Mega | FC1004 and integrated CD subsystem. | CD add-on decode always physically present. Cartridge/CD boot maps select the two external quadrants below. Exact gating and CDX-specific waits/version nibble remain unverified. VA, Mega CD manuals below, G `core/cd_hw/scd.c:1589-1635` for composition model. |
| Teradrive | MD1-like discrete MD side and IBM bus switch. | Version 0, `$A14000` is a gate for 286 access to MD hardware, not an MD VDP prerequisite. The two external quadrants can route to cart, expansion, PC memory or firmware. `$AE0000–$AE0003` bus switch, `$AF0000–$AFFFFF` PC I/O, `$B00000–$BFFFFF` PC memory aperture; some modes hide the PC windows. Z80 RAM is 16 KiB, VRAM is 128 KiB, and 68000 can run at 10 MHz in a switch mode. TD, `single-source` for the map/mode rules. |

### Open bus

At the sampling edge, resolve driven bits first. For a word of residue `R`,
an even byte uses `R >> 8` and an odd byte uses `R & $FF`. Keep a driven
mask with each target response. A hole with no acknowledge never produces a
read result. A 32-bit CPU result is made from two independently sampled
words. There is no per-instruction synthesized constant for this.

| Acknowledged read | Driven bits / result before byte selection | Evidence and default |
|---|---|---|
| Fully populated cartridge or work RAM | All requested lanes. An 8-bit cart or partially decoded mapper may leave one lane floating. | Sega pp. 4–5 and cartridge pinout, `official`. Device supplies mask. |
| Empty cartridge/expansion, `$A113xx`, unused I/O tail and unclaimed /TIME or /FDC | Baseline float on both lanes. | B `genesis.c:351-358,1580-1584,1881-1884`, G `mem68k.c:43-63`; CM §1 observes prefetched high half with zero low in the empty expansion range, board-specific. |
| `$A111xx` word or even byte | Replace D8 in residue with BUSACK value (0 when accessible, 1 otherwise). Odd byte is L residue. | G `mem68k.c:337-355`, J `bus.rs:469-476`, CM §2.2. G/J agree for other bits floating. CM's zero low byte remains a divergence. |
| `$A110xx`, `$A112xx` | Baseline float. | Sega p. 76 describes write-only registers. B uses RESET readback on D8. G and [Z80 §20 D-5](../../../crates/top-z80/src/lib.rs). |
| `$A0xxxx` when bridge denied | Both lanes float and there is no device side effect, including `$7Fxx` aliases. | CM §2.2, B `genesis.c:1494-1517`, [Z80 §17](../../../crates/top-z80/src/lib.rs). CM observes U residue and L = 0. B duplicates the selected residue byte for a word. Preserve the disagreement in the selected board policy. |
| Granted bridge to an undecoded Z80 byte | Z80 provides its own float value; baseline `$FF` per [Z80 §17](../../../crates/top-z80/src/lib.rs), duplicated for a word. | [U-0095](../../unknowns/U-0095-md-z80-open-bus-exact-byte.md), G `mem68k.c:153-160,170-173`. |
| VDP status; VDP debug/unused read | Status is `(status AND $03FF) OR (R AND $FC00)`. Debug/unused read is `R` on either word alias. | K and CM §1.1, `hw-measured` for prefetch residue and intermittent `$FFFF` on the VDP. |
| Z80 bank-window read with no driven byte, including work RAM reads | Z80-side profile float. Baseline `$FF`. Teradrive also has a reported 68000-side `$FFFF` float. | [Z80 §§14,17](../../../crates/top-z80/src/lib.rs), CM §2.3, [Teradrive float report](https://gendev.spritesmind.net/forum/viewtopic.php?p=36742), [U-0095](../../unknowns/U-0095-md-z80-open-bus-exact-byte.md). |

A deterministic fallback for baseline 68000 float is the last
completed **CPU prefetch** bus word, observed from the already completed
transaction. Never re-read the source address to get the residue, since the
underlying map may have changed or the read may have side effects. For a
physical bus-lane model, retain last driven values, driver and time per lane,
including other masters, with any pull-up and stuck bits defined by the board
profile. K's VDP tests identify prefetch and occasional pull-ups, but do
not calibrate decay time, other target masks, or the effect of every
interposed master. G and B approximate prefetch, J retains the last
read word with provisional byte updates (J `bus.rs:504-516`).
Power-on residue before any driver has acted is `unknown`; an undriven
`$FFFF` initialization for a trace is a profile choice, not a hardware
assertion. [U-0012](../../unknowns/U-0012-md-board-revision-fingerprint-behaviours.md)
and [U-0140](../../unknowns/U-0140-md-lane-residue-decay.md).

### Refresh and cartridge memory mode

Keep cartridge/expansion timing, 68000 work-RAM refresh, and VDP VRAM
refresh as three distinct mechanisms. The first two qualify CPU-bus
readiness. The third consumes VDP memory slots. In the table below,
`C` = one 68000 clock = 7 MCLK, `T` = one Z80 clock = 15 MCLK
([ADR-0002 §2](../../adr/0002-timebase-and-scheduling.md), [Z80 §10](../../../crates/top-z80/src/lib.rs)).

| Mechanism | Trigger and scope | Cost and limits |
|---|---|---|
| External window periodic delay | K measured a periodic event every 128 C (896 MCLK, 2688 ADR ticks) in the ROM timing experiment, with affected Z80-to-ROM reads. E identifies the cartridge/expansion window as the eligible region. Apply to qualified bus beats in `$000000–$7FFFFF`, including instruction fetches and Z80 bank reads, with overlap decided in the external-window timing profile. | +2 C (14 MCLK, 42 ticks) on a hit. A VDP port write crossing that time did not pay it in K. CPU internal clocks never constitute an external memory access. Start phase, precise collision window, how missed refreshes are consumed, and write/expansion variations need pin traces. K “The bus system” and note 1, E, B Trac #24. |
| 68000 work-RAM refresh | Separate refresh sequence, affecting addressed RAM throughout `$E00000–$FFFFFF`. E observed alignment-dependent waits. | 0–3 C (0–21 MCLK, 0–63 ticks), as observed by E. No verified period or pulse length across the target boards. The approximately 120 C suggestion in E is a reader's estimate, and the 128 C cart period cannot substitute for it. |
| VDP VRAM refresh | [VDP slot schedule](vdp.md#slot-schedule) governs this independently of CPU RAM and cart signals. | No blanket 68000 penalty. During external-source DMA the VDP skips source opportunities at its own VRAM refresh and the following slot. K saw no separate periodic CPU-type penalty during DMA. Exact interaction with board refresh remains [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md); count of inactive refresh slots is [U-0114](../../unknowns/U-0114-md-vdp-inactive-line-sixth-refresh.md). K, [VDP DMA](vdp.md#dma). |

The observed +2 is a CPU wait cost, not a measured refresh pin pulse width.
Kabuto's measured sentence is that every 128 cycles the next bus access
is slowed by 2, including a Z80 ROM read that is that access, and that a
68000 write to a VDP port does not pay when it is the access that hits
the event. He does not say the penalty is limited to a beat whose
half-open `[grant, nominal end)` contains the epoch boundary, and he
does not say a gap with no access drops the charge. Whether a skipped
VDP write consumes the event, and whether an idle gap expires it or
defers it to the next qualified access, stay in
[U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md).

A lockstep profile may still name a half-open crossing test that expires
a gap. That profile is stricter than the measured sentence. Tag it
`unknown`, not `hw-measured`, and say so in the trace
([U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md),
[U-0059](../../unknowns/U-0059-all-same-edge-grants-reset-phase.md)).
Do not ship it as the hardware rule. BlastEm's counter skips the penalty
on VDP accesses and on the whole I/O chunk, which includes the Z80
aperture, and it adds the stolen clocks back into the counter. jgenesis
charges from the instruction PC's region and resets the counter while
the VDP owns the bus. Neither is the per-beat rule above.

A work-RAM model requires its own period, phase and phase-to-wait function
as inputs. An unmeasured RAM profile has no claimed cycle-accurate
refresh behavior. Save the independent phases when models supply them.

`$A11000` D8 controls a development cartridge memory mode per Sega p. 76.
Baseline power-on is ROM mode as a profile assumption. K note 3 cites
roughly one-third 68000 throughput on an unspecified early board with
the mode enabled, and no observed effect on K's VA6. No verified formula
links this bit to the +2 ROM wait window or to the separate work-RAM
wait. Expose it as a board latch where supported. [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md).

### VDP external-source DMA and the 68000

1. When the second VDP command word **takes effect** and arms
   external-source DMA, publish a VDP request for the main bus. The
   triggering 68000 beat may still occupy the bus. The 68000 completes its
   granted cycle (including any RMW reservation), signals /BG, and the
   recipient takes ownership only once the bus can be acquired and /BGACK
   is asserted. Motorola MC68000UM §5.2, [68000 §3.1](../../../crates/top-m68000/src/engine.rs), and the
   VDP's participation in FC `fc1004.c:168-184`. `official` for CPU
   protocol, `single-source` for the die-model inference.
2. While the VDP owns the bus, no new 68000 beat starts. Treat this as
   denied arbitration, with the CPU and VDP clocks still advancing.
   The VDP holds the reservation across gaps between source beats.
   The source read is one 16-bit transfer at the eligible VDP source
   slot. Apply the source's decode and data policy, including add-on
   routing. It is a VDP-master transfer and does not inherit the four-clock
   68000 instruction bus cycle. Source increment, queue admission and
   destination commits follow [VDP DMA](vdp.md#dma). Sega DMA section
   (`official` for takeover); K “The bus system” and “DMA speed”,
   [VDP claim 6](vdp.md#claims-citations-and-confidence) (`hw-measured` for observed stall and release).
3. Release the reservation when the last source word is admitted to the
   FIFO and the length reaches zero, plus any measured release handoff.
   The CPU's next request can proceed after the bus release and its
   own clock alignment, although the FIFO can still contain data. VDP
   fill and copy do not reserve the main bus; any CPU access to an
   unready VDP port still waits at that port. Sega pp. 37–42, K DMA
   speed (`hw-measured`).
4. If a Z80 external access comes while DMA owns the bus, or while
   a granted CPU VDP beat waits on FIFO/data readiness, leave the
   Z80 request pending. Z80 private work can run until it reaches
   such a beat. Complete the pending access after release with normal
   bridge costs, exactly once. K and [Z80 §14.4](../../../crates/top-z80/src/lib.rs) B-07,
   G `memz80.c:95-112`, J `timing.rs:137-166`. K's rare corruption
   report for RAM-source DMA versus Z80 ROM access is a lead, not
   part of the deterministic baseline
   ([U-0006](../../unknowns/U-0006-md-z80-banked-access-during-vdp-dma.md)).

Exact command effect to /BR, /BG to /BGACK, grant to first sample,
source data sampling within the slot, and final beat to CPU restart are
open. See [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md),
[U-0102](../../unknowns/U-0102-md-vdp-fifo-and-dma-startup-delay.md) and
[U-0120](../../unknowns/U-0120-all-bus-effect-edge.md). For the baseline,
post on command effect, grant at the first eligible cycle end and run
the [VDP slot profile](vdp.md#dma) from its own startup trigger, once.
Use the first eligible CPU edge on release. K's fast-path extra CPU cost
`2.4N + 5.6 C` and slow-path
`max(2.4N + 5.6, 4.7N − 6) C` for `N` source words are empirical
checks in the measured mode. These fits include startup and throughput. B and J reset their periodic refresh phase around DMA
(`genesis.c:1147-1153`, `timing.rs:117-127`); K's observation
during DMA establishes neither such a phase reset nor its absence.

### Z80 arbitration in both directions

**68000 → Z80.** A D8 BUSREQ write at effect publishes a line
transition. Read D8 = 1 until the Z80 grants, then 0 while the 68000
is allowed to access the aperture. Write D8 = 1 to request the
bus and 0 to release it. Write D8 = 0 to assert Z80 RESET and 1 to
release it ([Z80 §13](../../../crates/top-z80/src/lib.rs)). Per Zilog, the Z80 samples the
request at the last T of its current M-cycle and surrenders the bus
at the boundary. Once granted, no further Z80 bus cycle, refresh
or interrupt acknowledge starts until release. The baseline transition
at the M-cycle boundary follows [Z80 §13.2](../../../crates/top-z80/src/lib.rs); the board's request
synchronizer, grant visibility and release delay remain
[U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md).
Do not grant at the end of the whole instruction. Use D8 = 1 during
Z80 RESET for the baseline, even with BUSREQ asserted. The usable
access window is grant plus RESET released. For admitted accesses
charge one +1 C latency per bridge beat, making it 5 C (35 MCLK,
105 ticks). Denied accesses float/discard under the baseline. Drive
neither a Z80 memory side effect nor a fiction that an aperture
access automatically waits for BUSACK. Sega p. 76, Zilog User Manual
Fig. 8 (`official`), CM §2.2, G `mem68k.c:141-224`, J
`timing.rs:170-174`, [Z80 §§13,16](../../../crates/top-z80/src/lib.rs). B
`genesis.c:1494-1497` charges +1 C on denied reads too, so exact
denied access timing is open. On cold reset the Z80 and YM are held
reset, request deasserted, bank zero and Z80 RAM unspecified. Reset
control while running preserves the bank and RAM in the baseline
([Z80 §§16,18](../../../crates/top-z80/src/lib.rs), [U-0010](../../unknowns/U-0010-md-power-on-undefined-state.md)).
See [U-0097](../../unknowns/U-0097-md-busreq-misuse-on-hardware.md)
for real hardware effects of contention or illegal sequences.

**Z80 → 68000.** A Z80 memory beat in `$8000–$FFFF` presents
`(bank × $8000) + (Z80 address AND $7FFF)` on the main bus. The
direct Z80 `$7F00–$7F1F` path also arbitrates for the main bus and
maps to the corresponding VDP offsets. At the granted beat, use byte
address parity to select a lane. For a write, the bridge reproduces
the byte as needed by the target, including the duplicated VDP data/
control word. Work RAM writes use the selected lane; work RAM reads
give Z80 open bus in the baseline. A banked access whose main-bus
address falls in `$A00000–$A0FFFF` must not recurse into this bridge.
The baseline is an open wait: the Z80 does not complete the beat.
That is the [Z80 D-6](../../../crates/top-z80/src/lib.rs) mandate, `single-source` from G's bank
lockup handlers (`genesis.c:79-87`). It is not a Charles MacDonald
measurement. CM's lockup note is a 68000 access of `$A07F00–$A07FFF`
(and the bit-15 mirror) while the sound bus is granted. J returns
`$FF` and records that the access should lock. B returns `$00` on an
unhandled bank read and drops the write. If a board measurement shows
a completed read, follow that value and retire the open wait. The
Z80's local RAM, normal YM and bank-latch accesses stay on the sound
bus. Sega pp. 78–79, CM §2.3, [Z80 §§11–14,17](../../../crates/top-z80/src/lib.rs),
G `memz80.c:95-112,115-204`, G `genesis.c:101-113`.
Use the Z80 spec's float policy for the sound bus.

K's phase experiment (note 1) provides a candidate timing oracle for
a Z80 **ROM read**. A nearly started 68000 beat (within 2 C in the
tested loop) or one in progress finishes first. Let `a` be that
remaining time in C, 1–4 C or up to 6 C with refresh. K reports 3 C
between end and bus grant and another 2 C to read, with `b = 2 C`
on a refresh-affected Z80 ROM read and 0 otherwise. With `s` in
MCLK (0–6), the lead of the Z80 request over the corresponding 68000
clock edge, the reported integer fits are:

- `d = a + 3 + b + 2`, units C.
- `Z80 extra T = floor((7d + 4 − s) / 15)`.
- `68000 extra C = floor((15 × Z80 extra T + s + 46) / 7) − a`.

The constants 4 and 46 here are in MCLK. They belong to the fit and
do not separately define read/effect or release edges. The 68000
extra term includes a refresh stretching the Z80 read, while `a`
already includes any refresh incurred by its own earlier beat.
K reports 2–5 extra T, about 3.3 T average, and about 11 C average
on the 68000. Read/write equivalence is recalled rather than
measured across targets. The idle-CPU case and a full RMW sequence are
outside the stated `a` domain. These numbers are `hw-measured` for
the reported run and do not establish a per-board timetable.
[U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md).

For baseline lockstep follow [Z80 §14.3](../../../crates/top-z80/src/lib.rs): keep the +3 T
(45 MCLK, 135 ticks) surcharge on both reads and writes. Select
one 68000 stall profile within the documented 56–68 MCLK spread
to compare against that model. The concrete main-bus overlap here
is 56 MCLK (8 C, 168 ticks), matching B
`genesis.c:1270-1274,1794-1798,1832-1836`. BlastEm marks those eight
clocks as an estimate of the gap between 68000 /BG low and Z80 /MREQ
high, and says a new capture is still required. It is a
`single-source` fallback. Kabuto's measured average on the tested
board is about 11 C (77 MCLK). That average is not this baseline,
and 56 MCLK is not the length of the sound-bus reservation.

The two buses do not share one end. The Z80 keeps the sound bus
until that memory cycle retires. In the fixed model the enclosing
memory cycle, including the +3 T surcharge and excluding earlier
grant delay, is 6 T (90 MCLK). Releasing the sound bus at 56 MCLK
would present the sound bus as free in the middle of that cycle.
The main bus is reserved only for the overlap. [ADR-0002 §4.1](../../adr/0002-timebase-and-scheduling.md)
says a bridge occupies every bus it uses until one shared end unless
the bridge spec decides otherwise. This spec decides otherwise.
Sound-bus `end` is the Z80 memory-cycle retirement. Main-bus `end`
is the overlap end. The target's effect edge stays
[U-0120](../../unknowns/U-0120-all-bus-effect-edge.md). Do not copy
the ADR placeholder `effect = end` onto either resource as a
hardware claim. Do not add the 68000 stall to a CPU beat that has
already been held off by that same reservation. Do not charge the
phase oracle and the fixed surcharges together. When waiting behind
DMA, the period before the bridge grant belongs to DMA ownership,
with the Z80-side baseline surcharge still due after the wait. Put
the main-bus reservation at the start of the bridged portion of the
Z80 cycle. The time inside the 6 T after the main-bus overlap ends
is still that same memory cycle: no second transaction and no
repeated side effect. Keep ordinary Z80 clocks outside this memory
cycle unchanged. Trace the two ends separately. This split is model
policy under U-0005 and U-0120.

### Banked Z80 requests must retain their claim — 2026-12-09 amendment

Status: implementable research contract, awaiting independent review and a
separate implementing agent. Under [the emulator-baseline policy](../../process/CLEAN-ROOM.md#existing-emulators-are-the-baseline-owner-2026-12-09),
this section **supersedes the ordinary bank-access timing choice above**:
+3 T is the complete normal arbitration surcharge, not a surcharge after
an arbitrarily long search for a CPU-free bus slot. Its scope is the Z80
bank window's ordinary ROM/memory transfers; target-specific VDP readiness,
DMA ownership, unmapped lockups and local sound-bus decoding keep their
separate rules. The triggering evidence is the
Xevious PCM4 investigation.

Do not confuse the Z80 BUSREQ input at `$A11100` with the bridge's request
of the **68000** bus. Sega-SW91 §3 identifies the Z80 `$8000–$FFFF` window;
§5.1 describes BR/BG/BGACK and an I/O-related shortened-transfer hazard
(`official`). Motorola requires an externally requested handoff after the
current/already committed cycle, rather than a stream of new CPU cycles
(M-BR §§5.2.1–5.2.3, `official`). These support the ownership invariant;
the selected emulator timing below supplies the runnable baseline.

#### Source agreement and divergence

| Behavior | GPGX (BR-G) | BlastEm (BR-B) | Exodus (BR-X) | Adopted confidence |
|---|---|---|---|---|
| Ordinary ROM byte access gets serviced without repeatedly competing against future 68000 fetches | Synchronous byte handler; no CPU-free-slot polling | Synchronous byte handler; no CPU-free-slot polling | Assert BR, wait for BG, retain the claim until the transfer returns | `consensus` for service without starvation; no assertion that all three have identical subcycle placement |
| Each separate bank byte is a new transaction, including both reads of POP | Each byte invokes the access path | Each byte invokes the access path | Each byte asserts/releases BR; next access waits for prior BG release | `consensus` for no POP/burst coalescing |
| Z80 ordinary extra time | Fixed +3 T | Fixed +3 T | Returned BR/BG/target elapsed time, no fixed +3 T term | `single-source (BlastEm)` for the selected numerical profile; GPGX agrees with its Z80 term, Exodus differs |
| 68000 cost for that access | No explicit per-byte CPU steal in the ordinary ROM handler | +8 C (56 MCLK) per byte | CPU suspended while BG is asserted; elapsed line-handshake timing | `single-source (BlastEm)` for the selected numerical profile |
| External-source VDP DMA blocks a pending bank access until release | Wait to DMA end, carrying pending wait across slices | Wait while the main bus is busy, including VDP blocking | Wait for the VDP request to be released, then obtain BG | `consensus` for deferred completion without dropping the pending access; exact release phase follows the existing VDP profile |

BlastEm is selected for the **numerical bank-access model**: it explicitly
accounts for both CPUs and has bounded per-byte service. GPGX corroborates
its Z80 cost but omits the corresponding ordinary-ROM CPU steal. The
inspected Exodus bridge describes ownership more explicitly, but its CPU
applies BR at instruction-step boundaries and adds no fixed bridge turnaround;
its timing is not a more detailed per-M-cycle oracle here (BR-X, M68000
lines 643–680, 999–1025 and 1671–1696). This choice is component-specific,
not a global accuracy ranking. All three are recorded rather than treating
the fixed +3 T as silicon truth.

#### Required contract for the implementing agent

1. **Admission and ownership.** A Z80 bank byte request retains its claim
   until serviced or explicitly cancelled by the existing reset policy.
   Once the permitted current/committed 68000 beat has completed, do not
   admit repeated later CPU beats before servicing that same request.
   A clock-grid rounding step cannot withdraw the claim. Use BR-X for the
   ownership ordering, BR-G/BR-B for the bounded normal service, and M-BR
   for current-cycle completion (`consensus` ownership outcome; the selected
   fixed timing remains `single-source (BlastEm)`).
   Committed IACK, RESET-pin and TAS cycles finish before handoff; their
   remaining time is a wait outside +3 T (M-BR §§5.2.1–5.2.3, `official`
   committed-cycle ordering; selected timing `single-source (BlastEm)`).
2. **Z80 cost.** With no VDP-owned/blocked-bus interval, charge exactly
   **3 extra T per bank byte**, in addition to that byte's ordinary Z80
   M-cycle. A 3-T memory cycle therefore consumes 6 T: 90 MCLK, 270 MD
   reference ticks. Normal 68000 traffic and the rounding of its handoff
   are included in this fixed surcharge. Do not first stall the Z80 behind
   an arbitrary succession of CPU beats and then add another 3 T. Do not
   add Kabuto's fit, an independent average-refresh surcharge, or an extra
   adjacent-read penalty on top (`single-source (BlastEm)`, BR-B
   1786–1798 and 1824–1836; GPGX agrees on +3 T in BR-G 111–112).
3. **68000 cost.** Account for exactly **8 additional C per serviced bank
   byte**, i.e. 56 MCLK / 168 reference ticks, once. This is lost CPU
   execution budget, not an instruction for the Z80 to wait a further
   8 C. If a reservation already accounts for that same CPU exclusion,
   do not debit the CPU again. The current beat may finish; further CPU
   work resumes after the exclusion budget and any independently active
   VDP hold (`single-source (BlastEm)`, BR-B 1796–1798, 1834–1836).
4. **Separate accesses.** Release the bridge claim after each completed
   byte. The 68000 may reacquire between distinct accesses; do not retain
   ownership for a POP, a sample pair, a channel's block or a whole PCM
   loop. Both bytes pay their own 3 T / 8 C. No additional read-after-read
   cycle is selected: BlastEm marks that idea as a TODO, not behavior
   (`consensus` transaction boundaries, BR-G 143–155, BR-B 1786–1845,
   BR-X 648–707 and Z80 1461–1468; numerical terms as above).
5. **VDP hold.** Keep a request pending while external-source DMA or an
   already blocking VDP transaction prevents handoff. Count that elapsed
   blocking interval separately, then apply one normal bank-access charge.
   Do not lose, duplicate or corrupt the operation, and do not charge the
   same hold on both resumption and completion (`consensus` deferred DMA
   completion, BR-G 97–108 and VDP 745–800, BR-B 1075–1127/1790–1798,
   BR-X 626–645; blocked-port extension `single-source (BlastEm)`, BR-B
   1115–1127). Ordinary ROM fetch pressure is not this exceptional hold.
6. **Integration and replay.** Preserve target-effect ordering and
   non-overlapping physical bus beats while projecting these CPU budgets.
   Sound/main reservation ends need not coincide. The fixed costs above
   are elapsed-work accounting constraints, not evidence that BR, data
   sampling and bus release are one electrical edge. The current deterministic
   data-edge profile remains the implementation projection; no new
   pin-level refinement is required for this fix. Save/restore, arbitrary
   run partitioning and replay must retain the pending claim and both CPU
   budgets without a repeated transfer. This is project integration policy,
   not a claim about a new hardware measurement.

The [remaining U-0005 questions](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md)
cover silicon confirmation and future phase refinements. They do not defer
this contract or leave a timing option for the implementer to guess. In
particular, Kabuto's 2–5 T / approximately 3.3 T and 11 C observations
remain `hw-measured` for his MD1 workload (K, bus section and note 1);
they are not constants to add to the selected emulator profile.

Required media-free regressions: continuous 68000 NOP fetches must not
starve the pending bank request; STOP and busy-CPU versions of the same
Z80 driver must retain the selected ordinary byte cost; each POP byte must
be charged separately; 68000 progress must show one 8-C debit per access.
Include DMA, reset/BUSREQ, save/restore, split-run and unchanged local-Z80
cycle checks. The authored 214-T/four-read DAC loop in the research report
must have 226 T between writes without VDP holds under the selected fixed
profile; its expected 15,838.7 writes/sec is a **model golden**, not a
hardware test result. Do not tune a driver-specific rate.

Changes to this shared runtime must run the legacy and native instruction
campaigns in MD shared-path recovery:
cumulative legacy at most +1.10% against `f287f647`, native MD/PBC/Mode 1
at most +1%. The code is written by a different agent from this prose
contract; none of the reference code is an implementation template.

#### 32X palette waits and bank handoff

The blocked-port rule in item 5 includes a 68000 access to the 32X
palette that has to wait for palette availability (PEN). Keep the
pending bank claim. Start its normal byte budget at the later of the
request and the first sound clock at or after the blocked beat ends.
Retain that release across scheduler cuts, even if the 68000 receipt
has already retired. Apply it both when the extended end is known at
grant (cooperative Play) and when the device resolves an open wait
(serial Exact). An ordinary palette access without a PEN wait keeps
normal handoff timing. Preserve the separate 8 C exclusion, any later
cartridge wait and the requirement that effect and sample follow grant.

Evidence comes from **single-source (ares)** at
`99a40a48677075c4b6b120ef69c656fe48fbed98`,
`ares/md/m32x/io-external.cpp:161–168,374–382` (68000 waits for the
palette), `ares/md/cpu/cpu.cpp:62–83` (CPU waits advance time and check
the sound CPU) and `ares/md/apu/bus.cpp:35–55,58–78` (external access
waits for bus ownership, with a separate CPU debit). See the
32X boundary design.
The release projection is Tower integration policy under items 2–6.
ares does not prescribe Tower's clock rounding or its 8 C debit.

### External responder hooks

- **Cartridge.** A target sees /CE0, address, direction, byte
  enables and write data when selected. /TIME is a separate
  page select at `$A13000–$A130FF`; pass the bus lanes and
  direction so a mapper can implement its own register width.
  A cartridge can also provide /DTACK for an address it decodes
  outside base-owned ranges. Gated /CE0 and cart presence are
  separate signals. Map changes become visible at effect and
  invalidate posted transactions. FC `arbiter.c:260-280,491-492`,
  `tmss.c:54-64`, [connector discussion](https://gendev.spritesmind.net/forum/viewtopic.php?t=3200)
  (`single-source`), Sega main board schematic (VA, `official`).
- **Mega CD.** Expose the two external quadrants, cartridge
  presence and /DISK, and the /FDC control page. With CD boot (no
  booting cart), CD fills the lower quadrant and the cart slot
  selects in the upper quadrant. With cartridge boot (Mode 1),
  the cart is low and the CD windows move by `$400000`. Selection
  does not by itself mean that each address in the quadrant
  drives a word. The CD side owns BIOS/PRG/Word RAM decode and
  readiness and all gate-array register semantics. See Sega
  [Mega CD Hardware Manual v1.0](https://segaretro.org/images/5/51/Mega-CD_Hardware_Manual.pdf)
  main-CPU address map (`official`), G
  `core/cd_hw/scd.c:1589-1635` (`single-source` for mode selection),
  and [U-0021](../../unknowns/U-0021-mcd-gate-array-wordram-asic-timing.md).
  A CD backup RAM cartridge still follows the cart provider's
  own lane and decode rules. Treat simultaneous 32X/CD selection
  as composition decode before applying any bare-board hole rule.
- **32X.** On power-on ADEN = 0. The base cartridge map is used,
  with the 32X adapter's own vector/boot path and `MARS` ID at
  `$A130EC–$A130EF` on /TIME. After ADEN, delegate 32X
  register selection (`$A151xx–$A153xx`), frame-buffer windows
  (`$840000–$87FFFF`), and cart routing to the adapter.
  With RV = 1 the source cart is accessible in
  `$000100–$3FFFFF`, including for MD VDP DMA; with RV = 0
  access uses fixed `$880000–$8FFFFF` and banked
  `$900000–$9FFFFF`. The enabled vector prefix is supplied
  by the adapter. The adapter supplies drive/ack/readiness for
  its selections, including SH-2 contention. The MD bus must
  still treat a waiting adapter transaction as one in-flight beat.
  The adapter also has its own cartridge refresh-output control
  (Sega 32X Hardware Manual §3.2, “Refresh Signal Output to Cartridge”).
  Sega 32X Hardware Manual §3.1 Fig. 3.1 and “ROM Access When
  Using the 32X”, pp. 13–15, 32X US archive edition
  (`official`), J `bus.rs:411-448,481-497`.
  See [U-0053](../../unknowns/U-0053-x32-z80-busreq-through-32x.md)
  for BUSREQ with an adapter.

### Scheduler-facing rules

The following is a transaction contract for [ADR-0002 §§3–4](../../adr/0002-timebase-and-scheduling.md).
Resource names here describe scope. Tick conversions are exact on the MD
timebase (three ticks per MCLK). Boundary conventions are scheduler policy
when a corresponding pin edge is `unknown`.

| Resource | Masters and observers | Rule |
|---|---|---|
| Main bus | 68000, VDP source DMA, Z80 external bridge, attached external bus masters where applicable | Exclusive reservation. An active beat, or RMW sequence holding /AS, finishes before handoff. DMA owns a reservation across beats. Queue a blocked Z80 transfer without touching the target. |
| Sound bus | Z80 local beats, 68000-to-Z80 bridge, Z80-to-main bridge | Exclusive. A Z80-to-main bridge keeps the sound bus until the Z80 memory cycle retires and holds the main bus only for the overlap. The grant is one compound transaction with two ends. A 68000-to-Z80 bridge occupies the sound bus for the admitted beat (baseline 5 C) and does not take the main bus. Keep a blocked Z80's private sequence suspended at the requesting memory cycle. BUSREQ/BUSACK and RESET stay separately observable. |
| VDP ports/FIFO | 68000, Z80 bridge, VDP source DMA, internal VDP FIFO consumer | The port transaction waits while its condition is false; the VDP still advances and resolves readiness. Port FIFO admission and later destination commit are distinct effects. |
| External selects and board state | 68000, VDP source DMA, Z80 bridge, cart/adapter/expansion providers | A /CE0, TMSS, /TIME, /FDC, or bank-map change is visible at effect. Map epoch changes invalidate pending decode. Store source provider, driven mask and residue state needed for the particular transaction. |
| Refresh state | Main-bus decoder, Z80 bridge, external/PSRAM timing logic; VDP schedule for its separate refresh | Qualify stretch by the beat's target and the applicable phase. Whether the external-window and work-RAM phases keep running, freeze, or reset while the VDP owns the bus is a profile input under [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md). B and J reset their periodic counter around DMA. K's DMA notes settle neither a reset nor its absence. Do not treat "timers stay live" as the hardware rule. Serialize the chosen phases and any held ownership state. |

The effect classes are scheduler policy ([ADR-0008](../../adr/0008-effect-lookahead.md)).
Every RAM access uses the storage path. ROM-only cartridge reads and internal
firmware samples use the same path. Mapper, save, I/O and VDP register accesses
use the general effect path.

| Backing object | Access rule | Storage effect |
|---|---|---|
| Work RAM, cartridge byte storage, TMSS ROM | Main bus witnesses each effect, including a bridged cycle or DMA beat | Fixed read or RAM store |
| Z80 RAM and its mirrors | Sound bus witnesses each effect, including a 68000 aperture access | Fixed read or RAM store |
| 68000 bus residue | Private on the CPU-only board. Shared between the 68000 and the main bus where VDP source DMA can merge it into a partially driven word | A 68000 fetch updates the latch. Partial reads consume it |
| Ownership, reset, bank and device registers | Open | Other |

- **Request → grant.** A posted beat carries address, direction, width,
  data and lane mask. A bridge posts one compound transaction. Its
  two resource ends may differ, as specified for the Z80-to-main
  bridge. Both reservations cover the effect edge (ADR-0008 §2.2). A
  blocked request occupies neither main-bus grant position nor target
  state. Decode again on a map epoch change before grant. A CPU core's
  open DTACK wait, in contrast, already occupies its granted resources.
  Apply priority from committed owner/request-line state and the bus
  handshake. Same-edge arbitration among newly eligible external
  masters defaults to ADR policy under
  [U-0059](../../unknowns/U-0059-all-same-edge-grants-reset-phase.md).
- **Grant → effect → end.** Latch the decoded target at grant. Costs are
  per beat, in that master's units. Four-clock 68000 baseline is 84
  ticks, +1 C is 21 ticks, +2 C is 42 ticks, and a Z80 T is 45 ticks
  (three T = 135 ticks for a normal Z80 memory cycle). A VDP source
  beat uses the source slot and its ready event. On an open wait,
  schedule effect/end only once the readiness transition allows it.
  Sample and apply side effects once. Where no earlier edge is
  measured, the scheduler may use the ADR placeholder `effect = end`.
  That placeholder is not a hardware claim, and a compound bridge
  does not force both resources to share it. The pin edge is
  [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md). Tick
  representability is
  [U-0122](../../unknowns/U-0122-all-tick-half-period-div7-div15.md).
  Keep a granted cycle across a save cut,
  including an indefinitely waiting beat.
- **Scheduler lead declarations.** [ADR-0009 §§2.1, 2.6–2.7](../../adr/0009-start-rule.md)
  uses the placeholder timing above as a grant-to-effect lower bound
  for reset, BUSREQ and interrupt dependencies. A 68000 control beat
  takes at least four clocks at the board cost, and a Z80 bridge beat
  reaches its effect after three physical Z80 clocks. A BUSACK release
  can follow the Z80's asynchronous decision at the same edge (zero lead).
  The engines receive BUSREQ, INT and IPL by value, and MD supplies a
  constant low Z80 NMI. Reset decisions
  use the receiving record at their decision edge. VDP scheduling
  supplies an observer-independent deadline for line and wait changes.
- **Line effects and reset.** Publish BUSREQ/RESET/TMSS map changes
  at the enclosing beat's effect. Sample BUSACK via the arbiter's
  committed state under the ADR instant law. Align release/resume
  to the receiving master clock. Apply device reset scope from the
  CPU and Z80 specs. Reset crossing a granted beat's effect remains
  [U-0123](../../unknowns/U-0123-all-reset-between-grant-and-effect.md);
  follow the ADR default for an already scheduled effect. A hung
  cycle has no scheduled effect to apply. Work RAM and open bus power-on
  contents are unspecified under
  [U-0010](../../unknowns/U-0010-md-power-on-undefined-state.md).

## Divergences

| Behavior | Sources | S28 treatment |
|---|---|---|
| Permission map versus electrical aliases | Sega pp. 4–10 designate work RAM only at `$FF0000–$FFFFFF` and prohibit many VDP aliases. CM §1 measures work-RAM aliases and the VDP mask, including HV aliases. G/B largely agree. J `bus.rs:499-501` only routes the canonical 32 VDP bytes. Sega's *Technical Bulletins*, “SUPER TARGET /C 19” (`official`), warn that development hardware can acknowledge some accesses that hang on retail. | Use the measured retail aliases. The VDP spec's conservative canonical port list is expanded here where CM documents the mirrors. Preserve a test for each low and high ignored address bit and each forbidden bit. |
| Odd/even I/O and I/O tail | IO's /LWR explanation and FC `iochip.c:355-379` support odd byte/word writes. B `genesis.c:1354-1390,1440-1459` and J `bus.rs:589-592` accept even byte writes in the modeled I/O registers. IO proposes A5–A7 aliases but explicitly leaves them unverified; FC and G gate them off. | Ignore even writes and float the tail for the baseline. Test discrete I/O before promoting the tail decode to a board-wide rule. |
| ROM, expansion, control and bridge float | CM §§1, 2.2 observed a zero low byte on some reads. K observed a full prefetch word or pull-ups on VDP unused reads. B uses prefetch (and duplicates the byte on a denied bridge word). G generally uses prefetch with D8 inserted on BUSACK, while J retains the last read value. | Use per-target masks and a profile residue source, with a prefetch fallback. Carry the CM masks as measurement candidates for the relevant regions, independently of VDP. |
| /DTACK and holes | CM observed bare `$800000–$9FFFFF` hangs; IO reports that `$B00000–$BFFFFF` hangs without a responder. J returns open data for many unmatched addresses and accepts wider /FDC and /TIME ranges. B/G model more holes as lockups and FC provides 256-byte /FDC and /TIME selects. | Open wait for the explicit bare-board holes. A cartridge or adapter can change the result. A dev-unit acknowledge cannot qualify as retail evidence. |
| External and RAM refresh | K measures +2 C per qualified 128 C event in the ROM experiment; E observes separate 0–3 C RAM waits. B `genesis.c:520-568,1147-1153` approximates many cycles globally and skips VDP accesses. G's current `core/m68k/m68kcpu.c:302-307,396-397` approximates at an instruction boundary, even though reference 407 originally describes it as absent. J `timing.rs:97-129` applies +2 C external/+3 C RAM from one approximate timer and PC region. | Qualify per bus beat and carry independent timers. Keep actual phase and RAM period open. |
| Z80 bridge timing and arbitration | K's ROM case yields 2–5 T and about 11 C average. [Z80 §14.3](../../../crates/top-z80/src/lib.rs) describes fixed +3 T plus a 56–68 MCLK 68000 stall. B uses 56 MCLK as an estimated main-bus overlap and says a new capture is required. ares uses 68 (the Z80 spec's pinned reference). J uses seven 10-C and three 9-C costs per ten accesses. G models +3 T with no explicit reciprocal 68000 surcharge. B skips the normal +3 T on direct `$7Fxx` writes. | For ordinary bank bytes use the 2026-12-09 contract: +3 T includes normal arbitration and the 68000 loses exactly 8 C once, `single-source (BlastEm)`. Do not add a CPU-free-slot search before that cost. Preserve separate bus ends; direct `$7Fxx` target behavior remains under its existing rule. K's phase fit is follow-up confirmation, not an extra charge. |
| Z80 RESET, BUSACK and denied accesses | Sega p. 76 says the 68000 has access to the Z80 bus at power-on. CM §2.2 observes RESET held and readback 1. G requires requested plus RESET released. B models RESET readback and release delay and charges +1 C to denied reads. [Z80 §§13,16,20](../../../crates/top-z80/src/lib.rs) describe these competing models. | Follow the Z80 spec's reset-released grant and delayed acknowledgment. Leave the in-reset edge and denied latency open. |
| Reserve main bus versus holding /DTACK | [Z80 §14.4](../../../crates/top-z80/src/lib.rs) describes DMA as halting the 68000 by DTACK. The [68000 arbitration protocol](../../../crates/top-m68000/src/lib.rs) and [VDP DMA spec](vdp.md#dma) specify VDP ownership via /BR and /BGACK. DTACK applies to a separately granted port beat that is waiting for the VDP. | Model ownership and port readiness separately. Both make the 68000 pause, and both can delay a Z80 bridge request. |
| DMA first and last edges | [VDP DMA](vdp.md#dma) records 3 startup slots in B (with a capture estimate of 4) and an ares preload of 7. K's slow fit and residue of final FIFO entries constrain effective ownership duration, but do not time each pin edge. K observed equal ROM/RAM transfer rates for the tested case. | Adopt the VDP spec's provisional 3-slot startup and source-slot selection. Finish CPU reservation at final input, subject to the unknown release offset. |
| TMSS signature/selector | B accepts signature byte writes and reads signature words. G uses word signature writes, lock by signature comparison and boot-select readback. FC models both strobes for signature, independent ROM select, and region-qualified CPU reset output. VA5 shows version nibble 1 on a board with a hanging select register. B maps a broader overlay than G's initial 64 KiB mapped region (`genesis.c:428-443`). | Key by board, strobe and boot mode. FC overlay and reset gating are model evidence only. Do not infer byte-write acceptance, register readback, or automatic re-lock from the conventional unlock sequence. |
| VDP special writes and read mask | CM §1.1 describes `$18/$1A` writes as inert and `$1C/$1E` as affecting internal state. B `genesis.c:1130-1145,1158-1161` treats the former as debug selection and feeds zero to PSG on an even byte write. [VDP address map](vdp.md#address-map) and CM say an even PSG byte write has no effect. | Preserve the VDP spec's PSG write rule and use CM's observed default for debug/unused access. Debug select/byte handling requires a board trace. |

## Open questions

- [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md)
  tracks RAM refresh period, external-window phase, bridge costs, ownership
  priority, and overlap with DMA.
- [U-0006](../../unknowns/U-0006-md-z80-banked-access-during-vdp-dma.md)
  tracks DMA/Z80 handoff and the corruption report.
- [U-0011](../../unknowns/U-0011-md-tmss-per-revision-lockout.md),
  [U-0012](../../unknowns/U-0012-md-board-revision-fingerprint-behaviours.md)
  and [U-0095](../../unknowns/U-0095-md-z80-open-bus-exact-byte.md)
  track board variants and the Z80 float byte.
- [U-0102](../../unknowns/U-0102-md-vdp-fifo-and-dma-startup-delay.md)
  and [U-0114](../../unknowns/U-0114-md-vdp-inactive-line-sixth-refresh.md)
  track VDP slot delays and inactive refresh. The effect, clock-grid and
  reset cut questions are [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md),
  [U-0122](../../unknowns/U-0122-all-tick-half-period-div7-div15.md) and
  [U-0123](../../unknowns/U-0123-all-reset-between-grant-and-effect.md).

## Test plan

Existing programs and vectors are listed by name only. See the
test-ROM census §§1, 2, 3 and 6.
No existing public board sweep in that census establishes a golden
for the whole shared bus. Capture clocks, driven lane masks, data,
direction, request/grant/effect/end, and board/region/ASIC revision for
every physical timing test. Split replay at each edge and compare
transaction traces under ADR-0002.

| Behavior | Existing test or self-measuring probe | Assertion and confidence |
|---|---|---|
| CPU width, strobes, alignment, waits, RMW ownership | SingleStepTests/680x0 for instruction bus order. Add a scripted board fixture that withholds DTACK for 0, 1, 2 or indefinitely and requests ownership during RMW. | Verify transfer ordering, alignment exceptions and 4/5/6-clock geometry. The open wait does not retire. CPU protocol `official`; vectors do not determine a retail board's responder map. |
| Full address decode, absent/present external targets and mirrors | New decode ROM with a hardware reset/timeout harness. Sweep each table boundary, VDP mask bit and byte parity for reads/writes. Inside work-RAM aliases complement sentinel words; for I/O/VDP mirrors use a visible writable register or side effect. | Distinguish return, ignored write and no acknowledge. Run independently per board and composition. Need logic analyzer or external watchdog because a hung 68000 cannot print the result. CM baseline `hw-measured`; unprobed board edges `unknown`. |
| Lane masks and open bus | New probe uses different high/low values in the next prefetched word, the last data read, and an interposed Z80 transfer. Vary idle interval and sample even, odd and word accesses at each float/mixed entry. | Reproduce VDP's ordinary prefetch and occasional pull-up observations, BUSACK D8 overlay, and discriminate between zero-low, prefetch and physical latch. K/CM `hw-measured`, per-board masks `unknown`. |
| Version, memory mode and TMSS | New board fingerprint with region/disk straps; separate boots for unlocked/locked, correct/wrong signature, word/two-byte writes, signature/selector readback and returns to firmware overlay. Use an instrumented synthetic cartridge and test jump destinations at successive 2 KiB boundaries. Run fixed ROM/RAM timing loops with D8 clear/set. | Identify version independently of lock circuitry. Capture /RESET, /DTACK, /CE0 and address/data around the first VDP access. Nomad/CDX/VA5 and raw latch state `unknown`, documented version bits/unlock procedure `official`. |
| Cartridge/expansion and RAM refresh | `test_inst_speed` and Sik's `68kbench` are supplementary published baselines from E (reported hardware values `88AD/88AE` for the latter). New probe repeats matched instruction fetch/data loops independently in cart, expansion and RAM, phase-sweeps reads and writes, and inserts VDP or idle intervals at the due edge. Record /AS, /DTACK, memory strobes and MCLK. | Detect the external +2 C/128 C pattern and whether missed windows expire; derive a separate RAM period and phase histogram, checking E's 0–3 C observation. Existing tests set aggregate checks only. |
| DMA start, release, VDP wait and bus stealing | Nemesis VDP FIFO Testing (census §2.1), plus direct-colour DMA captures and Overdrive 2 (census §3). New probe sweeps transfer length, destination, source in ROM vs RAM, display state and command alignment; record /BR, /BG, /BGACK, /DTACK and first/last data strobes. | Verify CPU bus pause spans source delivery and ends while FIFO may still contain data. Validate against K's total fits where applicable, then distinguish 3/4/7 startup candidates and DMA vs VDP-port wait. Repeat with and without Z80 contenders. |
| CPU → Z80 bridge | Extend [Z80 E-2/E-4/E-6](../../../crates/top-z80/src/lib.rs). Sweep BUSREQ across the final T of M-cycles of varying length, poll D8, write the same aperture addresses before/during/after bus grant and reset. | Confirm reset gating, no instruction-length grant rounding, lane forwarding, one 5-C bridge beat per admitted byte/word under the provisional cost, bank and RAM retention. Record denied-cycle cost. |
| Z80 → main bus | Extend [Z80 E-1/E-5/E-7](../../../crates/top-z80/src/lib.rs). Sweep the 105-MCLK joint clock phase with repeated Z80 ROM reads and tagged 68000 bus activity, include valid `$7Fxx` writes, banked work RAM writes/readback, and run with DMA plus FIFO stalls. | Compare the K read-phase fit on comparable loops, separate a pending request from an owned beat, detect loss/corruption and time resumed completion. Own-aperture recursion test needs independent reset. Fixed stalls are model regressions. |
| 32X, Mega CD and combined routing | Mars Check Program and mcd-verificator (census §§2.5–2.6) for supported adapter and Mega CD tests. New synthetic test toggles ADEN/RV, probes `MARS`, traces both external quadrants and /CE0,/TIME,/FDC, and compares CD boot, cart boot, CDX integrated and combined configurations. | Verify selected responder and byte strobes, including expansion absent/present and reset-time selection. Register internals and CDX pin latency remain outside these base-bus assertions. |

## New unknowns

Filed from this spec. Refresh phase, the next-access versus gap rule,
and the two bridge ends stay in
[U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md)
and [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md). They are
not given new numbers.

- [U-0140](../../unknowns/U-0140-md-lane-residue-decay.md) — what
  drives, holds or pulls each lane on an acknowledged float, and which
  bits stick after which previous driver.
- [U-0141](../../unknowns/U-0141-md-asic-decode-dtack-edges.md) —
  discrete I/O tail mirrors, TMSS page tails, wrong-strobe termination,
  and zero-contention /DTACK sample offsets per ASIC.
- [U-0142](../../unknowns/U-0142-md-nomad-cdx-teradrive-bus-edges.md) —
  Nomad and CDX/Multi-Mega float, acknowledge and boot-window
  differences, and Teradrive mode-switch grant edges.

## Revision history

- **2026-12-09 — Codex research stage.** Added the pending bank-request
  ownership amendment, official CPU protocol evidence, measured/unknown
  boundaries and PCM4 investigation. Applied owner policy reference 599: pinned
  GPGX/BlastEm/Exodus source comparison and a selected implementable
  per-byte contract, replacing the initial open timing options. No runtime
  change; independent review and implementation remain required.

- **2026-11-30 — grok-4.7.** Independent review of the Codex draft at
  `6bcb506`. Verdict: revise before implementation. The address map,
  TMSS strobes, I/O width, DMA ownership and Kabuto's formulas were
  kept. Applied: the Z80-to-main bridge has two ends (sound bus for
  the memory cycle, main bus for the overlap only); Kabuto's refresh
  penalty is the next access, not a half-open crossing that expires a
  gap; refresh phase across DMA is a profile under U-0005; the
  admitted +1 C is emulator consensus, not a MacDonald measurement;
  a Z80 bank access to `$A0xxxx` is an open wait per Z80 D-6, and
  MacDonald's lockup note is the 68000 `$A07Fxx` case; BUSREQ and
  RESET write polarity is cross-referenced. Filed U-0140, U-0141 and
  U-0142. Detail is in
  `docs/research/reviews/spec-bus-review-grok.md`.
