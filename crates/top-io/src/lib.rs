// SPDX-License-Identifier: MPL-2.0
//! Mega Drive parallel I/O — YM6046 and integrated successors (315-5309 class).
//!
//! # Used in
//!
//! Mega Drive / Genesis (NTSC and PAL), including Mega CD, 32X and combined compositions.
//! Peripheral protocols live in the `pad`, `nibble`, `gun`, `keyboard` and `uart` submodule headers;
//! bus lane handling is owned by the MD bus header in `crates/top-core/src/md/board.rs`.
//!
//! # Overview
//!
//! Composition owns event acceptance/replay, VDP beam generation, /HL reception and CPU interrupt presentation.
//! All times here are MD ticks (3 per MCLK, 21 per 68000 clock).
//!
//! # Register / port map
//!
//!
//!```text
//! Register | Port 1 | Port 2 | Port 3 / EXT | Access
//! Version (global) | `$A10001` | — | — | R
//! Data | `$A10003` | `$A10005` | `$A10007` | R/W
//! Control | `$A10009` | `$A1000B` | `$A1000D` | R/W
//! TxData | `$A1000F` | `$A10015` | `$A1001B` | R/W
//! RxData | `$A10011` | `$A10017` | `$A1001D` | R
//! S-Ctrl | `$A10013` | `$A10019` | `$A1001F` | R/W configuration, R status
//!```
//!
//!```text
//! Data bit | 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0
//! Port signal | internal | TH | TR | TL | Right | Left | Down | Up
//! Front DE-9 pin | — | 7 | 9 | 6 | 4 | 3 | 2 | 1
//! Rear EXT pin | — | 8 | 6 | 9 | 2 | 3 | 4 | 5
//!```
//!
//!```text
//! Bits | Field | Meaning
//! 7 | MODE | 0 domestic, 1 overseas
//! 6 | VMOD | 0 NTSC, 1 PAL. Region strap, independent of any hypothetical oscillator replacement
//! 5 | DISK | 0 disk present, 1 absent. Sega describes the planned FDD, and a fitted Sega CD asserts the signal
//! 4 | Reserved | 0 on the observed pre-TMSS machine and FC1004 model
//! 3–0 | VER | Board version nibble. Early pre-TMSS is 0, observed US Genesis 2 is 1, FC1004 model uses 1
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Bus and pin model, version, scheduling and /HL.**
//!
//!
//!```text
//! Register | Port 1 | Port 2 | Port 3 / EXT | Access
//! Version (global) | `$A10001` | — | — | R
//! Data | `$A10003` | `$A10005` | `$A10007` | R/W
//! Control | `$A10009` | `$A1000B` | `$A1000D` | R/W
//! TxData | `$A1000F` | `$A10015` | `$A1001B` | R/W
//! RxData | `$A10011` | `$A10017` | `$A1001D` | R
//! S-Ctrl | `$A10013` | `$A10019` | `$A1001F` | R/W configuration, R status
//!```
//!
//! Register addresses are the odd-byte addresses. Aligned word writes use the low byte, and upper-byte-only writes have no register effect. The low byte of a word read is defined. For the upper lane and aliasing, see Divergences. Baseline decode is `$A10000–$A1001F`: in the FC1004 model both the read drive and the write strobes require address bits A4–A6 clear, so `$A10020–$A100FF` is neither read nor written by the chip, matching the float/discard baseline of the MD bus header in `crates/top-core/src/md/board.rs`. \[8\] 357–365, 425 (`single-source`). All three ports have the same register layout, independently of physical connector availability. \[1\], pp. 72–75 (`official`), \[8\] 355–384 for write strobes (`single-source`).
//!
//!
//!```text
//!```
//!
//!```text
//! Data bit | 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0
//! Port signal | internal | TH | TR | TL | Right | Left | Down | Up
//! Front DE-9 pin | — | 7 | 9 | 6 | 4 | 3 | 2 | 1
//! Rear EXT pin | — | 8 | 6 | 9 | 2 | 3 | 4 | 5
//!```
//!
//! Front connector pin 5 is supply and pin 8 is ground. EXT pin 1 is supply and pin 7 is ground on boards that expose it. The front ports have 330 Ω series resistors on TH and TR; the EXT port has none. This is electrical context for the per-profile settle model, not a timing value. \[1\] pp. 73–75 (`official`), \[4\] §3.1 and \[7\] (`single-source` for connector details and resistors).
//!
//! - **Data writes** store all eight bits, even for pins configured as inputs. **Control writes** store all eight bits and change the port drive at the write effect. For bits 6–0, Control 1 drives the stored Data bit, Control 0 releases the pin for input. S-Ctrl overrides the direction and function of TR and TL as described below. A direction change can therefore create a real pin transition without a Data write. Changing the hidden input-mode latch has no effect on the pin until it becomes an output. \[1\] pp. 74–75 (`official` for direction), \[8\] 34–50, 171–185 and \[9\] 374–416 (`consensus` for latch and direction, \[8\] `single-source` for UART overrides).
//! - **Data reads** return the stored bit 7, driven output levels and received input levels. Unconnected inputs settle high. Parallel output reads select the console drive even if the peripheral also drives that pin. Electrical contention behavior is board/device dependent and remains unknown. \[4\] §§3.0–3.1 (`hw-measured` for bit 7 and open readback), \[8\] 34–48, 171–185, 253–299 and \[9\] 451–471 (`consensus` for logical readback).
//! - **Power-on observations.** `MacDonald`'s US pre-TMSS register dump has Version `$A0`, Data `$7F`, Control `$00`, `TxData` `$FF`, `RxData` `$00` and S-Ctrl `$00` on all three ports. Thus all lines are initially inputs in this observation. Data low-bit latch contents require switching direction before any Data write. For emulator reset choices and evidence limits see Divergences. \[4\] §3.0 (`hw-measured` for observed bytes). Devices start their own power-on state with port power. CPU reset and an interruption of port power are separate inputs to the model ([U-0086] and [U-0170]).
//!
//! **Version and machine identity**
//!
//!
//!```text
//!```
//!
//!```text
//! Bits | Field | Meaning
//! 7 | MODE | 0 domestic, 1 overseas
//! 6 | VMOD | 0 NTSC, 1 PAL. Region strap, independent of any hypothetical oscillator replacement
//! 5 | DISK | 0 disk present, 1 absent. Sega describes the planned FDD, and a fitted Sega CD asserts the signal
//! 4 | Reserved | 0 on the observed pre-TMSS machine and FC1004 model
//! 3–0 | VER | Board version nibble. Early pre-TMSS is 0, observed US Genesis 2 is 1, FC1004 model uses 1
//!```
//!
//! \[1\] p. 72 (`official` for fields and early version), \[4\] §3.0 and \[5\] (`hw-measured` for their examples), \[8\] 220–251 (`single-source` for the model), \[6\] Version Register (`single-source` for straps).
//!
//! With revision zero and no CD the regional bytes are `$20` Japan NTSC, `$A0` export NTSC, `$E0` export PAL. Domestic PAL straps would give `$60` by the encoding. With revision one add one. With disk detect active subtract `$20`. For example, the reported Genesis 2 changes from `$A1` to `$81` on fitting Sega CD. Model the fields as board identity plus the disk-detect line. A cartridge 32X has separate identification at `$A130EC` and does not supply a disk unit in the ordinary MD + 32X configuration. A 32X CD composition uses the base MD board revision and the CD detect line. Composite examples follow the field semantics; 32X bus forwarding and integrated/regional board census remain open. \[1\] p. 72, \[5\], \[23\] system register map, \[9\] 291–317 and \[10\] 3–14 (`consensus` for the conventional configurations). See [U-0053] for the related 32X forwarding uncertainty and [U-0170].
//!
//! **Scheduling and /HL**
//!
//! Use ADR-0002 §§2, 3.6, 4.1, 6, 8. Timestamp Data/Control/S-Ctrl effects, attach/detach and external inputs in MD ticks, with 3 ticks per MCLK and 21 per 68000 clock. Separate console drive, external drive and received levels. Advance a device through each pending output change before a later read effect. Use the received value strictly before the sample (E3), including for edge counting, and preserve pending transitions, line histories and device phases across scheduler cuts and save/restore. Host key/button/motion events change device inputs at their recorded time. A DATA read samples lines and does not clock a pad, mouse or tap. `RxData` has the documented receive side effect below. In the FC1004 model the Data, Control, S-Ctrl and `TxData` registers are latches opened while `/IO` and `/LWR` are both low; the stored value and the pin drive change when the strobe is released, not on a VCLK edge (a harness Data write held TH at its old level for the whole strobe). Treat strobe release as the lead for the write effect point. \[8\] 34–53, 355–384 (`single-source`, die-derived). The physical clock phase of bus effect and the receiver setup/hold window are open in [U-0120], [U-0059] and [U-0127].
//!
//! Control bit 7 enables the port's TH contribution to active-low `/HL`. On FC1004 the contribution is the logical condition “Control bit 7 set and resolved TH low.” It includes console-driven TH. The enabled receive-ready sources described below join the same active-low line. Thus `/HL` is high only when all contributors are inactive. Enabling a source that is already low can assert the line, and a second assertion while another source holds it low creates no new falling edge. These are consequences of the \[8\] logic, 167–185, 442–450 (`single-source`, die-derived). \[1\] pp. 73, 75 identifies the two interrupt enables (`official`).
//!
//! The VDP consumes the resulting `/HL` line. The project VDP spec uses its falling edge to set pending external interrupt when VDP register `$0B` bit 3 (IE2) is enabled and to capture HV if register `$00` bit 1 (M3) is enabled. Absent capture, HV remains live when M3 is clear. The VDP owns the pending bit, level-2 acknowledge and /IPL presentation. The 68000 then uses its normal priority, mask and /IPL sample rules in m68000.md. The active edge is the falling edge of HL: the Technical Overview's external-interrupt timing diagram shows the interrupt and the counter latch at the HL input pin's high-to-low transition (\[1\] p. 17, `official`), and the FC and NV die-derived models agree. The p. 35 sentence “HL goes high” is a wording inconsistency inside the same manual. Whether an edge seen with IE2 clear leaves a pending interrupt is [U-0173]. The still-unmeasured capture point is [U-0014]; see Light guns.
//!
//!
//! 2. **Legacy pads and accessory notes.**
//!
//! - **Master System passive pad.** With MD parallel pins as inputs, D5/D4 are button 2/1 and D3–D0 Right/Left/Down/Up, active low. TH is left open on the passive pad and changing its level does not change the data. A native MD three-button pad can supply SMS button 1/2 via B/C when the SMS host leaves TH high. Software that drives TH low can see A/Start and two forced-low direction lines from the MD pad, so reverse compatibility depends on software port configuration. On the MD compatibility-mode I/O route, the PBC TH control is separate from the 68000 register map above. \[24\] Control Pad and PAL VA1 schematic (`official` for pad wiring), \[29\] and \[8\] 386–421, 442–450 (`single-source` for compatibility findings).
//! - **Activator.** Uses TH to delimit a transaction and D0/D1 handshake instead of TR/TL. GX represents the ring as sixteen active-low sensor bits returned through D5–D2 in four groups. Its reset phase drives identification on D2 and later D1 acknowledges D0. No timing claim beyond the GX behavior is made here. \[30\] 47–113 (`single-source`).
//! - **XBAND modem and keyboard.** A separate cartridge/modem system and keyboard protocol. No assumption that either implements the direct MD UART or Saturn keyboard packet is required. See \[13\] 1372–1432, 1719–1784 and \[28\] (`single-source` documentation leads).
//!
//!
//! 3. **Divergences.**
//!
//!
//!```text
//! Subject | Evidence and specification consequence
//! Word high byte and aliases | \[1\] p. 74 defines only the low byte. \[4\] §3.0 reports corresponding even-byte reads, and \[8\] 425–440 and 468–490 includes driving the duplicate byte onto both lanes in MD mode. \[10\] 3–14 gates access on the lower lane and mirrors register addressing through `$A100FF`. \[8\] 355–360 selects the first 16 words for write and RxData read side effects. Reads and side effects in alias space need separate board tests, [U-0170].
//! Power-on and resets | \[4\] §3.0 has all TxData reads `$FF`. \[9\] 291–315 models `$FF/$FF/$FB`; \[11\] 42–50 models all `$FF`, initial Data latch `$7F` and retains I/O on soft reset. \[8\] 34–54 has Control/S-Ctrl reset gates but leaves Data/TxData latch outside those reset gates; the model's zero-initialized latches are incidental to its initialization. Treat observed boot values and raw hardware reset as distinct, [U-0170].
//! Serial service | \[9\] 419–447 has writable storage and a fixed zero status; \[12\] 26–50 marks the UART incomplete and leaves TFUL clear on write for The Animals!. \[13\] 243–255, 1208–1257 models bytes of ten bit periods with fixed 11186/22372/44744/178976 MCLK bit periods, a double-buffered transmitter and RX-ready clear on read. \[8\] gives region-adjusted periods, actual pins, and readiness/error flags, but its transmitter forces data bit 7 to 1, it has no double buffer, and its receiver does not complete a frame. The normal UART contract uses the FC1004 TX bit period as the timing lead and BlastEm's framing and buffering as the interim. [U-0171] retains framing, receive timing and abnormal cases.
//! Six-button counting | \[3\] table 3.26 includes both ordinary high/low pairs before the extended reply. \[4\] §3.2 attributes the count to falling edges and omits an ordinary pair. \[14\] 194–201, \[13\] 1259–1334 and \[22\] 102–106 all count rises and give ordinary data after the trailer (saturating, unbounded and saturating respectively); the coarse \[21\] trace agrees. They differ on the deadline: GX and ares re-arm it on rises, BlastEm on every edge, and \[21\] times from the first rise. They also differ on a rise produced by releasing an output-low TH to input: GX never counts it and only holds the low decode for 172 MCLK, while BlastEm counts it when its 210-MCLK slow rise completes. Lock long malformed bursts and retry timings to captured accessory profiles once available ([U-0013]).
//! Mouse representation and ACK | \[2\] #27 and \[3\] table 3.29 call the movement bytes magnitude. \[25\], \[15\] and \[13\] use low signed bytes. \[15\] waits by read count and omits overflow, while \[13\] sets overflow, latches position and waits by emulated time. A negative nonzero delta such as −1 distinguishes these encodings (`01` versus `FF`). A sweep spanning ±255 and ±256 distinguishes overflow and signed-zero handling.
//! EA tap routing | \[26\] describes shared TH for all sockets and selection on Port 2. \[14\] 249–286 sends edges only to the selected pad, updates its selector whenever Port 2 Up and Down are low, and starts on socket 1. \[13\] 1461–1490, 1791–1809 sends edges to the selected pad, treats any selector with low nibble `C` as latched, and otherwise enters pass-through (socket 1 to Port 1 and socket 2 to Port 2). For high selector codes 4–7 it supplies the ID signature. Scope guaranteed support to the table transaction, and measure switching mid-edge sequences.
//! Gun latch and polarity | \[1\] p. 17's timing diagram shows the falling edge (`official`); p. 35's “HL goes high” contradicts it. \[18\] and \[17\] describe or model the falling input, as does VDP. \[17\] sets external pending with IE2 clear; the VDP spec qualifies pending by IE2 ([U-0173]). \[16\] can force a latch even when M3 is disabled. This model routes the physical falling pulse to the VDP, with the live/latch read rule owned by the VDP.
//! Justifier acquisition | \[18\] pp. 8–10 describes TL as a level switch and TR as a level select, and its published traces are Lethal Enforcers' two-write pairs. A remembered-reset machine that clears that phase on every TR change rejects Lethal Enforcers II blue (`$10 → $30 → $00`) when the clear runs before TL is applied. The contract is the level table in Justifier select and acquisition. \[16\] ignores acquisition in its raster path (`single-source`); do not copy that. A Konami PCB trace of V7 and V11 is [U-0014].
//!```
//!
//!
//! 4. **Test notes.**
//!
//! Existing tests are documented in the test ROM census. The following self-measuring ROMs are proposed probes. Each should record raw input/control/status and a timestamp or calibrated cycle count, plus board, clock, accessory and conditions. Use a pin fixture where software cannot schedule the measured edge. Store only measurements and test source, following the corpus rules.
//!
//!
//!```text
//! Behavior | Existing coverage | Self-measuring test / acceptance
//! Register lanes, Version, reset, pins | 240p Test Suite controller and memory viewer for basic function | On revision-labeled boards, read all aliases as even/odd bytes and words, interleave known bus values, try upper-only and lower writes, and test addresses that might decode reads without side effects. Repeat across cold boot and reset button, with and without CD/32X. Preload Data while input, switch direction without rewriting and probe all seven pins, bit 7 and UART overrides. \[1\], \[4\], \[8\], [U-0170].
//! /HL and VDP | No dedicated gun ROM found in census | Inject TH on ports 1–3 separately and together, including driven-low output. Sweep Control bit 7, IE2 and M3 independently with TH both stable and pulsed, including a pulse with IE2 clear followed by setting IE2 ([U-0173]). Test overlap with RRDY. Log HV before/after, /HL, /IPL, acknowledge and capture with pulse edges swept around VDP HCLK, line boundaries and CPU read effect. Verify same-timestamp E3 and save/restore of pending transitions in emulator. [U-0014].
//! UART | \[27\] PC-link project (ASCII out, interrupt-driven receive, 4800 bit/s); no loopback test exists | Loop TL into TR and capture all four rates, both regions. Scope idle and payloads `$96`, `$00`, `$80` and `$FF` (bit 7 both ways), compare transfer duration and status on each bit boundary, then inject bad stop, short start, back-to-back RX with unread data, writes while full, rate/mode changes mid-frame and two ports overlapping. Compare alias read and canonical RxData clear. Write TxData with SOUT clear and time TFUL. [U-0171].
//! Pads, Mode, SMS | 240p controller test, both pad types (`hw-measured` provenance) | Inject each switch including opposing directions. Sweep read spacing and TH pulse width in CPU-clock steps from the fastest bus sequence to above the 2 µs safe threshold. Run direct and release-to-input edges, timeout re-entry high and low, timeout origin (first rise against last edge), extra clocks beyond the trailer and Mode across power versus reset. Include passive SMS pad and MD TH-low alternate behavior. [U-0013].
//! Mouse | Eke's Mega Mouse delay test, reported wait counts (`hw-measured`) | For each TH/TR command, sample raw TL and nibble at a known delay. Reproduce valid, aborted, combined TH/TR, post-payload and malformed requests, with unchanged stimulus at multiple host poll densities. Use controlled X/Y movement or a sensor fixture to test sign, overflow, baseline and packet coherency. Run both regional button layouts. [U-0013].
//! Team Player and 4-Way Play | 240p Test Suite for both Team Player taps (up to eight pads) | Exercise mixed occupied/empty sockets, mouse and pads on Team Player, initialization, abort and immediate restart. Sweep TL delays and use differentiated X/Y and held buttons. On EA select ports 1–4 and ID, change selection while TH is low and high, probe illegal selector and confirm shared or switched downstream TH on a logic analyzer. [U-0013].
//! Keyboard | No dedicated diagnostic found in the census. SMDT consumes the Saturn and direct PS/2 protocols | With a real adapter on both pin pairs, log the Saturn 12-nibble stream, queue two transitions while reading, terminate at each nibble and verify retention, compare compatibility and lock keys, then exercise PS/2 make/break and startup exchanges. [U-0172].
//! Menacer and Justifier | No dedicated ROM found. Authored `testroms/gun` checks the emulator; it does not measure a CRT | Display timed bright windows in H32/H40/V28/V30 and use a calibrated CRT/photodiode fixture. Record earliest detectable hit, TH and /HL pulse widths and phase, latched/live HV and IRQ latency. Sweep two connected guns, trigger buttons during blanking, darkness/offscreen and optical position near edges. For Menacer also vary reset pulse length. On a Justifier, also capture vectors V3, V5, V7 and V11 with TL, TR, TH and /HL on one trace. [U-0014].
//!```
//!
//!
//! # Known unknowns
//!
//! - [U-0170] — I/O revision and bus matrix: version nibble, bit 4, CD detect on integrated/32X CD models, EXT availability, byte/word upper-lane behaviour, mirrors and side effects, S-Ctrl bit 3 readback, power-on latch values and reset retention across discrete and integrated chips.
//! - [U-0086] — whether the 68000 RESET instruction affects peripherals, and port-power interruption as a separate input.
//! - [U-0120] — physical clock phase of the bus effect point and the receiver setup/hold window.
//! - [U-0059] — same-edge grant arbitration among newly eligible masters.
//! - [U-0127] — receiver behaviour on equal samples in other chips.
//! - [U-0013] — peripheral protocol timing (pads, mouse, taps).
//! - [U-0014] — light-gun latch timing.
//! - [U-0053] — 32X bus forwarding of the I/O register block and CD detect.
//!
//! # References
//!
//! 1. Sega, [Genesis Technical Overview 1.00](https://www.backoldgaming.com/data/medias/files/documents/Genesis_Technical_Overview.pdf), printed pp. 17 (external-interrupt timing diagram), 35, 72–75. Also archived project notes reference text `segaretro-mega-drive-official/genesistechnicaloverview.txt`.
//!
//! 2. Sega, [Genesis Software Manual](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf), Technical Bulletin #27 (January 24, 1994), §§1–3 and appended MD manual corrections.
//!
//! 3. Sega, [SMPC User's Manual ST-169-R1-072694](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), chapter 3, especially pp. 78–79, 83–84, 89–100. Direct SH-2 mode observes peripheral wire levels.
//!
//! 4. Charles `MacDonald`, [Sega Genesis hardware notes](https://www.neperos.com/article/picov96e5792f069), §§3.0–3.2.
//!
//! 5. Charles `MacDonald`, [Mirrored memory areas, Genesis 2 CD-detect observation](https://gendev.spritesmind.net/forum/viewtopic.php?f=5&t=1276), October 20, 2012.
//!
//! 6. [315-5309 register and pin notes](https://md.railgun.works/index.php?title=315-5309) and [Plutiedev EXT pinout](https://plutiedev.com/io-pinout#mega-drive-ext-port-pinout).
//!
//! 7. [315-5309 register and pin notes](https://md.railgun.works/index.php?title=315-5309) and [Plutiedev EXT pinout](https://plutiedev.com/io-pinout#mega-drive-ext-port-pinout).
//!
//! 8. `Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078:iochip.c` and `vdp.c`, respectively, [FC1004 I/O die-derived model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/iochip.c) and [YM7101 VDP model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/vdp.c). Also examined [YM6046 deroute](https://github.com/emu-russia/SEGAChips/blob/1b378b45c8f0a88501ba593cc480dc5159149a8d/IOChip/IO.v), lines 1436–1450, 1513–1534, 1590–1591, 1627–1629 for the /HL combiner. Several nets remain incomplete there.
//!
//! 9. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 10. `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/io.cpp`, `ares/md/controller/port.cpp`, `ares/md/controller/port.hpp` and `ares/md/controller/fighting-pad/fighting-pad.cpp`, respectively. CPU version initialization is at `ares/md/cpu/cpu.cpp:115`.
//!
//! 11. `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/io.cpp`, `ares/md/controller/port.cpp`, `ares/md/controller/port.hpp` and `ares/md/controller/fighting-pad/fighting-pad.cpp`, respectively. CPU version initialization is at `ares/md/cpu/cpu.cpp:115`.
//!
//! 12. `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/io.cpp`, `ares/md/controller/port.cpp`, `ares/md/controller/port.hpp` and `ares/md/controller/fighting-pad/fighting-pad.cpp`, respectively. CPU version initialization is at `ares/md/cpu/cpu.cpp:115`.
//!
//! 13. `blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:io.c`.
//!
//! 14. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 15. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 16. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! 17. `Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078:iochip.c` and `vdp.c`, respectively, [FC1004 I/O die-derived model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/iochip.c) and [YM7101 VDP model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/vdp.c). Also examined [YM6046 deroute](https://github.com/emu-russia/SEGAChips/blob/1b378b45c8f0a88501ba593cc480dc5159149a8d/IOChip/IO.v), lines 1436–1450, 1513–1534, 1590–1591, 1627–1629 for the /HL combiner. Several nets remain incomplete there.
//!
//! 18. Eke-Eke, [Sega Genesis Lightguns](https://gendev.spritesmind.net/mirrors/eke/gen_lightgun.pdf), July 2008, printed by PDF page order starting at 1. Sega, [US5351969A](https://patents.google.com/patent/US5351969A/en), patent and drawings.
//!
//! 19. Eke-Eke, [Sega Genesis Lightguns](https://gendev.spritesmind.net/mirrors/eke/gen_lightgun.pdf), July 2008, printed by PDF page order starting at 1. Sega, [US5351969A](https://patents.google.com/patent/US5351969A/en), patent and drawings.
//!
//! 20. [pcm720 captures and pad notes](https://github.com/pcm720/mdpp-r/wiki/Some-notes-on-Mega-Drive-Controller-Pad), and [PC-timer six-button measurements](https://www.gbppr.net/nutsvolts/files/md6bpad-.htm).
//!
//! 21. [pcm720 captures and pad notes](https://github.com/pcm720/mdpp-r/wiki/Some-notes-on-Mega-Drive-Controller-Pad), and [PC-timer six-button measurements](https://www.gbppr.net/nutsvolts/files/md6bpad-.htm).
//!
//! 22. `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/io.cpp`, `ares/md/controller/port.cpp`, `ares/md/controller/port.hpp` and `ares/md/controller/fighting-pad/fighting-pad.cpp`, respectively. CPU version initialization is at `ares/md/cpu/cpu.cpp:115`.
//!
//! 23. Sega, [32X Hardware Manual MAR-32-R4-072294](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf), 68000-side system register map and `$A130EC`.
//!
//! 24. Sega [Master System Service Manual](https://www.smspower.org/Development/SegaMasterSystemServiceManual), Control Pad section and PAL VA1 schematic, and [XBAND/Mega Net 2 keyboard investigation](https://gendev.spritesmind.net/forum/viewtopic.php?t=2556).
//!
//! 25. [Plutiedev mouse protocol](https://plutiedev.com/mouse), and [Mega Mouse Usage, July 2017 hardware test reports](https://gendev.spritesmind.net/forum/viewtopic.php?t=2126).
//!
//! 26. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 27. Richard Hargreaves, [Mega Drive Serial Port](https://github.com/rhargreaves/mega-drive-serial-port), diagnostic ROM and wiring for a 4800 bit/s link to a PC USB-TTL UART (ASCII transmit stream, interrupt-driven receive). Not a loopback test.
//!
//! 28. Sega [Master System Service Manual](https://www.smspower.org/Development/SegaMasterSystemServiceManual), Control Pad section and PAL VA1 schematic, and [XBAND/Mega Net 2 keyboard investigation](https://gendev.spritesmind.net/forum/viewtopic.php?t=2556).
//!
//! 29. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 30. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
//!
//! [U-0013]: archived source
//! [U-0014]: archived source
//! [U-0053]: archived source
//! [U-0059]: archived source
//! [U-0086]: archived source
//! [U-0120]: archived source
//! [U-0127]: archived source
//! [U-0170]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod activator;
pub mod cassette;
mod gun;
mod keyboard;
pub mod nes;
pub mod nes_famibasic;
mod nibble;
mod pad;
mod peripheral;
mod port;
mod shutter;
mod uart;
mod xband;

mod event;
pub use event::InputRecord;
pub use pad::buttons;
pub use peripheral::{sms_pad_pins, sms_paddle_pins};
pub use shutter::ShutterEye;

use nibble::{Pins, TapSlot};
use peripheral::{PeripheralV1, PeripheralV2};
use port::{History, Port};
use top_bus::{CycleKind, CycleReq, CycleStatus, Device, LineId, LineSink, Response, Size, Target};
use top_state::{MemBlock, StateError, Stateful, file, pod_enum, pod_struct};
use top_time::{DomainId, Time};

const TH: u8 = 0x40;
const TR: u8 = 0x20;
const TL: u8 = 0x10;
const NEVER: u64 = u64::MAX;

fn deadline(at: u64, after: u32) -> u64 {
    at.saturating_add(u64::from(after))
}

/// Board identity straps. Disk detect is a separate line initialized here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub overseas: bool,
    pub pal: bool,
    pub revision: u8,
    pub disk_present: bool,
}

impl Identity {
    #[must_use]
    pub const fn version(self, disk_present: bool) -> u8 {
        (self.overseas as u8) << 7
            | (self.pal as u8) << 6
            | (!disk_present as u8) << 5
            | self.revision & 15
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeoutOrigin {
    FirstRise,
    EveryRise,
    EveryEdge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadTiming {
    pub origin: TimeoutOrigin,
    pub timeout: u32,
    pub mux: u32,
    /// Additional delay for a low TH released to an input, as seen by a pad.
    pub released_th: u32,
    /// Whether a floating TH rise clocks the six-button counter and timeout.
    pub count_released_th: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GunTiming {
    pub transport: u32,
    pub width: u32,
    pub short_reset: u32,
    pub long_reset: u32,
    /// Number of scanlines before the pointer that can stimulate the Menacer.
    pub menacer_lead: u16,
}

/// crates/top-io/src/lib.rs mouse timing comparator: the `BlastEm` delays for the eight TR
/// requests, in MD ticks (`single-source`).
pub const MOUSE_ACK_BLASTEM: [u32; 8] = [2352, 2520, 2016, 2772, 2184, 2016, 2352, 2016];

/// All delays are MD ticks. Board and accessory timing choices belong in
/// the composition's deterministic identity (ADR-0002 §8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub identity: Identity,
    pub hl: LineId,
    /// Optional seven-bit resolved port line sets, including UART TL/TR.
    pub port_lines: [Option<LineId>; 3],
    /// Floating low-to-high propagation for each port and each pin (D0–TH).
    pub pullup: [[u32; 7]; 3],
    pub pad: PadTiming,
    pub gun: GunTiming,
    /// Mouse TL acknowledgment delay for each of the eight TR requests after
    /// selection. A provenance-tagged profile ([`MOUSE_ACK_BLASTEM`]); the
    /// hardware first acknowledgment is much slower (crates/top-io/src/lib.rs, U-0013).
    pub mouse_ack: [u32; 8],
    pub tap_start: u32,
    pub tap_ack: u32,
    pub tap_end: u32,
    pub nibble_ready: u32,
    pub keyboard_ack: u32,
    pub ps2_half: u32,
    /// Origin of the free-running transmit bit clocks.
    pub uart_phase: u64,
    /// Board-provided grant-to-strobe-release delay for the Target adapter.
    pub effect_ticks: u32,
}

macro_rules! accessories {
    ($($kind:ident = $id:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Accessory {
            $($kind = $id,)+
            XbandKeyboard = 13,
            Activator = 14,
        }

        pod_enum!(Accessory: u8 { $($kind = $id,)+ XbandKeyboard = 13, Activator = 14 });

        // The kinds of the two older MDIO File layouts, kept for migration.
        #[derive(Clone, Copy)]
        #[repr(u8)]
        pub(crate) enum AccessoryV2 {
            $($kind = $id,)+
            XbandKeyboard = 13,
        }

        pod_enum!(AccessoryV2: u8 { $($kind = $id,)+ XbandKeyboard = 13 });

        #[derive(Clone, Copy)]
        #[repr(u8)]
        pub(crate) enum AccessoryV1 {
            $($kind = $id,)+
        }

        pod_enum!(AccessoryV1: u8 { $($kind = $id,)+ });

        impl From<AccessoryV2> for Accessory {
            fn from(kind: AccessoryV2) -> Self {
                match kind {
                    $(AccessoryV2::$kind => Self::$kind,)+
                    AccessoryV2::XbandKeyboard => Self::XbandKeyboard,
                }
            }
        }

        impl From<AccessoryV1> for AccessoryV2 {
            fn from(kind: AccessoryV1) -> Self {
                match kind {
                    $(AccessoryV1::$kind => Self::$kind,)+
                }
            }
        }
    };
}

accessories! {
    Empty = 0, Pad3 = 1, Pad6 = 2, SmsPad = 3, SegaMouse = 4, MegaMouse = 5,
    TeamPlayer = 6, SaturnKeyboard = 7, Ps2Low = 8, Ps2High = 9, TenKey = 10,
    Menacer = 11, Justifier = 12,
}

impl Accessory {
    #[must_use]
    pub const fn is_pad(self) -> bool {
        matches!(self, Self::Pad3 | Self::Pad6 | Self::SmsPad)
    }

    /// Whether this accessory is supported on the specified MD socket.
    #[must_use]
    pub const fn supports_port(self, port: PortId) -> bool {
        !matches!(self, Self::XbandKeyboard) || matches!(port, PortId::Two)
    }

    /// Ready-to-accept units in a freshly attached keyboard.
    #[must_use]
    pub const fn initial_keyboard_capacity(self) -> usize {
        match self {
            Self::SaturnKeyboard | Self::Ps2Low | Self::Ps2High => 16,
            Self::XbandKeyboard => xband::KEY_SLOTS,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Socket {
    Empty = 0,
    Pad3 = 1,
    Pad6 = 2,
    SegaMouse = 3,
    MegaMouse = 4,
}

pod_enum!(Socket: u8 { Empty = 0, Pad3 = 1, Pad6 = 2, SegaMouse = 3, MegaMouse = 4 });

impl Socket {
    const fn is_pad(self) -> bool {
        matches!(self, Self::Pad3 | Self::Pad6)
    }

    const fn is_mouse(self) -> bool {
        matches!(self, Self::SegaMouse | Self::MegaMouse)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub kind: Accessory,
    /// Inputs present during port power-on, including wired pad Mode.
    pub held: u16,
    /// Team Player socket attachments and their power-on pad inputs.
    pub sockets: [Socket; 4],
    pub socket_held: [u16; 4],
}

impl Attachment {
    #[must_use]
    pub const fn single(kind: Accessory, held: u16) -> Self {
        Self {
            kind,
            held,
            sockets: [Socket::Empty; 4],
            socket_held: [0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PortId {
    #[default]
    One,
    Two,
    Ext,
}

pod_enum!(PortId: u8 { One = 0, Two = 1, Ext = 2 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GunInput {
    pub x: u16,
    pub y: u16,
    pub offscreen: bool,
    /// Menacer low nibble: Start/C/A/B. Justifier low two bits:
    /// Start/trigger. In both cases a set host bit means pressed.
    pub buttons: u8,
}

/// Payloads delivered at their accepted ADR-0002 event time. The
/// composition records accepted events, including attachment and line
/// changes, through its ADR-0005 gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Attach(Attachment),
    ExternalLines {
        mask: u8,
        high: u8,
    },
    /// A decoded UART receive completion. Wire sampling is a separate
    /// concern until U-0171 resolves the receive clock and framing behavior.
    Receive {
        data: u8,
        error: bool,
    },
    /// Pressed buttons as [`buttons`] bits. On a Master System pad
    /// `buttons::B` is button 1 (D4) and `buttons::C` button 2 (D5).
    Pad(u16),
    TapPad {
        socket: u8,
        pressed: u16,
    },
    /// Relative motion, +X right and +Y up (crates/top-io/src/lib.rs). `buttons` bits 0–3 are
    /// left, right, middle, Start; the Sega Mouse keeps only left and right.
    Mouse {
        socket: u8,
        dx: i32,
        dy: i32,
        buttons: u8,
    },
    SaturnKey {
        code: u8,
        down: bool,
    },
    /// LED state, 1 = on: bit 2 Caps Lock, bit 1 Num Lock, bit 0 Scroll Lock.
    SaturnLeds(u8),
    Ps2Byte(u8),
    /// A complete AT Set 2 make or break sequence, padded with zero bytes.
    XbandKey([u8; 8]),
    TenKey([u8; 10]),
    /// Broken beams of the Activator ring, one bit per sensor.
    Activator(u16),
    EaAttach {
        sockets: Option<[Socket; 4]>,
        held: [u16; 4],
    },
    EaPad {
        socket: u8,
        pressed: u16,
    },
    DiskDetect(bool),
    /// A converter-mounted Pause switch, consumed by the MD/PBC host.
    ConverterPause(bool),
    Gun {
        secondary: bool,
        input: GunInput,
    },
}

#[derive(Clone, Copy)]
struct EaTap {
    enabled: bool,
    slots: [TapSlot; 4],
    th: bool,
}

pod_struct!(EaTap { 1 => enabled: bool, 2 => slots: [TapSlot; 4], 3 => th: bool });

impl EaTap {
    fn power(enabled: bool, sockets: [Socket; 4], held: [u16; 4]) -> Self {
        Self {
            enabled,
            slots: core::array::from_fn(|i| TapSlot::power(sockets[i], held[i])),
            th: true,
        }
    }

    fn advance_th(&mut self, high: bool, floating: bool, at: u64, timing: PadTiming) {
        if self.th != high {
            self.th = high;
            for slot in &mut self.slots {
                slot.pad.th(high, floating, at, timing);
            }
        }
    }

    fn pins(&self, selector: Pins) -> Pins {
        if selector.mask != 0x7f {
            return Pins::OPEN;
        }
        match selector.high {
            0x0c | 0x1c | 0x2c | 0x3c => {
                let slot = self.slots[usize::from(selector.high >> 4)];
                if slot.kind.is_pad() {
                    Pins::new(0x3f, slot.pad.parallel())
                } else {
                    Pins::OPEN
                }
            }
            0x7c => Pins::new(0x3f, 0x3c),
            _ => Pins::OPEN,
        }
    }
}

macro_rules! io_payload {
    ($visibility:vis $name:ident, $port:ty) => {
        #[derive(Clone, Copy)]
        $visibility struct $name {
            reached: u64,
            ports: [$port; 3],
            ea: EaTap,
            disk_present: bool,
            hl: bool,
            registers: [History; 16],
        }

        pod_struct!($name {
            1 => reached: u64, 2 => ports: [$port; 3], 3 => ea: EaTap,
            4 => disk_present: bool, 5 => hl: bool, 6 => registers: [History; 16],
        });
    };
}

io_payload!(pub IoState, Port);
io_payload!(IoStateV2, Port<PeripheralV2>);
io_payload!(IoStateV1, Port<PeripheralV1>);

macro_rules! io_migration {
    ($name:ident: $old:ident => $new:ident, $version:literal, $previous:expr) => {
        /// Read the older payload through its own schema, then widen it.
        fn $name(prior: file::Prior<'_>, current: &mut $new) -> Result<(), file::Error> {
            let mut old = $old {
                reached: current.reached,
                ports: current.ports.map(Port::convert),
                ea: current.ea,
                disk_present: current.disk_present,
                hl: current.hl,
                registers: current.registers,
            };
            prior.decode(
                &file::Schema {
                    tag: Io::CHUNK,
                    version: $version,
                    previous: $previous,
                },
                &mut old,
            )?;
            *current = $new {
                reached: old.reached,
                ports: old.ports.map(Port::convert),
                ea: old.ea,
                disk_present: old.disk_present,
                hl: old.hl,
                registers: old.registers,
            };
            Ok(())
        }
    };
}

io_migration!(from_v1: IoStateV1 => IoStateV2, 1, None);
io_migration!(from_v2: IoStateV2 => IoState, 2, Some(from_v1));

/// Passive MD device. Advance exclusively to an edge before sampling or
/// delivering changes at that edge. The MD composition routes /HL to the
/// VDP as an active-low line, with no direct CPU interrupt side effect.
pub struct Io {
    cfg: Config,
    state: IoState,
}

impl Io {
    /// Matrix baseline: CM's observed pre-TMSS register reset values.
    #[must_use]
    pub fn power_on(cfg: Config, at: u64) -> Self {
        let at = at.min(NEVER - 1);
        let mut state = IoState {
            reached: at,
            ports: core::array::from_fn(|_| Port::power(at, &cfg)),
            ea: EaTap::power(false, [Socket::Empty; 4], [0; 4]),
            disk_present: cfg.identity.disk_present,
            hl: true,
            registers: [History::new(0, at); 16],
        };
        state.registers = state.values(&cfg).map(|value| History::new(value, at));
        Self { cfg, state }
    }

    #[must_use]
    pub const fn snapshot(&self) -> IoState {
        self.state
    }

    /// Emulator reset policy for the unresolved lock reset behavior (U-0172).
    pub fn reset_keyboard_locks(&mut self) {
        for port in &mut self.state.ports {
            port.peripheral.saturn.reset_locks();
        }
    }

    /// Free make/break slots on a directly attached Saturn or XBAND keyboard,
    /// or free bytes on a PS/2 adapter.
    #[must_use]
    pub fn keyboard_capacity(&self, port: PortId) -> usize {
        let device = &self.state.ports[port as usize].peripheral;
        if device.kind == Accessory::SaturnKeyboard {
            device.saturn.capacity()
        } else if matches!(device.kind, Accessory::Ps2Low | Accessory::Ps2High) {
            device.ps2.capacity()
        } else if device.kind == Accessory::XbandKeyboard {
            device.xband.capacity()
        } else {
            0
        }
    }

    /// Guest-controlled Caps Lock indicator on the XBAND keyboard.
    #[must_use]
    pub fn xband_caps_led(&self) -> Option<bool> {
        let device = &self.state.ports[PortId::Two as usize].peripheral;
        (device.kind == Accessory::XbandKeyboard).then(|| device.xband.caps_led())
    }

    /// Buttons held on the directly attached pad, without advancing I/O.
    #[must_use]
    pub fn pad_buttons(&self, port: PortId) -> Option<u16> {
        let peripheral = &self.state.ports[port as usize].peripheral;
        peripheral.kind.is_pad().then_some(peripheral.pad.pressed)
    }

    /// Deliver a host event already accepted by the composition. Returns
    /// false for a past event, an incompatible attachment, or a full queue.
    /// A full Saturn FIFO drops only the packet event: current held keys and
    /// lock levels still follow the input, independently of packet retention.
    pub fn event(
        &mut self,
        port: PortId,
        event: Event,
        at: u64,
        out: &mut (impl LineSink + ?Sized),
    ) -> bool {
        if !self.reach(at, out) {
            return false;
        }
        let accepted = match event {
            Event::Attach(a) if !a.kind.supports_port(port) => false,
            Event::EaAttach { sockets, held } => {
                self.state.ea = EaTap::power(
                    sockets.is_some(),
                    sockets.unwrap_or([Socket::Empty; 4]),
                    held,
                );
                true
            }
            Event::EaPad { socket, pressed } => {
                let ea = &mut self.state.ea;
                let Some(slot) = ea.slots.get_mut(usize::from(socket)) else {
                    return false;
                };
                if !ea.enabled || !slot.kind.is_pad() {
                    return false;
                }
                slot.pad.pressed = pressed;
                true
            }
            Event::DiskDetect(present) => {
                self.state.disk_present = present;
                true
            }
            _ => self.state.ports[port as usize].event(event, at, &self.cfg),
        };
        if accepted {
            self.sync(at, out, false);
        }
        accepted
    }

    /// Sample the fitted PBC sockets in SMS pad-group order (ADR-0015).
    #[must_use]
    pub fn pbc_pad_group(&self, odd: bool) -> u8 {
        let [a, b, _] = &self.state.ports;
        let a = a.pbc_pins();
        let b = b.pbc_pins();
        if odd {
            // CONT is wired low on MD and there is no SMS Reset switch.
            (b & TH) << 1 | (a & TH) | 0x10 | (b >> 2) & 0x0f
        } else {
            (b & 3) << 6 | a & 0x3f
        }
    }

    /// Drive both PBC sockets at the same strobe. Returns whether TH rose.
    pub fn write_pbc_control(
        &mut self,
        value: u8,
        at: u64,
        out: &mut (impl LineSink + ?Sized),
    ) -> bool {
        if !self.reach(at, out) {
            return false;
        }
        let before = self.pbc_pad_group(true);
        self.state.ports[0].pbc_control(value);
        self.state.ports[1].pbc_control(value >> 2);
        self.sync(at, out, false);
        self.pbc_pad_group(true) & !before & 0xc0 != 0
    }

    #[must_use]
    pub const fn ea_connected(&self) -> bool {
        self.state.ea.enabled
    }

    /// The accessory physically attached to a port.
    #[must_use]
    pub fn accessory(&self, port: PortId) -> Accessory {
        self.state.ports[port as usize].peripheral.kind
    }

    /// Whether any port has an optical accessory attached.
    #[must_use]
    pub fn has_light_gun(&self) -> bool {
        self.state
            .ports
            .iter()
            .any(|p| matches!(p.peripheral.kind, Accessory::Menacer | Accessory::Justifier))
    }

    /// Eligible horizontal coordinates on this raster line, one per receptive gun.
    /// Re-query after host input, console commands or an optical detection.
    pub fn gun_targets(&self, y: u16) -> impl Iterator<Item = u16> + '_ {
        self.state
            .ports
            .iter()
            .filter_map(move |p| p.peripheral.gun_target(y, self.cfg.gun))
    }

    /// Deliver an active raster dot at its MD tick.
    pub fn beam(&mut self, x: u16, y: u16, at: u64, out: &mut (impl LineSink + ?Sized)) {
        if self.reach(at, out) {
            for port in &mut self.state.ports {
                port.peripheral.beam(x, y, at, &self.cfg);
            }
        }
    }

    /// Apply a bus effect with the composition's concrete line sink.
    pub fn change_with_lines(
        &mut self,
        req: &CycleReq,
        effect: Time,
        out: &mut (impl LineSink + ?Sized),
    ) {
        let Some(index) = register(req) else { return };
        if effect.domain != DomainId::Md || !self.reach(effect.edge, out) {
            return;
        }
        let at = effect.edge;
        if req.kind.is_write() {
            if !req.strobes().1 {
                return;
            }
            let [byte, ..] = req.data.to_le_bytes();
            match index {
                1..=3 => self.state.ports[index - 1].data = byte,
                4..=6 => self.state.ports[index - 4].control = byte,
                7..=15 => {
                    let uart = &mut self.state.ports[(index - 7) / 3].uart;
                    match (index - 7) % 3 {
                        0 => uart.write(byte, at, self.cfg.identity.pal, self.cfg.uart_phase),
                        1 => return,
                        _ => uart.configure(byte, at, self.cfg.identity.pal, self.cfg.uart_phase),
                    }
                }
                _ => return,
            }
        } else if matches!(index, 8 | 11 | 14) {
            self.state.ports[(index - 8) / 3].uart.read_effect();
        } else {
            return;
        }
        self.sync(at, out, false);
    }

    /// Advance scheduled I/O edges with the same statically selected sink.
    pub fn advance_with_lines(&mut self, to: Time, out: &mut (impl LineSink + ?Sized)) {
        if to.domain != DomainId::Md || to.edge < self.state.reached {
            return;
        }
        let mut at = self.state.next();
        while at < to.edge {
            for port in &mut self.state.ports {
                port.tick(at, &self.cfg);
            }
            for slot in &mut self.state.ea.slots {
                slot.pad.tick(at);
            }
            self.sync(at, out, true);
            at = self.state.next();
        }
        self.state.reached = to.edge.min(NEVER - 1);
    }

    fn reach(&mut self, at: u64, out: &mut (impl LineSink + ?Sized)) -> bool {
        if at < self.state.reached || at == NEVER {
            return false;
        }
        self.advance_with_lines(Time::md(at), out);
        true
    }

    fn sync(&mut self, at: u64, out: &mut (impl LineSink + ?Sized), apply_due: bool) {
        let ea = &mut self.state.ea;
        let [one, two, ext] = &mut self.state.ports;
        for port in [&mut *one, &mut *two, &mut *ext] {
            port.command(at, &self.cfg, apply_due);
        }
        if ea.enabled {
            ea.advance_th(one.command_th(), one.th_floating(), at, self.cfg.pad);
        }
        let ea_pins = ea.enabled.then(|| ea.pins(two.console()));
        for (port, override_pins, pullup) in [
            (one, ea_pins, self.cfg.pullup[0]),
            (two, ea.enabled.then_some(Pins::OPEN), self.cfg.pullup[1]),
            (ext, None, self.cfg.pullup[2]),
        ] {
            port.resolve(override_pins, pullup, at);
        }
        let hl = !self.state.ports.iter().any(Port::interrupt);
        if hl != self.state.hl {
            self.state.hl = hl;
            out.drive(self.cfg.hl, u8::from(hl), Time::md(at));
        }
        let values = self.state.values(&self.cfg);
        for (idx, line) in self.cfg.port_lines.into_iter().enumerate() {
            let index = idx + 1;
            let level = values[index] & 0x7f;
            if let Some(line) = line {
                if level != self.state.registers[index].current & 0x7f {
                    out.drive(line, level, Time::md(at));
                }
            }
        }
        for (history, value) in self.state.registers.iter_mut().zip(values) {
            history.set(value, at);
        }
    }
}

impl IoState {
    fn values(&self, cfg: &Config) -> [u8; 16] {
        let [a, b, c] = &self.ports;
        [
            cfg.identity.version(self.disk_present),
            a.data_read(),
            b.data_read(),
            c.data_read(),
            a.control,
            b.control,
            c.control,
            a.uart.tx,
            a.uart.rx,
            a.uart.status(),
            b.uart.tx,
            b.uart.rx,
            b.uart.status(),
            c.uart.tx,
            c.uart.rx,
            c.uart.status(),
        ]
    }

    /// The next edge at which an output changes, and the edge the device
    /// has reached. A composition checks both against its cut.
    #[must_use]
    pub fn times(&self) -> (u64, u64) {
        (self.next(), self.reached)
    }

    fn next(&self) -> u64 {
        let ports = self.ports.iter().map(Port::next).min().unwrap_or(NEVER);
        let ea = self
            .ea
            .slots
            .iter()
            .map(|slot| slot.pad.next())
            .min()
            .unwrap_or(NEVER);
        ports.min(ea)
    }
}

fn register(req: &CycleReq) -> Option<usize> {
    if matches!(req.kind, CycleKind::Pin | CycleKind::Iack) {
        return None;
    }
    if !matches!(req.size, Size::Byte) && (req.size == Size::Long || req.addr & 1 != 0) {
        return None;
    }
    if (0xa1_0000..=0xa1_001f).contains(&req.addr) {
        Some(((req.addr & 31) >> 1) as usize)
    } else {
        None
    }
}

impl Target for Io {
    fn respond(&self, _: &CycleReq, grant: Time) -> Response {
        if grant.domain != DomainId::Md {
            return Response::Open;
        }
        let effect = Time::md(deadline(grant.edge, self.cfg.effect_ticks));
        Response::Timed {
            effect,
            ready: effect,
        }
    }

    fn sample(&self, req: &CycleReq, effect: Time) -> (u32, CycleStatus) {
        let Some(index) = register(req) else {
            return (0, CycleStatus::OpenBus);
        };
        if effect.domain != DomainId::Md {
            return (0, CycleStatus::OpenBus);
        }
        let byte = self.state.registers[index].sample(effect.edge);
        let data = match req.size {
            Size::Byte => u32::from(byte),
            Size::Word => u32::from(u16::from_be_bytes([byte; 2])),
            Size::Long => 0,
        };
        (data, CycleStatus::Ok)
    }

    fn change(&mut self, req: &CycleReq, effect: Time, out: &mut dyn LineSink) {
        self.change_with_lines(req, effect, out);
    }
}

impl Device for Io {
    fn advance(&mut self, to: Time, out: &mut dyn LineSink) {
        self.advance_with_lines(to, out);
    }

    fn next_output_change(&self) -> Time {
        Time::md(self.state.next())
    }
}

impl Stateful for Io {
    type Scalars = IoState;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"MDIO";
    const VERSION: u16 = 3;

    fn config(&self) -> &Config {
        &self.cfg
    }

    fn save_scalars(&self, out: &mut IoState) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &IoState) {
        self.state = *src;
    }

    fn validate(state: &IoState, cfg: &Config) -> Result<(), StateError> {
        if state.next() < state.reached
            || state.reached == NEVER
            || state.ports.iter().enumerate().any(|(i, port)| {
                let device = &port.peripheral;
                !port.uart.valid()
                    || device.kind != Accessory::Activator
                        && device.activator != activator::Activator::power()
                    || if device.kind == Accessory::XbandKeyboard {
                        i != PortId::Two as usize || !device.xband.valid()
                    } else {
                        device.xband != xband::XbandKeyboard::power()
                    }
            })
            || state
                .values(cfg)
                .into_iter()
                .zip(state.registers)
                .any(|(value, reg)| value != reg.current || reg.changed > state.reached)
            || state.hl == state.ports.iter().any(Port::interrupt)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

impl IoState {
    /// Visit MDIO at the composition's instance path, accepting v1 and v2 Files.
    ///
    /// # Errors
    /// Invalid or incompatible file chunks are rejected by the visitor.
    pub fn visit_file<V: file::Visitor>(
        &mut self,
        path: [u8; 4],
        visitor: &mut V,
    ) -> Result<(), file::Error> {
        visitor.instance(
            path,
            &file::Schema {
                tag: Io::CHUNK,
                version: Io::VERSION,
                previous: Some(from_v2),
            },
            self,
        )
    }
}

#[cfg(test)]
#[test]
fn file_layouts_are_registered() {
    assert_eq!(file::layout::<IoStateV1>(), 0xcad6_54e7_ac7e_aa5a);
    assert_eq!(file::layout::<IoStateV2>(), 0xeb01_5abe_1563_2681);
    let digest = file::layout::<IoState>();
    assert!(
        file::locked_layout(*b"MDIO", 3) == Some(digest),
        "append schema: 4d44494f 3 {digest:016x}"
    );
}
