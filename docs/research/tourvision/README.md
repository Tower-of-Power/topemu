<!-- SPDX-License-Identifier: MPL-2.0 -->
# TourVisión hardware research

- 2026-12-29 · Arcade driver proposal `tourvision` (V4) and `tourvision_v1` (V1)
- [Implementation plan and reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md)
- Targets the Spanish **TourVisión** four-slot, pay-for-time arcade platform built around NEC **PC Engine** silicon and an Intel/NEC **8085A + 8155** management controller.

Unlike a standalone arcade PCB that shares only a CPU family with a console, a TourVisión board literally wraps PC Engine console hardware (a stripped retail PCB on V1 and standard V4, or the same chipset soldered onto the motherboard on V4 integrated) inside a four-slot cartridge switcher and coin-timer controller. The player purchases seconds of play time rather than credits, selects among four installed games with the joystick, and on V4 receives automated title-screen navigation, per-slot bonus-time ("score") counters, and battery-backed credit retention.

## Evidence and limits

[Confidence policy](../../process/CLEAN-ROOM.md). **S1–S4** are `hw-measured` / real-PCB teardowns where System11 reports direct inspection and multimeter or EPROM tests, and `single-source` for reverse-engineered BIOS behaviour until corroborated independently. **M**, **P**, and **L** are `single-source (MAME)` at the pinned commit `7713cf7196a5f412c206117ce2c0d01320e5379f`, as MAME is the only major emulator carrying a TourVisión driver. Retail PC Engine silicon rules inherit the individual confidence levels of TopEmu's existing module specifications (**T**). Where PCB markings disagree with MAME defaults, the conflict is recorded in [§8](#8-known-unknowns) rather than silently resolved. No board, firmware, cartridge image, or reference emulator was executed for this study. Addresses, register offsets, and masks are hexadecimal unless stated otherwise.

## 1. Board revisions and clocks

**M 19–27, 46–100; S1.** Three physical motherboard revisions are documented:

| Revision | PC Engine hardware | Cartridge slots | Display and lamp drivers | Management BIOS | Status in M |
|---|---|---|---|---|---|
| **V1** | Stripped retail PC Engine PCB linked by ribbon/header pair | 4 plain HuCard-width slots, no Game ID pins | On motherboard (`ULN` array, segment drivers) | `VT-1.1`, `VT-2.0` (32 KiB 27C256; code ends at `077E`) | Marked non-working |
| **V4** | Stripped retail PC Engine PCB mounted as a sub-board | 4 wider 50-pin slots with 8-bit Game ID pins + bus buffers | Moved to external boards via `JP105` (16-pin) and `JP106` (14-pin) | `V4-40` through `V4-60` (32 KiB 27C256) | Primary driver |
| **V4 integrated** | `HuC6280A`, `HuC6270`, `HuC6260A`, RAM fitted directly on main PCB | 4 wider 50-pin Game ID slots | External via `JP105` / `JP106` | Same `V4-*` BIOS chips as standard V4 | Covered by V4 |

### Principal ICs on the V4 integrated PCB diagram

**M 46–100; S1.**

- **PC Engine side:** `HuC6280A` (CPU, MMU, timer, IRQ controller, 6-channel PSG), `HuC6270` (VDC), `HuC6260A` (VCE), `HSRM2264LM10` (8 KiB work RAM), two `HSRM20256LM12` (32 KiB × 2 = 64 KiB VRAM), `D74HCU04C` inverter, and `XT2`.
- **Management side:** `NEC D8085AHC` (8085A CPU), `NEC D8155HC` (256 B static RAM, 3 parallel ports, 14-bit timer), `NEC D4465C` (64 Kbit = 8 KiB CMOS static RAM IC), 32 KiB BIOS EPROM (`27C256`, location `IC29`), `BT1` (3.6 V 176 mAh NiCd rechargeable cell, part `3/GF170K` on inspected V4 boards), `PT` (push switch for power-up RAM clear), and `XT1`.
- **Support logic and connectors:** per-slot cartridge buffers (`74LS125`, `SN74F245N`, `74LS244N` — four sets for `JP1`–`JP4`), address decoders (`74LS138N`), latch (`SN74LS373N`), counters/dividers (`MC14017BCP`, `GD74LS393`), Schmitt triggers/gates (`T74LS14B1`, `MC14001BCP`, `TC4011BP`, `7407N`), `LM393N` comparator, `IC36 = ST NE555N` timer, `DIP 1` / `DIP 2` (two 8-position switches), `JP105` (16-pin marquee connector), `JP106` (14-pin control-panel time display connector), and `JP107` (2-pin reset/clear connector).

### Clocks and oscillator conflict

**M 91–99, 569–573; P 26, 78–103; T1–T3.** The board has two separate crystal oscillators (`XT1` and `XT2`), so the 8085A management domain and the PC Engine video/audio domain are asynchronous in hardware:

| Clock | Source / evidence | Nominal rate | Derived edges | Confidence |
|---|---|---:|---|---|
| `XT1` (8085A oscillator) | PCB marking `6144 KSS1H` (M 92, 569) | 6.144 MHz | 8085A internal T-state clock `÷2` = 3.072 MHz | `single-source (MAME)` |
| `D8155HC` timer input | Derived from BIOS counting 100 ticks/s (M 42–43, 571–572) | 192 kHz (`XT1 ÷ 32`) | Unverified divider; see [U-6251](../../unknowns/U-6251-tourvision-i8155-timer-clock.md) | `unknown` |
| `XT2` (PCB marking) | ASCII PCB survey `21.32825 MHz UNI 90-H` (M 97) | 21.32825 MHz | `÷3` = 7.109 MHz CPU, `÷6` = 3.555 MHz PSG, 59.64 Hz (262 lines) / 59.41 Hz (263 lines) | `single-source (MAME)` |
| `XT2` (MAME driver) | `pcecommn.h:26` retail NTSC constant | 21.477272 MHz | `÷3` = 7.159 MHz CPU, `÷6` = 3.580 MHz PSG, 60.05 Hz (262 lines) / 59.83 Hz (263 lines) | `consensus` for retail PCE; conflicts with PCB marking ([U-6250](../../unknowns/U-6250-tourvision-xt2-clock.md)) |

`21.32825 MHz` is 0.694% slower than retail NTSC `21.477272 MHz`. Confirming whether `XT2` is a genuine lower-frequency crystal, a typo in the PCB diagram, or a regional revision affects frame rate, PSG pitch, and exact grid choice.

## 2. Retail PC Engine baseline and delta

**P 63–103; T1–T4.** Every silicon block inside the PC Engine subsystem follows the retail PC Engine memory map and register contracts:

- `000000–0FFFFF` (pages `00–7F`): currently selected cartridge slot (`1 MiB` linear aperture routed through the motherboard slot switcher).
- `1F0000–1F1FFF`, mirrored through `1F7FFF` (pages `F8–FB`): 8 KiB work RAM (`HSRM2264LM10`).
- `1FE000–1FE3FF`: single `HuC6270` VDC (64 KiB VRAM via two `HSRM20256LM12` SRAMs, no second VDC or `HuC6202` VPC).
- `1FE400–1FE7FF`: `HuC6260` / `HuC6260A` VCE.
- `1FE800–1FEBFF`: on-chip 6-channel PSG (`HuC6280` / `HuC6280A`).
- `1FEC00–1FEFFF`: on-chip 7-bit timer.
- `1FF000–1FF3FF`: controller port — **replaced** by the TourVisión multiplexer/lockout circuit driven by the `D8155HC` (no retail consumer pad socket, no Memory Base 128, no mouse).
- `1FF400–1FF7FF`: IRQ controller (IRQ1 from VDC; timer internal; no CD-ROM² / IRQ2 source).
- `100000–10FFFF`, `1EE000–1EFFFF`, `1FF800–1FFFFF`: no CD-ROM², no `Tennokoe 2`, no backup RAM (`BRAM`), no Arcade Card, no `LaserActive` PAC.

The region strap returned on controller port bit 6 is JP (high) with fixed bits 5–4 high (`0x70` OR'd with the active-low nibble in P 12–16, 52–65).

| Feature | Retail PC Engine | TourVisión V1 | TourVisión V4 | TourVisión V4 integrated |
|---|---|---|---|---|
| Main silicon | `HuC6280`/`A`, `HuC6270`, `HuC6260`/`A`, 8 KiB WRAM, 64 KiB VRAM | Stripped PCE PCB on ribbon | Stripped PCE PCB on sub-board | Integrated on main PCB (`HuC6280A`, `HuC6260A`) |
| Expansion / CD / BRAM | Rear bus (CD, IFU-30, Tennokoe 2) | None | None | None |
| Cartridge slots | 1 plain HuCard | 4 plain HuCard slots | 4 × 50-pin Game ID slots | 4 × 50-pin Game ID slots |
| Management MCU | None | `D8085AHC` + `D8155HC` | `D8085AHC` + `D8155HC` | `D8085AHC` + `D8155HC` |
| Battery-backed RAM | None (console) | None (8155 RAM only) | `D4465C` + `BT1` 3.6 V NiCd | `D4465C` + `BT1` 3.6 V NiCd |
| Controller injection | Direct pad / multitap | Single pad; BIOS holds Run on timeout | Two multitap-style ports; BIOS injects macro sequences & locks buttons | Same as V4 |
| Time / score displays | None | On-board drivers (`JP106` time, `JP105` lamps) | External shift-register boards (`JP105` marquee, `JP106` panel) | Same as V4 |
| Video output | Composite (RF/AV) | RGBS transistor amp to JAMMA | RGBS transistor amp to JAMMA | RGBS transistor amp to JAMMA |
| Audio output | Stereo AV / rear bus | Dual pots; mono/stereo JAMMA; mute gate | Dual pots; mono/stereo JAMMA; mute gate | Op-amp omitted (noisier at equal volume) |

## 3. Management CPU (`D8085AHC`) and memory map

**M 200–255, 535–548, 703–709, 777–781.**

### Memory map (both V4 and V1 unless noted)

| Address | Access | V4 function | V1 delta |
|---|---|---|---|
| `0000–7FFF` | R | 32 KiB management BIOS EPROM (`IC29`, `27C256`) | Same size; code ends at `077E`, remainder is leftover data (M 999) |
| `8000–80FF` | R/W | `D8155HC` internal 256-byte static RAM | Identical |
| `8100–8107` | R/W | `D8155HC` command/status and ports A/B/C/timer | Identical |
| `9000` | R | DIP switch bank A (`DSW1` / `SWA`) | Identical |
| `A000` | R | DIP switch bank B (`DSW2` / `SWB`) | Different bit meanings ([§5](#5-dip-switches-and-operator-settings)) |
| `B000` | R | JAMMA selection inputs (active low): bit 0 P1 Start, bit 1 P2 Start, bit 2 P1 Left, bit 3 P1 Right; bits 4–7 unknown | Same low nibble; bits 4–7 unknown, used to confirm selection (M 39, 725–729) |
| `C000` | R | Bit 0 Coin 1 (low), bit 1 Coin 2 (low), bits 2–3 unknown, bits 4–7 slot 1–4 empty (high = empty) | Identical in M |
| `D000` | W | Suspected watchdog (unimplemented `nopw` in M; [U-6253](../../unknowns/U-6253-tourvision-watchdog.md)) | Same mapping in `base_8085_map` |
| `E000–E1FF` | R/W | Battery-backed RAM (512 B mapped in M; physical `D4465C` is 8 KiB, [U-6252](../../unknowns/U-6252-tourvision-powerfail-bbram.md)) | Absent on V1 |
| `F000` | R | 8-bit Game ID of currently selected slot (`FF` if empty) | Absent on V1 |

### `D8085AHC` interrupts and serial input (V4)

**M 239–245, 571–572, 622–630, 963; S1.**

| Line | Meaning | Handling in V4 | Handling in V1 |
|---|---|---|---|
| `TRAP` (NMI) | Power-fail detector | Saves RAM checksum; BIOS retains battery RAM only if this handler ran before power-off ([U-6252](../../unknowns/U-6252-tourvision-powerfail-bbram.md)) | Unused |
| `RST 5.5` | `D8155HC` timer output (inverted) | Periodic tick (~100 Hz); BIOS restarts timer each interrupt and shifts one display digit | Used for timer tick |
| `RST 6.5` | Bookkeeping switch (`SERVICE1`) | Polled via `RIM` instruction (M 242, 622–625) | Unused |
| `RST 7.5` | Clear Time / Score (`SERVICE2`, suspected `JP107`) | Clears play time and selected slot score ([U-6254](../../unknowns/U-6254-tourvision-service-reset-lines.md)) | Unused |
| `SID` | `PT` push switch (active low) | Clears battery-backed RAM if held at power-up (M 244, 963) | Unconnected |

**Note on `JP107`:** System11 (**S1**) tested grounding `JP107` on a real V4 PCB and saw no normal button response; touching the opposite side of the pulldown resistor with a scope probe triggered the `NE555N` timer, performing a full reset and erasing credits. This leaves the exact wiring of `JP107`, `RST 7.5`, and `NE555N` unresolved ([U-6254](../../unknowns/U-6254-tourvision-service-reset-lines.md)).

### Known stock BIOS images (by hash only)

**M 980–1010; S2.** All images are 32,768 bytes (`27C256`). No firmware bytes are included in this repository.

| Set | BIOS tag | Member name | Bytes | CRC32 | SHA-1 |
|---|---|---|---:|---|---|
| `tourvis` (V4) | `60` (default) | `v4-60.ic29` | 32768 | `1fd27e22` | `b103d365eac3fa447c2e9addddf6974b4403ed41` |
| `tourvis` (V4) | `55` | `v4-55.ic29` | 32768 | `87cf66c1` | `d6b42137be7a07a0e299c2d922328a6a9a2b7b8f` |
| `tourvis` (V4) | `54` | `v4-54.ic29` | 32768 | `125e7a6e` | `6f03c49acaad4feb9c2187f84fc1cb5451d0eb2b` |
| `tourvis` (V4) | `53` | `v4-53.ic29` | 32768 | `bccb53c9` | `a27113d70cf348c7eafa39fc7a76f55f63723ad7` |
| `tourvis` (V4) | `52` | `v4-52.ic29` | 32768 | `ffd7b0fe` | `d1804865c91e925a01b05cf441e8458a3db23f50` |
| `tourvis` (V4) | `51` | `v4-51.ic29` | 32768 | `2de0b946` | `c13051453aff3a2329f18ebade75c69aa3b1c28d` |
| `tourvis` (V4) | `43` | `v4-43.ic29` | 32768 | `88da23f3` | `9d24faa116129783e55c7f79a4a08902a236d5a6` |
| `tourvis` (V4) | `42` | `v4-42.ic29` | 32768 | `0372606d` | `8c6a63865b0b4951ea032725cf022d353115b93b` |
| `tourvis` (V4) | `40` | `v4-40.ic29` | 32768 | `ba6290cc` | `92b0e9f55791e892ec209de4fadd80faef370622` |
| `tourvisv1` (V1) | `20` (default) | `vt_2.0.bin` | 32768 | `36012f88` | `5bd42fb51aa48ff65e704ea06a9181bb87ed2137` |
| `tourvisv1` (V1) | `11` | `vt_1.1.bin` | 32768 | `27abbc36` | `881ea7802b9e241473bc8ced0472e0f1851c9886` |

System11 (**S3**) also publishes an unofficial community BIOS "6.x" adding ID `255` (unlocked controls) and ID `240` (Bloody Wolf). It is not stock firmware and should never be bundled or treated as the baseline contract.

### V4-60 BIOS Game-ID data tables

**M 251–260; S2.** Indexed by the 8-bit Game ID read at `F000`. Earlier V4 revisions use different base offsets and smaller ID counts (`4.0`: 0–184; `4.2`: 0–182; `4.3`/`5.1`: 0–183; `5.2`: 0–191; `5.3`: 0–197; `5.4`: 0–198; `5.5`: 0–203; `6.0`: 0–209, 256-slot table).

| V4-60 offset | Entry size | Contents |
|---|---:|---|
| `1184` | 1 B | Players: `00` = 1P, `55` = 2P alternating, `FF` = 2P simultaneous (drains timer 2× faster per S2) |
| `1284` | 1 B | Start button action: `00` = reset game, `FF` = run P1/P2 start macro |
| `1384` | 1 B | Select (JAMMA button 3): `00` = locked out, `FF` = allowed |
| `1484` | 1 B | Timeout action: `00` = press Select, `55` = lock controls only, `FF` = press Run |
| `1584` | 32 B | 1P startup input sequence |
| `3584` | 40 B | 2P startup input sequence |
| `5D84` | 8 B | P1 Start button input sequence |
| `6584` | 8 B | P2 Start button input sequence |

Sequence opcodes: `10–17` = P1 `{Run, I, II, Select, Up, Right, Down, Left}`; `28–2F` = same for P2; `76–FE` (S2) / `80–FE` (M 259) = delay in tenths of a second (`code - 0x76` per S2); `FF` = end/release. The BIOS executes sequences in software on the `D8085AHC` — no special emulation of the table is needed when running the real BIOS.

## 4. `D8155HC` port wiring and external displays

**M 213–238, 273–285, 632–695, 731–767; S1, S4.**

### V4 port assignments

| Port | Bits | Direction | Function |
|---|---|---|---|
| **A** | `2:0` | Out | Synthetic PC Engine button index: `0`=Run, `1`=I, `2`=II, `3`=Select, `4`=Up, `5`=Right, `6`=Down, `7`=Left |
| **A** | `3` | Out | Set when pressing a button on joypad 2 (unreferenced in M's `joy_read`) |
| **A** | `4` | Out | Press selected button on joypad 1 (active high) |
| **A** | `5` | Out | Press selected button on joypad 2 (active low) |
| **A** | `6` | Out | Player 1 JAMMA controls lockout (active high disables P1 reads) |
| **A** | `7` | Out | JAMMA button 3 (`Select`) lockout (active high forces bit `0x04` high) |
| **B** | `1:0` | Out | Selected cartridge slot (`0`–`3`) |
| **B** | `2` | Out | Always set by BIOS; suspected cartridge buffer enable ([U-6255](../../unknowns/U-6255-tourvision-portb2-system-bits.md)) |
| **B** | `3` | Out | Player 2 JAMMA controls lockout (active high disables P2 reads) |
| **B** | `4` | Out | PC Engine audio enable (1 = unmuted, 0 = muted; gated by `SWA:8` in attract) |
| **B** | `5` | Out | PC Engine `/RESET` (active low resets `HuC6280` subsystem) |
| **B** | `7:6` | Out | Coin counters 1 and 2 |
| **C** | `0` | Out | Serial data for score (bonus time) counters, MSB first |
| **C** | `1` | Out | Shift register clock (rising edge shifts both registers) |
| **C** | `3` | Out | Serial data for play time display and selection lamps, LSB first |
| **C** | `4` | Out | Latch strobe (rising edge updates displays and lamps) |

**External display shift registers (V4):** On each `RST 5.5` timer interrupt the BIOS shifts 16 bits into each register and pulses Port C bit 4:
- **Time / lamp register (`time_shift`, LSB first):** bits `3:0` = BCD digit for the 4-digit main timer (`74LS247` decoding; `15` = blank), bits `7:4` = main timer digit strobe, bits `11:8` = score counter digit strobe, bits `15:12` = game selection lamps for slots 0–3.
- **Score register (`score_shift`, MSB first):** four 4-bit BCD digits, one per cartridge slot (slot 0 in bits `15:12`, slot 3 in bits `3:0`).
- **Bonus time semantics (S4):** During gameplay, the active game's "score" increments by 1 every 10 seconds. Once purchased play time reaches zero, the active game's banked score drains at 1 per second as bonus time. Score is stored per slot, so switching games with P1+P2 Start preserves unearned/unused bonus time on the previous slot. Three physical display enclosures exist (dedicated cabinet 4-score marquee, optional 5-display add-on unit in Spanish/French variants, and a compact unit). Exact PCB schematics of `JP105`/`JP106` remain [U-6258](../../unknowns/U-6258-tourvision-display-boards.md).

### V1 port assignments

| Port | Bits | Direction | Function |
|---|---|---|---|
| **A** | `7:0` | Out | Two packed BCD digits for the main time display (low nibble units/hundreds, high nibble tens/thousands) |
| **B** | `1:0` | Out | Digit strobe pair (`0` = units+hundreds, `1` = tens+thousands) |
| **B** | `2` | Out | Controls lockout (active high) |
| **B** | `3` | Out | BIOS holds Run (active high while locked out) |
| **B** | `4` | Out | PC Engine audio enable |
| **B** | `5` | Out | PC Engine `/RESET` (active low) |
| **B** | `7:6` | Out | Coin counters 1 and 2 |
| **C** | `1:0` | Out | Selected cartridge slot (`0`–`3`) |
| **C** | `5:2` | Out | Game selection lamps for slots 0–3 |

V1 lacks Game ID tables and automated startup macros: after coin insertion and slot selection, the player presses Start (wired directly to Run on V1) and controls unlock. With 5 seconds left, V1 locks controls and presses Run to pause for a grace period, then unlocks briefly before resetting if no coin is added. `tourvisv1` is still flagged non-working in MAME ([U-6256](../../unknowns/U-6256-tourvision-v1-hardware.md)).

## 5. DIP switches and operator settings

**M 822–926.** Both banks are read active-low (`off` = `1`, `on` = `0`) at `9000` (`SWA`) and `A000` (`SWB`).

### `DSW1` / `SWA` (`9000`, shared V1 and V4)

| Bits | Function | Encoding |
|---|---|---|
| `2:0` (`SWA:1–3`) | Coin A coins required | `111`=1, `110`=2, …, `000`=8 |
| `6:3` (`SWA:4–7`) | Coin A play time | `1111`=60 s, `1110`=90 s, `1101`=120 s, `1100`=150 s, `1011`=180 s, `1010`=210 s, `1001`=240 s, `1000`=270 s, `0111`=300 s, `0110`=360 s, `0101`=420 s, `0100`=480 s, `0011`=540 s, `0010`=600 s, `0001`=720 s, `0000`=900 s |
| `7` (`SWA:8`) | Demo sounds (attract audio) | `1` = On, `0` = Off |

### `DSW2` / `SWB` (`A000`)

| Bits | V4 function | V1 function |
|---|---|---|
| `1:0` (`SWB:1–2`) | Coin B coins required: `11`=1, `10`=2, `01`=3, `00`=4 (Exhibition Mode when `SWB:8` is On/`0`) | Same coin counts (no Exhibition Mode documented) |
| `2` (`SWB:3`) | Score (bonus time): `1` = On, `0` = Off | P1+P2 Start returns to game select: `1` = No, `0` = Yes |
| `6:3` (`SWB:4–7`) | Coin B play time: `1111`=240 s, `1110`=300 s, …, `0100`=900 s, `0011`=960 s, `0010`=1080 s, `0001`=1200 s, `0000`=1500 s | Same time ladder |
| `7` (`SWB:8`) | Slot on power-up: `1` = Last Played, `0` = First | Coin B counter: `1` = Counter B, `0` = Counter A (4 pulses) |

## 6. Cartridge slots, pinout, and HuCard identity

**M 101–156, 461–505; S1–S3; X 1–1660.**

### Physical construction and 50-pin edge connector

TourVisión V4 cartridges are genuine Japanese retail PC Engine HuCards potted in epoxy inside an oversized plastic shell with a passive adapter exposing a **50-pin** edge connector matching a standard `27C080` (1 MiB) EPROM plus 8 Game ID pins. Early V1 cartridges used a smaller HuCard-width connector; many surviving V1 carts carry plug-on V1-to-V4 adapter boards whose sole extra electronics are 8 jumper pads providing the binary Game ID.

| Edge pins | Signal | Notes |
|---|---|---|
| `01–08` | `ID0–ID7` | 8-bit Game ID read through a `74LS244` near each slot (`F000`). Note: **S2** corrected an older MAME pinout description; `tourvis.cpp:102–134` now reflects pins 1–8 on the right side |
| `09–10` | `KEY` | Physical key slot |
| `11–12`, `14`, `29` | `GND` | Ground |
| `13`, `50` | `N.C.` | Not connected |
| `45`, `47–49` | `+5V` | Power |
| `15–26`, `39–44`, `46` | `A0–A19` | 1 MiB linear address bus (matches `27C080`) |
| `27–28`, `30–34`, `36` | `D0–D7` | 8-bit data bus |
| `35`, `37` | `CE#`, `OE#` | Chip enable and output enable |

Verify exact continuity of the 50-pin connector across V4 cartridge PCBs and V1-to-V4 adapters in [U-6259](../../unknowns/U-6259-tourvision-cart-pinout-id.md).

### Software list census (`mamedev/mame` `hash/pce_tourvision.xml`)

At commit `7713cf7196a5f412c206117ce2c0d01320e5379f`, `pce_tourvision.xml` lists **121** dumped software entries (matching retail PCE HuCard dumps unless noted):

| Data size | Count | Mapping in `tourvis.cpp:477–495` | Retail PCE `top-cart::pce` `linear_source_page` |
|---|---:|---|---|
| 128 KiB (`0x20000`) | 3 (`blodia`, `columns`, `sokoban`) | Repeated 8× across 1 MiB | `page % 16` (8×) |
| 256 KiB (`0x40000`) | 41 | Repeated 4× across 1 MiB | `page % 32` (4×) |
| 384 KiB (`0x60000`) | 31 | First 256 KiB ×2, then last 128 KiB ×4 | Pages `0–63`: `page % 32`; pages `64–127`: `32 + page % 16` (exact match!) |
| 512 KiB (`0x80000`) | 45 | Repeated 2× across 1 MiB (**flat**!) | **Default `Linear` splits 512 KiB** (pages `64–127`: `32 + page % 32`); `LinearFlat512` repeats 2×! |
| 768 KiB (`0xC0000`) | 1 (`raiden`) | First 768 KiB, then upper 256 KiB repeated | Pages `0–63`: `page`; pages `64–127`: `64 + page % 32` (exact match!) |

**Important 512 KiB mismatch found!** `tourvis.cpp:488–492` maps 512 KiB carts **flat** (repeating bytes `00000–7FFFF` at `80000–FFFFF`), whereas TopEmu's default `Mapper::Linear` uses the Mesen2 **split** 512 KiB decode (`00000–7FFFF` then `40000–7FFFF` repeated twice). Verify actual TourVisión slot buffer behaviour for 384 KiB, 512 KiB, and 768 KiB carts in [U-6260](../../unknowns/U-6260-tourvision-cart-mirroring.md).

Three dumped sets (`armedf`, `pleag4`, `xevious`) have unknown Game ID (`0xFF`), and ~45 additional titles are listed as undumped in the XML header ([U-6261](../../unknowns/U-6261-tourvision-unknown-game-ids.md)). Note that no TourVisión cartridge uses Street Fighter II' bank switching (2.5 MiB), Populous card RAM, or Tennokoe Bank SRAM.

## 7. JAMMA controls, video amplifier, and audio

**M 583–619, 783–821; P 57–70; S1.**

### Controls and joypad multiplexing

On a standard PC Engine pad, Button II sits on the left and Button I on the right. MAME maps arcade Button 1 (leftmost action) to PCE Button II (`0x02`) and arcade Button 2 to PCE Button I (`0x01`), with arcade Button 3 mapped to PCE Select (`0x04`). The raw active-low nibble order matches retail PCE:

| Bit | PCE button | TourVisión V4 source |
|---:|---|---|
| `0` (`0x01`) | I | P1/P2 Button 2 (unless locked out) OR BIOS injection |
| `1` (`0x02`) | II | P1/P2 Button 1 (unless locked out) OR BIOS injection |
| `2` (`0x04`) | Select | P1/P2 Button 3 (unless P1/P2 locked out OR `Port A bit 7` Select lockout) OR BIOS injection |
| `3` (`0x08`) | Run | **BIOS injection only** on V4 (JAMMA Start1/Start2 feed `0xB000` for the 8085A); wired directly to Start1 on V1 |
| `4` (`0x10`) | Up | P1/P2 Up (unless locked out) OR BIOS injection |
| `5` (`0x20`) | Right | P1/P2 Right (unless locked out) OR BIOS injection (also read on `0xB000` bit 3 for P1) |
| `6` (`0x40`) | Down | P1/P2 Down (unless locked out) OR BIOS injection |
| `7` (`0x80`) | Left | P1/P2 Left (unless locked out) OR BIOS injection (also read on `0xB000` bit 2 for P1) |

The `HuC6280` I/O port (`1FF000–1FF3FF`) advances a 3-bit port selector on rising edge of `SEL` (bit 0) and resets it to 0 when `CLR` (bit 1) is asserted — behaving like a two-port PC Engine multitap (ports `0` and `1`; ports `2–7` return `0xFF`). Notice `pcecommn.cpp:31–44` comments accidentally say "bit 1"/"bit 2" while the bitmasks are `JOY_CLOCK = 0x01` and `JOY_RESET = 0x02`, matching retail PCE's `SEL`/`CLR`. Exact timing and multi-port decode remain [U-6257](../../unknowns/U-6257-tourvision-joypad-injection.md).

### Video (RGBS amplifier)

**S1.** Unlike the consumer PC Engine (composite/RF only on the base unit), TourVisión taps RGB and sync directly from the `HuC6260` / expansion bus through **four banks of transistors and resistors** to raise signal levels to 15 kHz arcade CRT specs. An early V1 development PCB had adjustment potentiometers for RGBS; production boards replaced them with 0-ohm links. Exact bias levels, termination impedance, and sync polarity are [U-6262](../../unknowns/U-6262-tourvision-rgbs-amp.md).

### Audio

**S1; M 579.** Both V1 and V4 boards retain stereo output from the PC Engine with **two onboard volume potentiometers**. System11 reports the right channel is routed to JAMMA pins `11 & K` (a non-standard stereo harness assignment rather than standard JAMMA mono speaker pins `10 / L`), while MAME marks stereo speaker routing `TODO: correct?` (`tourvis.cpp:579`). Audio is gated on/off by `D8155HC` Port B bit 4 (used to mute attract mode when `SWA:8` is off). On V4 integrated, the op-amp was removed, yielding noisier audio at equivalent gain. Confirm wiring, gating, and fitted `HuC6280` vs `HuC6280A` PSG scaling in [U-6263](../../unknowns/U-6263-tourvision-audio-routing.md) and [U-6264](../../unknowns/U-6264-tourvision-huc6280-revision.md).

### Behaviour and quirks

1. **Dual independent oscillators.** The `D8085AHC` (`6.144 MHz`) and PC Engine (`XT2`) never lock phase; timer-driven BIOS button macros interact with game frames asynchronously (M 92, 97, 569).
2. **Real-BIOS automation.** V4 runs unmodified retail HuCards by resetting the `HuC6280` and playing back timed button macros via `D8155HC` Port A. Never replace the BIOS macro engine with host title hacks.
3. **Asymmetric Port A active polarity.** Joypad 1 injection (`Port A bit 4`) is active-high; joypad 2 injection (`Port A bit 5`) is active-low (M 218–219, 602).
4. **No retail `Run` connection on V4.** Pressing P1/P2 Start reaches the 8085A at `B000`, never directly hitting the `HuC6280` joypad matrix.
5. **512 KiB flat vs split ambiguity.** MAME tiles 512 KiB TourVisión carts flat (`2×`), contrasting with retail PCE's Mesen2 split default ([U-6260](../../unknowns/U-6260-tourvision-cart-mirroring.md)).
6. **Bonus time is per slot.** Earning "score" on slot 1 and switching games banks it until slot 1 runs out of purchased time (S4).
7. **Battery retention requires `TRAP`.** On V4, the BIOS validates a checksum saved by the `TRAP` power-fail handler; abruptly dropping power without firing `TRAP` causes the BIOS to treat battery RAM as invalid (M 44–45, 240).

## 8. Known unknowns

Shared retail PC Engine chip unknowns remain in `U-1600..U-1659`. Board-specific TourVisión gaps live in `U-6250..U-6269`:

- [U-6250](../../unknowns/U-6250-tourvision-xt2-clock.md) — `XT2` master oscillator (`21.32825 MHz` vs `21.477272 MHz`).
- [U-6251](../../unknowns/U-6251-tourvision-i8155-timer-clock.md) — `D8155HC` timer clock divider (`XT1 ÷ 32` unverified).
- [U-6252](../../unknowns/U-6252-tourvision-powerfail-bbram.md) — Power-fail `TRAP` trigger and `D4465C` battery RAM capacity (`8 KiB` vs `512 B`).
- [U-6253](../../unknowns/U-6253-tourvision-watchdog.md) — `0xD000` watchdog circuit and reset behaviour.
- [U-6254](../../unknowns/U-6254-tourvision-service-reset-lines.md) — `JP107`, `RST 7.5` Clear Time, `RST 6.5` bookkeeping, and `NE555N` reset interaction.
- [U-6255](../../unknowns/U-6255-tourvision-portb2-system-bits.md) — `8155` Port B bit 2 function and `0xC000` bits 2–3.
- [U-6256](../../unknowns/U-6256-tourvision-v1-hardware.md) — V1 `0xB000` bits 4–7 inputs, lockout timing, and `tourvisv1` non-working status.
- [U-6257](../../unknowns/U-6257-tourvision-joypad-injection.md) — `D8085AHC` ↔ `HuC6280` joypad injection, multitap decode, and lockout timing.
- [U-6258](../../unknowns/U-6258-tourvision-display-boards.md) — `8155` Port C shift registers, `JP105`/`JP106` display electronics, and marquee variants.
- [U-6259](../../unknowns/U-6259-tourvision-cart-pinout-id.md) — 50-pin cartridge connector pinout and `74LS244` Game ID read path.
- [U-6260](../../unknowns/U-6260-tourvision-cart-mirroring.md) — Non-power-of-two (384/768 KiB) and 512 KiB HuCard mirroring on the 4-slot buffer logic.
- [U-6261](../../unknowns/U-6261-tourvision-unknown-game-ids.md) — Unknown Game IDs (`armedf`, `pleag4`, `xevious`) and undumped titles.
- [U-6262](../../unknowns/U-6262-tourvision-rgbs-amp.md) — RGBS transistor amplifier levels, sync polarity, and 0-ohm link revisions.
- [U-6263](../../unknowns/U-6263-tourvision-audio-routing.md) — JAMMA stereo routing (`11 & K`), dual volume pots, and V4 integrated op-amp removal.
- [U-6264](../../unknowns/U-6264-tourvision-huc6280-revision.md) — `HuC6280` vs `HuC6280A` revision fitted on each PCB revision.

## 9. References

No source code, comments, lookup tables, or media bytes are imported from any reference.

- **M, P, X** — MAME contributors, [`7713cf7196a5f412c206117ce2c0d01320e5379f`](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f):
  - **M** `src/mame/pce/tourvis.cpp:1–1025` (PCB diagram, BIOS hashes, V4/V1 maps, 8155 wiring, DIP switches, inputs, cart loader).
  - **P** `src/mame/pce/pcecommn.h:1–73` and `src/mame/pce/pcecommn.cpp:1–104` (common PCE clock, memory map, joypad mux).
  - **X** `hash/pce_tourvision.xml:1–1660` (CC0-1.0 software list census: 121 dumped entries, Game IDs, undumped list).
- **S1** — System11, [*TourVision – like a Playchoice for PC Engine*](https://blog.system11.org/?p=1785), updated 2019-12-23 (V1, V4, V4 integrated teardowns, RGBS amp, stereo JAMMA audio, `JP105`/`JP106`/`JP107`, NiCd battery, cartridges).
- **S2** — System11, [*TourVision – busting open the BIOS data*](https://blog.system11.org/?p=1943), updated 2019-05-08 (Game ID pinout correction, V4-60 data tables, macro opcodes, BIOS revision slot counts).
- **S3** — System11, [*TourVision HuCard adapters & BIOS 6.x*](https://blog.system11.org/?p=2918) (custom DIP-switch adapter and unofficial BIOS 6.x context).
- **S4** — System11, [*TourVision – display board add-ons finally discovered*](https://blog.system11.org/?p=2960) (add-on display panels, Spanish/French variants, bonus-time score semantics).
- **T** — TopEmu audited at `2e19e69f4`:
  - **T1** [`crates/top-huc6280/src/lib.rs`](../../../crates/top-huc6280/src/lib.rs) (CPU, MMU, timer, IRQ, I/O port spec).
  - **T2** [`crates/top-huc6270/src/lib.rs`](../../../crates/top-huc6270/src/lib.rs) and [`crates/top-huc6270/src/vce.rs`](../../../crates/top-huc6270/src/vce.rs) (VDC and VCE specs).
  - **T3** [`crates/top-hucpsg/src/lib.rs`](../../../crates/top-hucpsg/src/lib.rs) (6-channel PSG spec).
  - **T4** [`crates/top-core/src/pce/board.rs`](../../../crates/top-core/src/pce/board.rs) (retail PC Engine board map and `HuCard` decode).
