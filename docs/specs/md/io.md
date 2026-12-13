<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — md/io: I/O chip and controllers

- System / chip: Mega Drive, YM6046 and integrated successors
- Status: draft, S43; revised after independent review R43 (see [Revision history](#revision-history)); Justifier select/acquisition amended 2026-12-07

This is the MD-side interface for bare MD, Mega CD, 32X and combined configurations. The register map and wire protocols below are sufficient for normal transactions. Timing cases marked `unknown` require measurements. Source keys resolve in [References](#references). In bit tables, fields run from most to least significant, constants are physical levels, and a named pad button stands for its active-low level unless specified otherwise.

## Bus and pin model

| Register | Port 1 | Port 2 | Port 3 / EXT | Access |
|---|---:|---:|---:|---|
| Version (global) | `$A10001` | — | — | R |
| Data | `$A10003` | `$A10005` | `$A10007` | R/W |
| Control | `$A10009` | `$A1000B` | `$A1000D` | R/W |
| TxData | `$A1000F` | `$A10015` | `$A1001B` | R/W |
| RxData | `$A10011` | `$A10017` | `$A1001D` | R |
| S-Ctrl | `$A10013` | `$A10019` | `$A1001F` | R/W configuration, R status |

Register addresses are the odd-byte addresses. Aligned word writes use the low byte, and upper-byte-only writes have no register effect. The low byte of a word read is defined. For the upper lane and aliasing, see [Divergences](#divergences). Baseline decode is `$A10000–$A1001F`: in the FC1004 model both the read drive and the write strobes require address bits A4–A6 clear, so `$A10020–$A100FF` is neither read nor written by the chip, matching the float/discard baseline of the [bus spec](bus.md) (prior discussion). [FC] 357–365, 425 (`single-source`). All three ports have the same register layout, independently of physical connector availability. [MD], pp. 72–75 (`official`), [FC] 355–384 for write strobes (`single-source`).

| Data bit | 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|
| Port signal | internal | TH | TR | TL | Right | Left | Down | Up |
| Front DE-9 pin | — | 7 | 9 | 6 | 4 | 3 | 2 | 1 |
| Rear EXT pin | — | 8 | 6 | 9 | 2 | 3 | 4 | 5 |

Front connector pin 5 is supply and pin 8 is ground. EXT pin 1 is supply and pin 7 is ground on boards that expose it. The front ports have 330 Ω series resistors on TH and TR; the EXT port has none. This is electrical context for the per-profile settle model, not a timing value. [MD] pp. 73–75 (`official`), [CM] §3.1 and [EXT] (`single-source` for connector details and resistors).

- **Data writes** store all eight bits, even for pins configured as inputs. **Control writes** store all eight bits and change the port drive at the write effect. For bits 6–0, Control 1 drives the stored Data bit, Control 0 releases the pin for input. S-Ctrl overrides the direction and function of TR and TL as described below. A direction change can therefore create a real pin transition without a Data write. Changing the hidden input-mode latch has no effect on the pin until it becomes an output. [MD] pp. 74–75 (`official` for direction), [FC] 34–50, 171–185 and [GX] 374–416 (`consensus` for latch and direction, [FC] `single-source` for UART overrides).
- **Data reads** return the stored bit 7, driven output levels and received input levels. Unconnected inputs settle high. Parallel output reads select the console drive even if the peripheral also drives that pin. Electrical contention behavior is board/device dependent and remains unknown. [CM] §§3.0–3.1 (`hw-measured` for bit 7 and open readback), [FC] 34–48, 171–185, 253–299 and [GX] 451–471 (`consensus` for logical readback).
- **Power-on observations.** MacDonald's US pre-TMSS register dump has Version `$A0`, Data `$7F`, Control `$00`, TxData `$FF`, RxData `$00` and S-Ctrl `$00` on all three ports. Thus all lines are initially inputs in this observation. Data low-bit latch contents require switching direction before any Data write. For emulator reset choices and evidence limits see [Divergences](#divergences). [CM] §3.0 (`hw-measured` for observed bytes). Devices start their own power-on state with port power. CPU reset and an interruption of port power are separate inputs to the model ([U-0086](../../unknowns/U-0086-md-68k-reset-instruction-peripherals.md) and [U-0170](../../unknowns/U-0170-md-io-revision-bus-matrix.md)).

### Version and machine identity

| Bits | Field | Meaning |
|---|---|---|
| 7 | MODE | 0 domestic, 1 overseas |
| 6 | VMOD | 0 NTSC, 1 PAL. Region strap, independent of any hypothetical oscillator replacement |
| 5 | DISK | 0 disk present, 1 absent. Sega describes the planned FDD, and a fitted Sega CD asserts the signal |
| 4 | Reserved | 0 on the observed pre-TMSS machine and FC1004 model |
| 3–0 | VER | Board version nibble. Early pre-TMSS is 0, observed US Genesis 2 is 1, FC1004 model uses 1 |

[MD] p. 72 (`official` for fields and early version), [CM] §3.0 and [CDDET] (`hw-measured` for their examples), [FC] 220–251 (`single-source` for the model), [IOW] Version Register (`single-source` for straps).

With revision zero and no CD the regional bytes are `$20` Japan NTSC, `$A0` export NTSC, `$E0` export PAL. Domestic PAL straps would give `$60` by the encoding. With revision one add one. With disk detect active subtract `$20`. For example, the reported Genesis 2 changes from `$A1` to `$81` on fitting Sega CD. Model the fields as board identity plus the disk-detect line. A cartridge 32X has separate identification at `$A130EC` and does not supply a disk unit in the ordinary MD + 32X configuration. A 32X CD composition uses the base MD board revision and the CD detect line. Composite examples follow the field semantics; 32X bus forwarding and integrated/regional board census remain open. [MD] p. 72, [CDDET], [32X] system register map, [GX] 291–317 and [AR] 3–14 (`consensus` for the conventional configurations). See [U-0053](../../unknowns/U-0053-x32-z80-busreq-through-32x.md) for the related 32X forwarding uncertainty and [U-0170](../../unknowns/U-0170-md-io-revision-bus-matrix.md).

### Scheduling and /HL

Use [ADR-0002](../../adr/0002-timebase-and-scheduling.md) §§2, 3.6, 4.1, 6, 8. Timestamp Data/Control/S-Ctrl effects, attach/detach and external inputs in MD ticks, with 3 ticks per MCLK and 21 per 68000 clock. Separate console drive, external drive and received levels. Advance a device through each pending output change before a later read effect. Use the received value strictly before the sample (E3), including for edge counting, and preserve pending transitions, line histories and device phases across scheduler cuts and save/restore. Host key/button/motion events change device inputs at their recorded time. A DATA read samples lines and does not clock a pad, mouse or tap. RxData has the documented receive side effect below. In the FC1004 model the Data, Control, S-Ctrl and TxData registers are latches opened while `/IO` and `/LWR` are both low; the stored value and the pin drive change when the strobe is released, not on a VCLK edge (a harness Data write held TH at its old level for the whole strobe). Treat strobe release as the lead for the write effect point. [FC] 34–53, 355–384 (`single-source`, die-derived). The physical clock phase of bus effect and the receiver setup/hold window are open in [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md), [U-0059](../../unknowns/U-0059-all-same-edge-grants-reset-phase.md) and [U-0127](../../unknowns/U-0127-receiver-equal-samples-other-chips.md).

Control bit 7 enables the port's TH contribution to active-low `/HL`. On FC1004 the contribution is the logical condition “Control bit 7 set and resolved TH low.” It includes console-driven TH. The enabled receive-ready sources described below join the same active-low line. Thus `/HL` is high only when all contributors are inactive. Enabling a source that is already low can assert the line, and a second assertion while another source holds it low creates no new falling edge. These are consequences of the [FC] logic, 167–185, 442–450 (`single-source`, die-derived). [MD] pp. 73, 75 identifies the two interrupt enables (`official`).

The VDP consumes the resulting `/HL` line. The project VDP spec (`crates/top-vdp/src/lib.rs`) uses its falling edge to set pending external interrupt when VDP register `$0B` bit 3 (IE2) is enabled and to capture HV if register `$00` bit 1 (M3) is enabled. Absent capture, HV remains live when M3 is clear. The VDP owns the pending bit, level-2 acknowledge and /IPL presentation. The 68000 then uses its normal priority, mask and /IPL sample rules in [m68000.md](m68000.md). The active edge is the falling edge of HL: the Technical Overview's external-interrupt timing diagram shows the interrupt and the counter latch at the HL input pin's high-to-low transition ([MD] p. 17, `official`), and the FC and NV die-derived models agree. The p. 35 sentence “HL goes high” is a wording inconsistency inside the same manual. Whether an edge seen with IE2 clear leaves a pending interrupt is [U-0173](../../unknowns/U-0173-md-vdp-ext-pending-without-ie2.md). The still-unmeasured capture point is [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md); see [Light guns](#light-guns).

### Built-in UART

The UART is independent of the peripheral nibble handshakes. S-Ctrl bits:

| Bit | Field | Behavior |
|---:|---|---|
| 7–6 | BPS1:0 | Rate select below |
| 5 | SIN | 1 forces TR input to the UART, 0 selects parallel TR |
| 4 | SOUT | 1 forces TL output from the UART, 0 selects parallel TL |
| 3 | RINT | Enables receive-ready contribution to `/HL` |
| 2 | RERR | Read only, indicates receive error |
| 1 | RRDY | Read only, a receive byte has been deposited |
| 0 | TFUL | Read only, the transmit holding register is full |

[MD] p. 75 (`official`), [FC] 34–50, 160–168, 309–352, 370–384, 442–445 (`single-source` for override and ready logic). The RxData read returns the receive latch and clears both RRDY and RERR on FC1004. Reading S-Ctrl observes them. Ready drives the enabled IRQ contribution as a level until RxData is read, independent of whether the VDP has acknowledged the interrupt. Writing RxData has no effect. TxData reads the last written value. [FC] 52–54, 103–108, 160–168, 309–352, 370–384 (`single-source`). A TxData write sets TFUL and the transmitter consumes it after the normal delay whether or not SOUT is set; with SOUT clear only the TL pin keeps its parallel function. Do not leave TFUL stuck when serial out is disabled: ares keeps TFUL clear on write because The Animals! writes TxData without serial output and must not hang. [FC] 75–108 harness run (`single-source`), [ARUART] 41–45 (`single-source`, compatibility lead). The [UART] project is a functional hardware cross-check of ordinary operation: the console linked at 4800 bit/s to a PC USB-TTL UART, transmitting an ASCII stream and receiving on interrupt (its polled receive is reported unreliable above 1200 bit/s). It exercises only bytes below `$80`.

| Bits | Nominal bit/s | Nominal µs per bit | FC1004 VCLK periods per bit, NTSC / PAL | FC1004 MD ticks per bit, NTSC / PAL |
|---|---:|---:|---:|---:|
| 00 | 4800 | 208⅓ | 1600 / 1584 | 33600 / 33264 |
| 01 | 2400 | 416⅔ | 3200 / 3168 | 67200 / 66528 |
| 10 | 1200 | 833⅓ | 6400 / 6336 | 134400 / 133056 |
| 11 | 300 | 3333⅓ | 25600 / 25344 | 537600 / 532224 |

Nominal values are [MD] p. 75 (`official`). Exact periods in the right columns are derived from the FC1004 model: the free-running prescaler reloads to 156 (NTSC) or 157 (PAL) and runs through 255, giving 100 or 99 VCLK periods per oversample period at 4800. The other oversample periods multiply by 2, 4, 16. A UART bit occupies 16 oversample periods. [FC] 55–73, 187–208 (`single-source`, die-derived).

For a normal transfer, an enabled TX idles high. Drive start low, eight data bits least-significant first and stop high, for 10 bit periods total, with the first edge on the next transmit bit clock after the write (FC: 589–591 VCLK after a write at 4800 NTSC in the harness). Framing evidence: [BL] 1229–1235 (`single-source`), [IOW] Serial (`single-source`) and the [UART] PC link, which interoperates with a standard PC UART for bytes below `$80` (`single-source`, hardware). The FC1004 model confirms the bit period and the order of d0–d6 but always transmits d7 as 1, so it is not evidence for the eighth bit (see the probe paragraph). TFUL clears one bit period after the start edge in FC. BlastEm double-buffers (TFUL clears when the frame starts and a second byte waits for the next frame); FC does not (a second write while TFUL is set replaces the staged byte, and a write after TFUL clears produced no second frame). Model the BlastEm double buffer as the `single-source` interim and keep the FC divergence on record. The receiver is `unknown` beyond its register contract: the start qualification, sample point, framing-error rule and the deposit instant of RxData have no working reference, because the FC receive path does not complete a frame. Schedule real pin changes on the UART clocks. Framing, holding-register behaviour, the receiver and the abnormal cases (full-buffer writes, malformed starts, disabled directions, mid-frame rate changes) are [U-0171](../../unknowns/U-0171-md-io-uart-framing-receiver-timing.md). [FC] 52–168, [BL] 1208–1257, 1504–1516, 1849–1878, [IOW] Serial.

Two standalone probes of the pinned [FC] model (the S43 author's and the R43 reviewer's) drove VCLK and bus strobes and logged TL, TFUL, RRDY and RxData. Both agree on these results. All eight rate/region combinations match the table above. TFUL clears one bit period after the start edge. The transmitter always sends data bit 7 as 1: `$00` and `$80`, and likewise `$7F` and `$FF`, give identical frames, because the shift path keeps only six bits after the first shift. `$96` cannot show this. With TL fed back to TR (S-Ctrl `$38`, `$30`, `$18` or `$10`) RRDY never sets; the receive state machine does not finish a frame, and its shifter assembles bits most-significant first. Queued writes behave as described above. These are model limitations. They are not hardware behaviour, and the receive path and bit 7 must not be implemented from them. [FC] 52–168, 187–208, 454–464 (`single-source` for the model). [UART] establishes ordinary transmission of bytes below `$80`, and interrupt-driven reception, on hardware.

## 3-button and 6-button pads

Set TH output, leave bits 5–0 as inputs and idle TH high. A pad responds to the physical TH level and transitions. Three-button pad data:

| TH | D5 | D4 | D3 | D2 | D1 | D0 |
|---|---|---|---|---|---|---|
| 1 | C | B | Right | Left | Down | Up |
| 0 | Start | A | 0 | 0 | Down | Up |

Simultaneous opposed inputs can occur and must be independently visible at the pins. [SMPC] table 3.25 (`official`), [TB] Appendix/technical corrections on simultaneous direction inputs (`official`).

For the six-button pad, begin at phase 0 with TH high after idle. Number both the initial high read and the states reached after each transition. The three noteworthy states are reads 5, 6 and 7 when numbering reads starting with the first **low** after idle and using one-based numbers. Count edges even if software skips a read.

| Read starting at first low | TH | Phase after settled transition | D5 | D4 | D3 | D2 | D1 | D0 |
|---:|---:|---:|---|---|---|---|---|---|
| initial idle | 1 | 0 | C | B | Right | Left | Down | Up |
| 1 | 0 | 1 | Start | A | 0 | 0 | Down | Up |
| 2 | 1 | 2 | C | B | Right | Left | Down | Up |
| 3 | 0 | 3 | Start | A | 0 | 0 | Down | Up |
| 4 | 1 | 4 | C | B | Right | Left | Down | Up |
| 5 | 0 | 5 | Start | A | 0 | 0 | 0 | 0 |
| 6 | 1 | 6 | C | B | Mode | X | Y | Z |
| 7 | 0 | 7 | Start | A | 1 | 1 | 1 | 1 |
| 8 onward | alternates | post-sequence | 3-button table | | | | | |

The ID, extra and trailer phases are therefore reads 5–7 in this counting, equivalently zero-based reads 4–6 after the first low. The Sega table counts the initial idle as its first read and puts them at data 6–8. Implement using a count of low-to-high edges since reset: 2 plus low yields ID, 3 plus high yields extras, 3 plus low yields trailer, and 4 or more gives ordinary data until timeout. A repeated level does not advance it. After timeout return ordinary data for the current TH. [SMPC] table 3.26 (`official` for valid sequences); [GP] 100–221 (saturating count), [BL] 1259–1334, 1561–1587 (unbounded 16-bit count, only 2 and 3 decode specially) and [AR6] 59–106 (count saturating at 4) agree that every rise after the third gives ordinary data until timeout (`consensus`), and the coarse [PADPC] trace agrees (`hw-measured`, coarse). No reference wraps the count.

- **Mode.** On a wired Sega pad, Mode held at power-on selects three-button behavior. Otherwise the Mode key participates in the extended nibble. The cordless pad has a different mode-selection procedure using Mode+X+C after powering the receiver. [6B] pp. 1–2 and [TB] #27 §3 (`official`). Preserve the wired mode across ordinary reads and timeout resets. Exact electrical latch sampling is open in [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md).
- **Settle.** Sega requires 2 µs after a TH change for either pad (four 68000 NOPs, 16 CPU clocks or 336 MD ticks). 2 µs is about 15.34 NTSC or 15.20 PAL CPU clocks. A hardware-report lead gives ~200–600 ns for six-button output changes with driven TH, about 1.5–4.6 68000 clocks. GX cites an MK-1650 release-to-input effect and keeps the low decode for 172 MCLK (516 ticks, ~3.20 µs NTSC). BlastEm distinguishes the peripheral threshold (210 MCLK, 630 ticks) from input readback (84 MCLK, 252 ticks). Treat Sega's interval as a valid software read bound and use per-profile output/pull-up delays for reads before that interval, with [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md) tracking the missing per-pin traces. [TB] #27 §1, [SMPC] tables 3.25–3.26 (`official`), [PADCAP], [GP] 111–119, 183–221 and [BL] 547–570, 1259–1334, 1837–1841 (`single-source` per reported/model value).
- **Timeout.** ~1.5 ms is a rough description, not a universal threshold. Sega requires over 2 ms TH high between acquisitions. A PC-timer hardware report gives 1.1 ms to get its first two rising edges, ~1.6 ms for reliable data from the first rise and ~1.8 ms before re-entry, and attributes variation to an RC candidate. MacDonald gives about 8192 CPU clocks or less (~1.07 ms NTSC). BlastEm restarts a 56,000 MCLK deadline on every TH transition, rising or falling (~1.043 ms NTSC, 168,000 ticks); ares restarts ~1.6 ms on each rise; GX restarts 27 line refresh calls on each rise (92,340 MCLK or ~1.72 ms NTSC on 3420-MCLK lines, with line phase quantization). [PADPC] instead times its windows from the **first** rise of the sequence (re-entry blocked for 1.8 ms after it, data reliable for 1.6 ms after it), which is a one-shot, not a retriggered deadline. Every MD machine selects the PADPC first-rise origin and a 1.8 ms deadline in emulated time. The coarse hardware measurement shows a re-entry window measured from the first rise. BlastEm’s every-edge rule extends that window during continuous polling, keeping the pad in its saturated phase until polling stops. The I/O component retains the three origins as accessory-profile options. Exact origin, refresh edge and expiry tie remain [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md). [SMPC] p. 90 (`official` safe interval), [PADPC] (`hw-measured`, coarse), [CM] §3.2, [BL] 547–552, 1259–1334, [AR6] 20–29, 99–106 and [GP] 76–84, 194–201 (`single-source` per estimate/model).
- **Fast-poll failures.** Early reads can sample a previous or transient mux response. Multiple otherwise legal three-button reads in one burst can reach the six-button signature and hide directions. The reported Ms. Pac-Man burst has three pulses in 100 µs. GX models Decap Attack's low decode after direction release; the Trouble Shooter / Battle Mania compatibility reports involve Control writes changing TH. Track these separately from game reports such as Golden Axe II and Forgotten Worlds, which demonstrate a pad-type symptom with the precise cause unverified. [TB] #27 §1 (`official`), [PADCAP], [GP] 111–119 and known-bugs MD-093/117/129 (`single-source`).

## Nibble-handshake peripherals

For these devices the console typically sets Control to `$60`, drives TH and TR, and samples TL and D3–D0. The idle/end command drives both TH and TR high. On a normal request TH falls with TR still high. The first identification nibble becomes available on that selection, then each alternating TR request advances one nibble when the device acknowledges it by matching TL to TR. Between request and acknowledgment the host must treat the nibble as unstable. A host poll timeout should terminate the transaction by returning to idle. A timeout loop in software measures a failure to acknowledge, and gives no intrinsic accessory timeout. [SMPC] direct-mode protocols, tables 3.29, 3.31, 3.38 (`official`), [TB] #27 §2 (`official` for MD mouse).

For two-sample peripheral detection, write Control `$40` (TH output, TR and TL left as inputs) and take D3–D0 once at each TH level after settling. Each nibble is folded into a pair: the OR of D3/D2 is the upper bit and the OR of D1/D0 is the lower bit. Concatenate the pairs for high then low. Conventional settled IDs are pad `D`, mouse `3`, Team Player `7`, Saturn keyboard family `5`, Justifier `1`, Menacer `0`, and open connector `F`. This probe changes TH and can consume a six-button phase; a six-button pad caught at its ID phase gives `C` instead of `D` ([SMPC] p. 90, `official`; [ID] lists `$0C`). All modern transaction tables below refer to raw pin nibbles, before this folding. [TB] #27 §1, [SMPC] Ch. 3 (`official` for algorithm and pad/mouse/tap), [ID] and [GUN] pp. 4, 8 (`single-source` for the gun IDs).

### Sega Mouse and Mega Mouse

The Sega Mouse and North American Mega Mouse share the transaction. The North American model adds middle and Start buttons; the Japanese/European model has left and right. Use a model attachment with the absent buttons permanently clear. [MOUSE] regional variants (`single-source`), [SMPC] tables 3.29 and 3.35 (`official` for format).

| State | TH | TR after write | TL when ready | D3–D0 |
|---|---:|---:|---:|---|
| Idle / end | 1 | 1 | 1 | `0` |
| 1 | 0 | 1 | 1 | `B` |
| 2 | 0 | 0 | 0 | `F` |
| 3 | 0 | 1 | 1 | `F` |
| 4 | 0 | 0 | 0 | Y overflow, X overflow, Y sign, X sign |
| 5 | 0 | 1 | 1 | Start, middle, right, left (pressed = 1) |
| 6 | 0 | 0 | 0 | X bits 7–4 |
| 7 | 0 | 1 | 1 | X bits 3–0 |
| 8 | 0 | 0 | 0 | Y bits 7–4 |
| 9 | 0 | 1 | 1 | Y bits 3–0 |

[TB] #27 §2 and [SMPC] table 3.29 (`official`); note the sign/payload disagreement below. With the idle identification read this is ten reads. Return to `$60` when finished; Sega warns of abnormal operation beyond the 11th state. The reset/readiness protocol in the related Saturn manual exposes TL low during initialization and high when ready. While TH is high, dropping TR requests reset, TL low acknowledges it, and returning TR high starts initialization. This has official provenance for the related Saturn mouse. Eke's MD hardware-test thread records missing acknowledgments when re-entering TH-low from an improperly ended transaction. [TB] #27 §2, [SMPC] tables 3.27–3.29, [MT] July 9 hardware report (`hw-measured` for the reproducible MD cases). Internal timeout, power-on busy duration and reset cases still need MD captures under [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md).

**Interpretation and delivery.** Motion is relative, +X right and +Y up per [MOUSE] (`single-source`). Sign 1 means negative; overflow 1 indicates exceeding the nominal magnitude 255; buttons are active high ([TB] #27 §2, [SMPC] table 3.29, `official`). The documentation labels the bytes absolute magnitudes. [MOUSE], [GM] 59–111 and [BL] 1590–1645 use low bytes of signed deltas. For that model encode `delta mod 256`, and for a negative nonzero byte decode by subtracting 256. A sign set with magnitude byte zero is an explicit discriminator for the [MOUSE] decoder, which treats it as zero. Overflow payload and negative representation on physical Sega and Mega Mouse remain [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md). An implementation must support coherent X/Y across the four data nibbles. BlastEm samples position when the flags acknowledgment completes, carries movement relative to the previous sample, and updates that baseline on end when its counter is nonzero ([BL] 573–594, 1336–1352, 1590–1645, `single-source`; the actual device's movement clear point, buttons sampling point, and abort semantics are open).

**Timing comparator.** For the eight TR toggles after state 1, BlastEm schedules delays of 112, 120, 96, 132, 104, 96, 112, 96 68000 clocks respectively (2,352, 2,520, 2,016, 2,772, 2,184, 2,016, 2,352, 2,016 MD ticks, about 12.5–17.2 µs NTSC). GX waits for two read accesses after a TR transition; its pending TL is inverted TR and changes to matching TR on the third read. That creates a polling-speed dependency. Eke's hardware report shows differing wait counts and failed acknowledgments for different command sequences. The first acknowledgment after leaving the `$60` idle state is much slower than later ones (18–19 polling-loop reads against 0–3), and toggling TR with TH low without a proper `$60` re-initialisation leaves TL high with no acknowledgment. The counts are iterations of the test ROM's polling loop, whose cycle cost is not published, so they rank latencies but do not give times. Star Blade, Cannon Fodder, Shanghai II and Wacky Worlds are reported to depend on acknowledgment latency. Use a time-based state transition, with the delay values tagged according to their provenance, and replay the same wire sequence at different polling rates. [BL] 1191, 1336–1352, [GM] 113–158 (`single-source` each), [MT] (`hw-measured` for wait counts, `single-source` for game effects). See [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md).

### Sega Team Player / Sega Tap

One console port serves four ordered sockets in MULTI mode. Two taps have independent packet state and socket numbering. Idle nibble is `3`, TH-low start nibble is `F` (allow 2 µs), then toggle TR from high to low and alternate, collecting one nibble only after each corresponding TL acknowledgment. Return to idle with TH/TR both high. At power-on TL remains low during initialization and rises when ready. [SMPC] tables 3.30–3.35 (`official`), [TAP] (`single-source` for the physical mode and two-tap arrangement).

| Nibble(s) after the TH-low start | D3–D0 |
|---|---|
| 1–2 | `0, 0` |
| 3–6 | One type nibble per socket 1–4 |
| 7 onward | Payloads for sockets 1–4 in the same order |

| Type | Device | Payload nibbles (each D3 through D0) |
|---:|---|---|
| 0 | 3-button | Right/Left/Down/Up, Start/A/C/B |
| 1 | 6-button | 3-button payload followed by Mode/X/Y/Z |
| 2 | Mouse | flags, buttons, X high/low, Y high/low, as in the standalone mouse |
| F | Empty / unknown | none |

[SMPC] tables 3.31–3.35 (`official`), [TAP] payload directions and omission of empty sockets (`single-source` where not explicit in the manual). Pad buttons here are active low. For the mouse, apply the same representation dispute as for the direct packet. The largest table-defined stream with four mice has 30 nibbles after the start. The tap has a separately timed TL return to idle after end. The manual specifies the ordering, with the exact duration, deadline for short TR pulses, behavior on unplug mid-stream and timing under changes on downstream sockets open in [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md). BlastEm's implementation uses 112 MCLK (16 CPU clocks) per transition after start with an explicit measurement TODO, and GX advances with no timed acknowledgment. BlastEm's branch for identifying a mouse on a tap socket is unreachable ([BL] 661), so it is not evidence for mouse-on-tap payloads. The protocol comprises both IDs and payloads, so a pads-only model is incomplete. [BL] 597–704, 1434–1458 and [GT] 49–157 (`single-source` each).

### EA 4-Way Play

Uses both console ports. Configure Port 1 Control/Data to `$40` and Port 2 Control to `$7F`. Port 2 Data selects the source of the Port 1 D5–D0 reads. No packet header or TL acknowledgment.

| Port 2 Data | Port 1 source |
|---|---|
| `$0C, $1C, $2C, $3C` | Pad 1, 2, 3, 4 respectively |
| `$7C` | ID. D1–D0 read zero. GX and BlastEm use `$3C` for D5–D0 |
| Other | See [Divergences](#divergences) |

TH originates at Port 1. The documented polling pattern drives one TH phase and reads each socket at that phase, then repeats for the next phase. Retain independent downstream six-button state. [EA] documents shared TH and a software wait of a few NOPs after select (`single-source`), [GP] 249–286 and [BL] 1461–1490, 1791–1809 (`consensus` for conventional selection values and ID, `single-source` each for other values). Some Sega multitaps expose EA compatibility in EXTRA mode ([EA], `single-source`); its variant switching and detailed timing are [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md).

## Keyboards

### Saturn keyboard through a passive adapter

Wire the equivalent Saturn signals to the MD port. Start and end use the same three-wire handshake. Idle and first selected identification nibble are both `1`. After selecting, take 12 nibbles by toggling TR first low, then high, and waiting for TL on each. Finish with `$60`. [SMPC] tables 3.13, 3.20 and 3.38 (`official`); [KEY] verifies the MD-side polling format (`single-source` for the adapter).

| Nibble | D3–D0 |
|---:|---|
| 1 | `3`, Saturn peripheral class |
| 2 | `4`, four payload bytes |
| 3 | Right, Left, Down, Up |
| 4 | Start, A, C, B |
| 5 | R, X, Y, Z |
| 6 | L, keyboard type bits 2–0 (zeros in the documented sample) |
| 7 | 0, Caps Lock, Num Lock, Scroll Lock (LED on = 1) |
| 8 | Make, 1, 1, Break |
| 9 | Key code bits 7–4 |
| 10 | Key code bits 3–0 |
| 11 | `0` |
| 12 | `1` |

Make and Break report a key-down and key-up event, respectively. With both clear the key byte is invalid. The compatibility buttons are active low and follow current held keys. Sega maps Right/Left/Down/Up to the matching cursor keys, Start to Esc, and A/C/B/R/X/Y/Z/L to Z/C/X/Q/A/S/D/E respectively. Use one key event per completed packet. Physical retention on partial reads, queue depth/repeat rules, lock reset and acknowledgment latency are [U-0172](../../unknowns/U-0172-md-io-keyboard-timing-variants.md). BlastEm queues make/break events, advances a nibble on each TR toggle while selected and drops the head event at TH-high termination once the code has been read. It leaves compatibility and LED fields constant. [SMPC] table 3.13 and accompanying key table (`official`), [KEY] and [BL] 217–238, 1354–1371, 1649–1718 (`single-source` for the model and extension nibbles).

### Scan codes for the documented US layout

Each row covers 16 values, indexed by the column heading. A dash is unassigned in this table. Cap/Num/Scroll below are physical lock keys. The bytes are key positions and differ from ASCII. [KEY] Scancode list (`single-source`).

| High | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | A | B | C | D | E | F |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 0 | — | F9 | — | F5 | F3 | F1 | F2 | F12 | — | F10 | F8 | F6 | F4 | Tab | Grave | — |
| 1 | — | LAlt | LShift | — | LCtrl | Q | 1 | RAlt | RCtrl | KP Enter | Z | S | A | W | 2 | LGUI |
| 2 | — | C | X | D | E | 4 | 3 | RGUI | — | Space | V | F | T | R | 5 | Menu |
| 3 | — | N | B | H | G | Y | 6 | — | — | — | M | J | U | 7 | 8 | — |
| 4 | — | Comma | K | I | O | 0 | 9 | — | — | Period | Slash | L | Semicolon | P | Minus | — |
| 5 | — | Quote | — | — | LBracket | Equals | — | — | Cap | RShift | Enter | RBracket | — | Backslash | — | — |
| 6 | — | — | — | — | — | — | Backspace | — | — | KP1 | — | KP4 | KP7 | — | — | — |
| 7 | KP0 | KP Dot | KP2 | KP5 | KP6 | KP8 | Esc | Num | F11 | KP Plus | KP3 | KP Minus | KP Multiply | KP9 | Scroll | — |
| 8 | KP Divide | Insert | Pause | F7 | Print Screen | Delete | Left | Home | End | Up | Down | Page Up | Page Down | Right | — | — |

### Other keyboard connections

- **TeraDrive.** Sega's branded PC keyboard belongs on the PC-side keyboard interface. The documented TeraDrive PC↔MD bridge provides separate 68000 bus access and control registers. No bridge register or controller-wire protocol for that branded keyboard was identified. Keep this as a machine-specific PC peripheral in a TeraDrive implementation. [TERA] (`official` for the peripheral offering), [TERARE] and [TERAMAME] (`single-source` for bridge/architecture); [U-0172](../../unknowns/U-0172-md-io-keyboard-timing-variants.md) tracks other alleged Sega-branded MD keyboards without a protocol.
- **Homebrew PS/2.** SMDT documents passive adapters connecting keyboard CLK/DATA to MD D0/D1 or D2/D3. These are open-collector parallel I/O signals used bit by bit, with PS/2 framing, and are independent of TxData/RxData. A PS/2 receiver samples device-to-host data on clock falling edges. Idle releases both lines. An ordinary device frame is start 0, eight LSB-first bits, odd parity and stop 1, with a keyboard-generated 10–16.7 kHz clock. Implement this as a distinct attachment identified by its wiring. The same software also accepts the Saturn adapter above. [SMDT] Devices and Pin configuration, [PS2] (`single-source` for wiring and framing references). Exact homebrew adapter variants and command/response testing are [U-0172](../../unknowns/U-0172-md-io-keyboard-timing-variants.md).
- **Direct PS/2 host input.** Use US scan set 2 for device-to-host make and break traffic. Ordinary releases prefix the make byte with F0, extended releases use E0 F0, and Print Screen and Pause have dedicated sequences. Follow the key-position table for those sequences. [Set 2 key table](https://www.sra.uni-hannover.de/Lehre/WS21/L_BST/doc/ps2keyboardset2.html) (single-source). Host commands and other scan sets are outside the current adapter model.
- **Mega Anser Ten Key Pad.** This Sega MD-port keypad uses TH low and reads ten byte pairs, low nibble with TR high and high nibble with TR low. End with TH/TR high. The documented sample uses three NOPs between request and read (12 CPU clocks, 252 MD ticks), with no TL polling. Its byte/bit map, numbering the first byte 1, is 1:[7 Delete, 6 Cancel], 3:[7 Previous, 5 Kanji conversion], 4:[7 Execute, 6 Kana/Kanji, 4 Disconnect], 5:[7–0 digits 7–0], 6:[7 #, 1 digit 9, 0 digit 8], 7:[3 Next, 0 *], 8:[2 Up, 1 Right], 10:[7 Down, 0 Left]. Keys are active high and unlisted bits zero. Two Japanese command labels are unverified. [KEYPAD] (`single-source`).
- **XBAND** is a separate keyboard protocol. BlastEm has an implementation with command/direction changes and buffered scan codes, and the header probe does not uniquely identify it. Keep XBAND as a note for future characterization. [BL] 1372–1432, 1719–1784, [ID] (`single-source`).

## Light guns

The gun is a controller peripheral. In sensing mode it supplies a normally high TH line with an active-low detection pulse. Software normally uses Port 2 and enables its TH contribution to `/HL`, then selects VDP IE2 and, when desired, M3. The button data path is independent of the trigger-to-beam path. Determine the VDP's observed edge in the VDP spec (`crates/top-vdp/src/lib.rs`), and let that device produce the ordinary HV and interrupt effects. [GUN] pp. 1–3, 8–10 (`single-source`), [FC] 167–185, 442–450 (`single-source`, die-derived). The timing of optical detection, TH drive, I/O propagation, and the VDP sample are distinct quantities.

| Device | Console outputs in normal mode | Gun outputs / readback | Idle, reset and selection |
|---|---|---|---|
| Menacer | TR low asserts reset command, TL selects long (1) or short (0) | D3 Start, D2 C, D1 A/trigger, D0 B, active high. TH low for position detection, high otherwise | Short command resets detection count, long command requests button sensing. The IR receiver counts detected raster pulses and signals the selected position on the eighth. Reported reset pulse classes are 2–3 µs and 10 µs |
| Justifier | TR 0 selects primary blue gun, TR 1 selects secondary pink gun. TL 0 enables acquisition, TL 1 resets/disables acquisition. Both are levels | D3/D2 zero, D1 Start, D0 trigger (both active low), TH high idle, low for position. TR/TL read high when inputs in GX | Secondary gun plugs into the primary. The result is the driven TL and TR levels after the write, including a TR change on the arming write. See [Justifier select and acquisition](#justifier-select-and-acquisition) |
| Justifier identification | TH driven high then low, TL/TR inputs | D5/D4 high, D3/D2 zero. D1/D0 both zero at TH high and ordinary button readback at TH low in GX | Settled ID `1` with released buttons |

Menacer command/button interpretation and timing are [GUN] pp. 3–5 (`single-source`, inferred from patent and game transactions), [PAT] Figs. 1–5 and corresponding description (`official` for the described design, exact retail implementation open). GX returns buttons directly and reports unused TL/TR as zero when inputs ([GG] 93–99, 227–234, `single-source`). Justifier pin meanings and the level contract are [Justifier select and acquisition](#justifier-select-and-acquisition). [GUN] pp. 8–10 (`single-source`); [GG] 241–264 is model readback only (`single-source`). GX initializes the selected primary gun and uses TH as an output for the identification reply. Its selection handling ignores the acquisition control in its raster path; this spec does not. The physical width of both types of gun pulses, Menacer reset analog tolerances and Justifier simultaneous trigger/ID behavior remain [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md).

### Justifier select and acquisition

Normal sensing leaves TH an input. The console commands the gun by driving TR (Data bit 5) and TL (Data bit 4). Control bit 7 only joins this port's TH pin to `/HL`. It does not arm or disarm. A TH write, including the identification probe, does not reset, select, arm or disarm.

Acquisition is not a remembered phase. After every Data or Control write effect, replace it from the levels that write actually drives. There is no edge detector and no ordering inside one write. A TR change must not clear a reset or an enable before TL is applied.

| Driven TL (bit 4) | Driven TR (bit 5) | Acquisition | Optical source |
|---|---|---|---|
| 0 | 0 | armed | blue (primary) |
| 0 | 1 | armed | pink (secondary) |
| 1 | 0 | disabled (reset) | none |
| 1 | 1 | disabled (reset) | none |

- **TL high** disables acquisition at once. That is reset. Schedule no optical pulse while disabled. The selected gun still follows TR, so the next TL-low write arms whatever TR is after that later write.
- **TL low** arms the gun TR selects after the same write. A TR change on that write does not cancel the arm.
- **TR change while TL stays high** leaves acquisition disabled and updates the selection. Lethal Enforcers II does this on the middle write of its blue sequence.
- **TR change while TL stays low** leaves acquisition armed and moves the optical source to the newly selected gun. No new TL edge is required.
- **TL high again**, with or without a TR change on that write, disables acquisition.
- **TR or TL not driven** (its Control bit clear) means the console is not presenting a command. Acquisition disables. Do not sample the released pin as a select or an enable. Driving the pins again does not restore the previous result; re-evaluate the levels then driven. A Control write that starts driving a Data latch of `$00` therefore arms blue, and one that releases TR or TL disarms.
- **TH** stays the optical output in this mode: idle high, active low for the position pulse. Width, transport delay, Menacer lead and the VDP latch are unchanged. This section sets none of them. An off-screen pointer still has no raster target. Button readback stays on the path already stated for this device and is not gated here. The observed retail polls read buttons while TL is low.

The pink gun attaches through the blue gun ([LE2MAN] pp. 3, 5, `official` for that wiring). Selecting pink with no second pointer yields no optical target. Two guns of the same colour are outside this model.

```
if TR is not driven or TL is not driven:
    armed = false
else:
    pink = (TR is high)
    armed = (TL is low)
```

The optical pulse uses the existing beam rule only when `armed` is true, and only for the gun `pink` names. Console reset does not add a second acquisition phase: if the port drivers survive, the levels still apply; if they drop, acquisition is disabled. Which latches a reset keeps is [U-0170](../../unknowns/U-0170-md-io-revision-bus-matrix.md).

`docs/specs/TEMPLATE.md` has no `inferred` level. A claim constrained only by what shipped software writes, with no Konami PCB capture, is `single-source` and is marked that way in the claim text. What those writes do not measure stays `unknown` in [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md).

| # | Claim | Citation | Confidence |
|---|---|---|---|
| J1 | While TR and TL are outputs, TR low selects blue and TR high selects pink; TL low enables acquisition and TL high disables it. The result is those levels. Eke has no Konami schematic and did not test the notes on hardware. | [GUN] Justifier DATA register, Button Acquisition and Gun Position, pp. 8–10; [GUN] introduction | `single-source` |
| J2 | A memoryless TL gate plus a TR multiplexer accepts both Lethal Enforcers titles on a stock Mega Drive. That circuit is an adaptor, not a trace of a Konami PCB. Ben Ryves built it from [GUN], so J2 is the same lineage as J1, not a second independent implementation. | [BRY] 18 April 2020 and 29 April 2020 | `single-source` |
| J3 | The retail sequences V1–V4 below end armed on the gun named by the final TR. Constrained by shipped-software behaviour. LE1 `7ac1a9deb0d95cc2cffb0f7a47ddd831d4c3cc8f7013969a27665271bd2e9e0d` writes `$10 → $00` and `$30 → $20`. LE2 `aab816a2f433713eb4fc5377ae265341bd2c72bef9bc7fc41026425944a70ad3` writes `$10 → $30 → $00` (blue) and `$10 → $30 → $20` (pink). | LE1: light-gun-trackpad-investigation.md and [GUN] pp. 9–10. LE2: prior discussion | `single-source` |
| J4 | The Konami consumer manual specifies the jacks, the pink-gun chain, trigger and Start. Those pages do not define TL or TR. The Sega sections this spec already cites for the I/O chip ([MD], [TB], [SMPC]) have no Justifier command section. | [LE2MAN] pp. 3–9 (`official` for those pages); [MD], [TB], [SMPC] | `official` for the Konami pages read; the Sega note is the scope of this spec's citations |

This is not a hack. [HACKS.md](../../process/HACKS.md) is for behaviour the spec cannot justify, gated by a `HackId`, visible at runtime, and paired with a `tech-debt:hack` issue. The level table is the peripheral contract. It is not keyed by a content hash. Do not register a `HACK-` entry for it. If a later PCB trace contradicts the table, replace the table. Do not hide the difference in a title patch.

An implementation that remembers a reset phase, keeps that phase across a TR change, and disarms when TR changes while already armed, also ends V1–V4 armed. That machine is not this contract. It was a sufficient experiment for the LE2 blue symptom (prior discussion); sufficiency is not the spec. V7 stays armed on the newly selected gun. V11 arms on a TL-low write with no preceding TL-high.

#### Test vectors

Assume a Justifier is attached, Control is `$B0` (bit 7 set, TR and TL outputs, TH and D3–D0 inputs), and both guns have on-screen targets, unless the row says otherwise. Start disabled. "Pulse" is which gun may emit one optical TH pulse on the next eligible raster. The other gun must not. These vectors do not change pulse width or transport.

| Id | Writes, in order | End state | Pulse |
|---|---|---|---|
| V1 | `$10`, `$00` | armed, blue | blue |
| V2 | `$30`, `$20` | armed, pink | pink |
| V3 | `$10`, `$30`, `$00` | armed, blue | blue |
| V4 | `$10`, `$30`, `$20` | armed, pink | pink |
| V5 | `$10`, `$30` | disabled, pink | none |
| V6 | V5, then `$00` | armed, blue | blue |
| V7 | V1, then `$20` | armed, pink | pink |
| V8 | V1, then `$10` | disabled, blue | none |
| V9 | V2, then Control `$80` (bit 7 remains set; TR and TL released) | disabled | none |
| V10 | Control `$40`, then Data with TH high, then TH low | disabled; settled ID stays `1` with buttons released | none |
| V11 | Control `$B0` and Data `$00` only, with no earlier TL-high on this attachment | armed, blue | blue |
| V12 | Data latch `$00` while TR and TL are inputs, then Control `$B0` with no new Data write | armed, blue | blue |

V1 and V2 are the two-write form in [GUN] and the LE1 image. V3 and V4 are the LE2 image. V7 and V11 are not in those acquisition routines. They follow J1. Tag tests that exist only to pin V7 or V11 as `single-source`.

#### Implementer checklist

1. Implement the level function above. Do not keep a reset flag that a TR change clears before TL is applied. `Guns::justifier_command` in `crates/top-io/src/gun.rs` does that clear today, so V3 ends disabled and no TH pulse is scheduled. After the change, V1–V4 arm the gun named by the final TR.
2. Update `justifier_acquisition_needs_driven_arm_on_the_selected_gun_single_source`. It writes `$00` then `$20` and expects the following beam to be ineligible. V7 says that beam is eligible for the pink gun. Keep the later Control `$80` case: V9 still disarms, and that beam stays ineligible.
3. Leave `gun_pulse_reaches_hl_only_through_control_bit_7` as it is. Its `$10` then `$00` sequence is V1, and Control bit 7 still only gates `/HL`.
4. Add sequence coverage for V3, V4, V5, V6, V11 and V12. One on-screen pointer per gun is enough. Assert which gun is eligible. Do not assert a new pulse width.
5. Do not change `GunTiming` transport, width, Menacer lead, M3, the HV latch, title offsets or button polarity.
6. Do not add a content-hash special case and do not register a hack. Leave identification readback as it is (V10).

[U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md) still owns a Konami PCB capture of V7 and V11, whether TL high also suppresses buttons, and every optical timing quantity. Do not close it from these vectors.

**Pointer and beam contract.** A frontend may map mouse/touch coordinates through the presented viewport to active VDP coordinates `(x,y)` for the current H32/H40 mode and active height. Pass timestamped coordinates, trigger and auxiliary buttons, and an offscreen indication into the core. This is an emulation interface choice. The gun adapter resolves an eligible hit to a timestamp on the current VDP raster timeline using its configured optical/transport model. Represent that hit as a TH pulse, and let the VDP sample the line using its own clock/edge model. An offscreen pointer has no target raster event in this model. Persist queued pulses and their release times so a scheduler cut cannot erase the event. Capture the H and V counters the VDP actually presents at its latch instant, including counter wraps, subtiming and interlace encoding. If the latch is disabled, subsequent CPU reads see live HV and can differ due to interrupt latency. [ADR-0002](../../adr/0002-timebase-and-scheduling.md) §§3.6, 6; VDP spec (`crates/top-vdp/src/lib.rs`); [GUN] pp. 2–7, 9–11 (`single-source` for software observations).

GX instead checks Y at scanline granularity, offsets it, and synthesizes H from half of X plus a configured per-title offset looked up in an H32/H40 counter table. Its Menacer horizontal scale is 289/320 in cartridge mode or 304/320 in Mega CD mode, with integer truncation, and its table periods are 171 or 210 H counts. It can force a temporary latch with M3 disabled for games that read live HV. These are compatibility choices. [GG] 51–84, 101–165 (`single-source`). Eke's analysis describes raster/IR latency, explains the different title calibration offsets, and reports enabled/disabled latch cases including Lethal Enforcers II versus its predecessor. It explicitly lacks direct physical testing. [GUN] intro and pp. 5–7, 10–11 (`single-source`).

**VDP coordination.** The active edge is HL falling: the Technical Overview's external-interrupt diagram puts the interrupt and the counter latch at the high-to-low transition of the HL input ([MD] p. 17, `official`). The FC1004 logical model drives `/HL` low, and Eke and the project VDP spec describe TH falling. The p. 35 sentence “HL goes high” contradicts the same manual's diagram and is treated as a wording error. The YM7101 VDP model in Nuked-MD samples PEN on HCLK and detects a falling sample transition through its latch pipeline. Use that as a lead for the VDP receiver clock and keep the optical event time separately configurable. Sub-dot setup/hold, the M3-enable capture boundary and IRQ/capture skew remain to be checked on the same bus trace ([U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md)). Nuked-MD also sets the pending source even with IE2 clear and uses IE2 to gate presentation. This differs from the VDP spec's enable-qualified pending rule, and is [U-0173](../../unknowns/U-0173-md-vdp-ext-pending-without-ie2.md). The GX synthetic-latch divergence is recorded here for the VDP workstream. [MD] pp. 17, 35 (`official`), [FC] 442–445, [NV] 418–438, 1464–1483, 1513–1517 and [GG] 132–165 (`single-source` each).

## Legacy pads and accessory notes

- **Master System passive pad.** With MD parallel pins as inputs, D5/D4 are button 2/1 and D3–D0 Right/Left/Down/Up, active low. TH is left open on the passive pad and changing its level does not change the data. A native MD three-button pad can supply SMS button 1/2 via B/C when the SMS host leaves TH high. Software that drives TH low can see A/Start and two forced-low direction lines from the MD pad, so reverse compatibility depends on software port configuration. On the MD compatibility-mode I/O route, the PBC TH control is separate from the 68000 register map above. [SMS] Control Pad and PAL VA1 schematic (`official` for pad wiring), [HW] and [FC] 386–421, 442–450 (`single-source` for compatibility findings).
- **Activator.** Uses TH to delimit a transaction and D0/D1 handshake instead of TR/TL. GX represents the ring as sixteen active-low sensor bits returned through D5–D2 in four groups. Its reset phase drives identification on D2 and later D1 acknowledges D0. No timing claim beyond the GX behavior is made here. [GA] 47–113 (`single-source`).
- **XBAND modem and keyboard.** A separate cartridge/modem system and keyboard protocol. No assumption that either implements the direct MD UART or Saturn keyboard packet is required for S43. See [BL] 1372–1432, 1719–1784 and [XB] (`single-source` documentation leads).

## Divergences

| Subject | Evidence and specification consequence |
|---|---|
| Word high byte and aliases | [MD] p. 74 defines only the low byte. [CM] §3.0 reports corresponding even-byte reads, and [FC] 425–440 and 468–490 includes driving the duplicate byte onto both lanes in MD mode. [AR] 3–14 gates access on the lower lane and mirrors register addressing through `$A100FF`. [FC] 355–360 selects the first 16 words for write and RxData read side effects. Reads and side effects in alias space need separate board tests, [U-0170](../../unknowns/U-0170-md-io-revision-bus-matrix.md). |
| Power-on and resets | [CM] §3.0 has all TxData reads `$FF`. [GX] 291–315 models `$FF/$FF/$FB`; [ARPORT] 42–50 models all `$FF`, initial Data latch `$7F` and retains I/O on soft reset. [FC] 34–54 has Control/S-Ctrl reset gates but leaves Data/TxData latch outside those reset gates; the model's zero-initialized latches are incidental to its initialization. Treat observed boot values and raw hardware reset as distinct, [U-0170](../../unknowns/U-0170-md-io-revision-bus-matrix.md). |
| Serial service | [GX] 419–447 has writable storage and a fixed zero status; [ARUART] 26–50 marks the UART incomplete and leaves TFUL clear on write for The Animals!. [BL] 243–255, 1208–1257 models bytes of ten bit periods with fixed 11186/22372/44744/178976 MCLK bit periods, a double-buffered transmitter and RX-ready clear on read. [FC] gives region-adjusted periods, actual pins, and readiness/error flags, but its transmitter forces data bit 7 to 1, it has no double buffer, and its receiver does not complete a frame. The normal UART contract uses the FC1004 TX bit period as the timing lead and BlastEm's framing and buffering as the interim. [U-0171](../../unknowns/U-0171-md-io-uart-framing-receiver-timing.md) retains framing, receive timing and abnormal cases. |
| Six-button counting | [SMPC] table 3.26 includes both ordinary high/low pairs before the extended reply. [CM] §3.2 attributes the count to falling edges and omits an ordinary pair. [GP] 194–201, [BL] 1259–1334 and [AR6] 102–106 all count rises and give ordinary data after the trailer (saturating, unbounded and saturating respectively); the coarse [PADPC] trace agrees. They differ on the deadline: GX and ares re-arm it on rises, BlastEm on every edge, and [PADPC] times from the first rise. They also differ on a rise produced by releasing an output-low TH to input: GX never counts it and only holds the low decode for 172 MCLK, while BlastEm counts it when its 210-MCLK slow rise completes. Lock long malformed bursts and retry timings to captured accessory profiles once available ([U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md)). |
| Mouse representation and ACK | [TB] #27 and [SMPC] table 3.29 call the movement bytes magnitude. [MOUSE], [GM] and [BL] use low signed bytes. [GM] waits by read count and omits overflow, while [BL] sets overflow, latches position and waits by emulated time. A negative nonzero delta such as −1 distinguishes these encodings (`01` versus `FF`). A sweep spanning ±255 and ±256 distinguishes overflow and signed-zero handling. |
| EA tap routing | [EA] describes shared TH for all sockets and selection on Port 2. [GP] 249–286 sends edges only to the selected pad, updates its selector whenever Port 2 Up and Down are low, and starts on socket 1. [BL] 1461–1490, 1791–1809 sends edges to the selected pad, treats any selector with low nibble `C` as latched, and otherwise enters pass-through (socket 1 to Port 1 and socket 2 to Port 2). For high selector codes 4–7 it supplies the ID signature. Scope guaranteed support to the table transaction, and measure switching mid-edge sequences. |
| Gun latch and polarity | [MD] p. 17's timing diagram shows the falling edge (`official`); p. 35's “HL goes high” contradicts it. [GUN] and [NV] describe or model the falling input, as does VDP (`crates/top-vdp/src/lib.rs`). [NV] sets external pending with IE2 clear; the VDP spec qualifies pending by IE2 ([U-0173](../../unknowns/U-0173-md-vdp-ext-pending-without-ie2.md)). [GG] can force a latch even when M3 is disabled. The S43 model routes the physical falling pulse to the VDP, with the live/latch read rule owned by the VDP. |
| Justifier acquisition | [GUN] pp. 8–10 describes TL as a level switch and TR as a level select, and its published traces are Lethal Enforcers' two-write pairs. A remembered-reset machine that clears that phase on every TR change rejects Lethal Enforcers II blue (`$10 → $30 → $00`) when the clear runs before TL is applied. The contract is the level table in [Justifier select and acquisition](#justifier-select-and-acquisition). [GG] ignores acquisition in its raster path (`single-source`); do not copy that. A Konami PCB trace of V7 and V11 is [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md). |

## Test plan

Existing tests are documented in the test ROM census. The following self-measuring ROMs are proposed probes. Each should record raw input/control/status and a timestamp or calibrated cycle count, plus board, clock, accessory and conditions. Use a pin fixture where software cannot schedule the measured edge. Store only measurements and test source, following the corpus rules.

| Behavior | Existing coverage | Self-measuring test / acceptance |
|---|---|---|
| Register lanes, Version, reset, pins | 240p Test Suite controller and memory viewer for basic function | On revision-labeled boards, read all aliases as even/odd bytes and words, interleave known bus values, try upper-only and lower writes, and test addresses that might decode reads without side effects. Repeat across cold boot and reset button, with and without CD/32X. Preload Data while input, switch direction without rewriting and probe all seven pins, bit 7 and UART overrides. [MD], [CM], [FC], [U-0170](../../unknowns/U-0170-md-io-revision-bus-matrix.md). |
| /HL and VDP | No dedicated gun ROM found in census | Inject TH on ports 1–3 separately and together, including driven-low output. Sweep Control bit 7, IE2 and M3 independently with TH both stable and pulsed, including a pulse with IE2 clear followed by setting IE2 ([U-0173](../../unknowns/U-0173-md-vdp-ext-pending-without-ie2.md)). Test overlap with RRDY. Log HV before/after, /HL, /IPL, acknowledge and capture with pulse edges swept around VDP HCLK, line boundaries and CPU read effect. Verify same-timestamp E3 and save/restore of pending transitions in emulator. [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md). |
| UART | [UART] PC-link project (ASCII out, interrupt-driven receive, 4800 bit/s); no loopback test exists | Loop TL into TR and capture all four rates, both regions. Scope idle and payloads `$96`, `$00`, `$80` and `$FF` (bit 7 both ways), compare transfer duration and status on each bit boundary, then inject bad stop, short start, back-to-back RX with unread data, writes while full, rate/mode changes mid-frame and two ports overlapping. Compare alias read and canonical RxData clear. Write TxData with SOUT clear and time TFUL. [U-0171](../../unknowns/U-0171-md-io-uart-framing-receiver-timing.md). |
| Pads, Mode, SMS | 240p controller test, both pad types (`hw-measured` provenance) | Inject each switch including opposing directions. Sweep read spacing and TH pulse width in CPU-clock steps from the fastest bus sequence to above the 2 µs safe threshold. Run direct and release-to-input edges, timeout re-entry high and low, timeout origin (first rise against last edge), extra clocks beyond the trailer and Mode across power versus reset. Include passive SMS pad and MD TH-low alternate behavior. [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md). |
| Mouse | Eke's Mega Mouse delay test, reported wait counts (`hw-measured`) | For each TH/TR command, sample raw TL and nibble at a known delay. Reproduce valid, aborted, combined TH/TR, post-payload and malformed requests, with unchanged stimulus at multiple host poll densities. Use controlled X/Y movement or a sensor fixture to test sign, overflow, baseline and packet coherency. Run both regional button layouts. [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md). |
| Team Player and 4-Way Play | 240p Test Suite for both Team Player taps (up to eight pads) | Exercise mixed occupied/empty sockets, mouse and pads on Team Player, initialization, abort and immediate restart. Sweep TL delays and use differentiated X/Y and held buttons. On EA select ports 1–4 and ID, change selection while TH is low and high, probe illegal selector and confirm shared or switched downstream TH on a logic analyzer. [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md). |
| Keyboard | No dedicated diagnostic found in the census. SMDT consumes the Saturn and direct PS/2 protocols | With a real adapter on both pin pairs, log the Saturn 12-nibble stream, queue two transitions while reading, terminate at each nibble and verify retention, compare compatibility and lock keys, then exercise PS/2 make/break and startup exchanges. [U-0172](../../unknowns/U-0172-md-io-keyboard-timing-variants.md). |
| Menacer and Justifier | No dedicated ROM found. Authored `testroms/gun` checks the emulator; it does not measure a CRT | Display timed bright windows in H32/H40/V28/V30 and use a calibrated CRT/photodiode fixture. Record earliest detectable hit, TH and /HL pulse widths and phase, latched/live HV and IRQ latency. Sweep two connected guns, trigger buttons during blanking, darkness/offscreen and optical position near edges. For Menacer also vary reset pulse length. On a Justifier, also capture vectors V3, V5, V7 and V11 with TL, TR, TH and /HL on one trace. [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md). |

## New unknowns to file

Filed by the R43 review (numbers U-0170 onward were reserved for this branch):

1. **N1 → [U-0170](../../unknowns/U-0170-md-io-revision-bus-matrix.md)** — I/O revision and bus matrix: Version nibble, bit 4, CD detect on integrated/32X CD models, EXT availability, byte/word upper-lane behaviour, mirrors and side effects, S-Ctrl bit 3 readback, power-on latch values and reset retention across discrete and integrated chips. Related [U-0086](../../unknowns/U-0086-md-68k-reset-instruction-peripherals.md), [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md).
2. **N2 → [U-0171](../../unknowns/U-0171-md-io-uart-framing-receiver-timing.md)** — UART framing (bit 7), holding-register behaviour, receiver sample timing, false-start detection, overrun, TFUL with serial out disabled, idle drive during mode changes, and simultaneous status clear/completion. TH/HL and VDP overlap also belongs to [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md).
3. **N3 → [U-0172](../../unknowns/U-0172-md-io-keyboard-timing-variants.md)** — Keyboard TL latency, partial-packet/queue/repeat semantics, layout/type variants, and the identity and pin protocol of any distinct Sega-branded MD-port keyboard.
4. **Reviewer → [U-0173](../../unknowns/U-0173-md-vdp-ext-pending-without-ie2.md)** — whether an HL falling edge with IE2 clear leaves a pending level-2 interrupt that fires when IE2 is later set.

Timing gaps for the pads, mouse and taps stay in [U-0013](../../unknowns/U-0013-md-peripheral-protocol-timing.md), and gun latch timing in [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md); both were updated with the R43 evidence.

No original MK-1653-50 electrical specification, MK-1638-50 mouse or Sega Tap product specification, discrete UART trace, or retail optical/HL capture with identified hardware was located in the desk archive. The existing U-0013 and U-0014 entries cover the corresponding timing gaps. Research inspected the archived project notes reference index and platform notes (question 1584), Sega documents, published hardware reports, and the pinned emulator/die-model references below.

## References

- **MD** — Sega, [Genesis Technical Overview 1.00](https://www.backoldgaming.com/data/medias/files/documents/Genesis_Technical_Overview.pdf), printed pp. 17 (external-interrupt timing diagram), 35, 72–75. Also archived project notes reference text `segaretro-mega-drive-official/genesistechnicaloverview.txt`.
- **TB** — Sega, [Genesis Software Manual](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf), Technical Bulletin #27 (January 24, 1994), §§1–3 and appended MD manual corrections.
- **6B** — Sega, Software Production Specifications for Mega Drive 6-Button Control Pad (May 14, 1993), pp. 1–2, archived project notes ref `segaretro-mega-drive-official-software-production-specifications-for-mega-drive-6-button-control-pad-14-05-1993`.
- **SMPC** — Sega, [SMPC User's Manual ST-169-R1-072694](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), chapter 3, especially pp. 78–79, 83–84, 89–100. Direct SH-2 mode observes peripheral wire levels.
- **32X** — Sega, [32X Hardware Manual MAR-32-R4-072294](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf), 68000-side system register map and `$A130EC`.
- **CM** — Charles MacDonald, [Sega Genesis hardware notes](https://www.neperos.com/article/picov96e5792f069), §§3.0–3.2.
- **CDDET** — Charles MacDonald, [Mirrored memory areas, Genesis 2 CD-detect observation](https://gendev.spritesmind.net/forum/viewtopic.php?f=5&t=1276), October 20, 2012.
- **IOW**, **EXT** — [315-5309 register and pin notes](https://md.railgun.works/index.php?title=315-5309) and [Plutiedev EXT pinout](https://plutiedev.com/io-pinout#mega-drive-ext-port-pinout).
- **PADCAP**, **PADPC** — [pcm720 captures and pad notes](https://github.com/pcm720/mdpp-r/wiki/Some-notes-on-Mega-Drive-Controller-Pad), and [PC-timer six-button measurements](https://www.gbppr.net/nutsvolts/files/md6bpad-.htm).
- **MOUSE**, **MT** — [Plutiedev mouse protocol](https://plutiedev.com/mouse), and [Mega Mouse Usage, July 2017 hardware test reports](https://gendev.spritesmind.net/forum/viewtopic.php?t=2126).
- **TAP**, **EA**, **ID**, **KEY**, **HW** — Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
- **GUN**, **PAT** — Eke-Eke, [Sega Genesis Lightguns](https://gendev.spritesmind.net/mirrors/eke/gen_lightgun.pdf), July 2008, printed by PDF page order starting at 1. Sega, [US5351969A](https://patents.google.com/patent/US5351969A/en), patent and drawings.
- **BRY** — Ben Ryves, [Light Phaser to Justifier adaptor](https://www.benryves.com/journal/3763159) (18 April 2020: TR selects, TL globally enables) and [completed adaptor](https://www.benryves.com/journal/3763162) (29 April 2020: both Lethal Enforcers titles on a stock Mega Drive). Adaptor evidence, not a Konami PCB trace.
- **LE2MAN** — Konami, *Lethal Enforcers II: Gun Fighters* Sega CD instruction manual (US). Printed pp. 3 and 5: pad in control jack 1, blue Justifier in jack 2, pink gun chained from the blue gun. Pp. 6–9 are play and gun-adjust instructions. No TL/TR encoding.
- **UART** — Richard Hargreaves, [Mega Drive Serial Port](https://github.com/rhargreaves/mega-drive-serial-port), diagnostic ROM and wiring for a 4800 bit/s link to a PC USB-TTL UART (ASCII transmit stream, interrupt-driven receive). Not a loopback test.
- **KEYPAD** — [Plutiedev Ten Key Pad](https://plutiedev.com/ten-key-pad).
- **SMDT** — [SweMonkey/smdt, readme Devices section](https://github.com/SweMonkey/smdt#devices). **PS2** — [IBM PS/2 Model 25 Technical Reference](https://bitsavers.org/pdf/ibm/pc/ps2/PS2_Model_25_Technical_Reference_Jun87.pdf), Keyboard/Auxiliary Device Interface, plus the [Chapweske timing note](https://www-ug.eecg.toronto.edu/msl/nios_devices/datasheets/PS2%20Protocol.htm).
- **TERA**, **TERARE**, **TERAMAME** — Sega [TeraDrive flyer](https://segaretro.org/images/3/35/Teradrive_MD_JP_Flyer.pdf), Mask of Destiny [TeraDrive Hardware Info](https://plutiedev.com/mirror/teradrive-hardware-info), [MAME TeraDrive driver board notes](https://github.com/mamedev/mame/blob/master/src/mame/pc/teradrive.cpp).
- **SMS**, **XB** — Sega [Master System Service Manual](https://www.smspower.org/Development/SegaMasterSystemServiceManual), Control Pad section and PAL VA1 schematic, and [XBAND/Mega Net 2 keyboard investigation](https://gendev.spritesmind.net/forum/viewtopic.php?t=2556).
- **FC**, **NV** — `Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078:iochip.c` and `vdp.c`, respectively, [FC1004 I/O die-derived model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/iochip.c) and [YM7101 VDP model](https://github.com/nukeykt/Nuked-MD/blob/594ca2a494104df559a907db7c8f5602a93b2078/vdp.c). Also examined [YM6046 deroute](https://github.com/emu-russia/SEGAChips/blob/1b378b45c8f0a88501ba593cc480dc5159149a8d/IOChip/IO.v), lines 1436–1450, 1513–1534, 1590–1591, 1627–1629 for the /HL combiner. Several nets remain incomplete there.
- **GX**, **GP**, **GM**, **GT**, **GG**, **GA** — `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/io_ctrl.c`, and `core/input_hw/{gamepad,mouse,teamplayer,lightgun,activator}.c`, respectively.
- **BL** — `blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:io.c`.
- **AR**, **ARPORT**, **ARUART**, **AR6** — `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/io.cpp`, `ares/md/controller/port.cpp`, `ares/md/controller/port.hpp` and `ares/md/controller/fighting-pad/fighting-pad.cpp`, respectively. CPU version initialization is at `ares/md/cpu/cpu.cpp:115`.

## Revision history

### 2026-11-30 — R43 independent review (opus-5.5)

Revised in place by the opus-5.5 review sub-agent against `docs/research/reviews/spec-io-review-opus.md`. The reviewer had not seen the S43 author's reasoning. Sources were re-read at the pins listed under References. A scratch harness drove the FC1004 model and was deleted afterwards.

Corrected:

- Six-button: no reference wraps the count. BlastEm counts without bound, and GX and ares saturate, so ordinary data after the trailer is `consensus`. BlastEm re-arms its deadline on every TH edge, not on rises. PADPC times from the first rise. The "reads 4, 5 and 6" sentence now reads 5, 6 and 7, matching the table.
- UART: the FC model sends data bit 7 as 1 and its receiver never completes a frame. FC is therefore no longer cited for 8-bit framing or for the receiver. The receiver is `unknown` beyond its register contract. Double buffering is BlastEm-only (`single-source`), with the FC divergence recorded. TFUL clears with SOUT clear, which The Animals! needs. [UART] is a PC-link test, not a loopback.
- HL polarity: falling edge is `official` (p. 17 diagram). p. 35 is a wording error.
- Added the alias baseline (`$A10000–$A1001F`, consistent with bus.md) and the FC write-strobe effect point. Also added the peripheral-ID probe settings (Control `$40`, six-button `C`), the mouse first-acknowledgment latency, the unreachable BlastEm mouse-on-tap branch, and the TH/TR series resistors.
- Filed N1–N3 as U-0170–U-0172 and added U-0173 (external pending with IE2 clear).

### 2026-12-07 — Justifier select/acquisition

The Justifier row no longer requires the arming write to keep the TR value used by the preceding reset. Acquisition is the driven level of TL, and the selected gun is the driven level of TR, including when one write changes both. That accepts Lethal Enforcers' two-write pairs and Lethal Enforcers II's `$10 → $30 → $00` / `$10 → $30 → $20` sequences. Pulse width, transport, M3 and title offsets are untouched. The change is the peripheral contract at `single-source`, not a `HACK-` entry. [U-0014](../../unknowns/U-0014-md-light-gun-latch-timing.md) still covers a Konami PCB trace of the transitions those games do not exercise, and the optical timing.
