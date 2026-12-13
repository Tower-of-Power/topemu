<!-- SPDX-License-Identifier: MPL-2.0 -->
# Power Base Converter — Master System software on a Mega Drive

- System: Mega Drive with Sega’s original cartridge-and-card Power Base Converter (PBC)
- Status: draft, clean-room research, 2026-12-07

## Power-on and cartridge entry

The project enables this profile on MD1 and MD2 with the original PBC electrically connected. Its shell fits the MD1 and obstructs installation on the MD2. Stock Genesis 3 and Nomad do not route the mode-select signal to the slot. Restoration is reported on Genesis 3 VA1 and Nomad. Modified consoles, combo units and third-party adapters are outside this profile. In particular, a passive adapter need not give the original PBC cartridge-entry state. [Model and fit notes][board], [passive adapter reports][games] (`single-source`).

At power-on the converter grounds B30 (/M3). The arbiter gives the Z80 the bus and keeps the 68000 in reset. B27 (/VRES) was observed low throughout compatibility mode. [Plutiedev connector diagram][pins], [Melair’s B30 pinout](https://mrmelair.com/2019/01/17/sega-megadrive-genesis-cartridge-pinout/), [reset-line observation and schematic interpretation][signals] (`single-source` for the published pin assignments and reset routing).

The original converter accepts an SMS cartridge in the upper slot or Sega Card media in the card slot. The card connector also accepts the 3-D glasses adaptor alongside a cartridge game. The European Master System Converter II omits the card slot. An RC pulse at power-up arms the original 315-5342 PLA latch. For cold boot, apply the cartridge-entry state in [U-0442][slots] once and start fetching the selected media at $0000. Cartridge-entry register observations and the conflicting RAM observations are recorded in [system §3][system]. The overlay release condition, card select and priority with **two program media** remain [U-0442][slots]. [Accessory guide](https://www.sega-16.com/2004/08/genesis-accessory-peripheral-guide/), [hardware investigation][pla] (`hw-measured` for bootstrap presence, `single-source` for handoff and accessory behavior).

**Host Reset after handoff (project choice).** While Reset is held, hold the Z80 in reset. On release apply Z80 reset state and fetch $0000 from the currently mapped media. Leave the overlay released and preserve WRAM, mapper, VDP, sound and I/O state. Only a new power cycle repeats cold entry. The reported /VRES level and apparent Z80 restart do not establish which other devices reset. [Host reset observations][signals] (`single-source`), [U-0501][reset] (`unknown`).

## Z80 bus contract

The project places compatibility-port decoding in the host bus arbiter/system ASIC model. Dispatch each Z80 I/O strobe once, as a byte, to the MD VDP data/control interface, PSG or I/O chip according to the table below. The VDP latches successive control bytes low then high. Each data access transfers one byte and advances the VDP address once. Do not duplicate it across lanes or call the native 68000 word-port handler. The word-access rule in [MD Mode 4](../md/vdp.md#mode-4) applies when the 68000 selects the picture mode with the host still in native bus mode. The precise split of decode and byte steering inside each host is [U-0502][decode]. [MacDonald §3, Genesis port map][ports], [SMS system decode](system.md#14-port-decode-by-model), [VDP comparison][vdp] (`single-source` for observable byte operations).

Use the SMS address windows and the fitted media's mapper from [system §§1–2][system]. After handoff $0000–$3FFF, $4000–$7FFF and $8000–$BFFF are the three media windows. $C000–$DFFF and $E000–$FFFF alias the same 8 KiB work RAM when enabled. On a Sega mapper, writes to $FFFC–$FFFF reach the mapper as well as enabled RAM. Writes to $DFFC–$DFFF only reach RAM. Native MD sound-CPU banking and the 68000 peripheral map have no role in these transactions. [System §§1.1–2.3][system] (`consensus` for the windows, RAM mirror and Sega mapper strobes), [board routing][board] (`single-source`).

| Z80 I/O address (low byte) | Read | Write |
|---|---|---|
| $00–$3F | Unclaimed | Even addresses select memory control ($3E), odd select pin control ($3F). Memory-control bit 4 high disables work RAM. Other tested bits had no effect with the test cartridge. |
| $40–$7F | Even reads live V, odd reads latched H | All addresses write the host PSG. |
| $80–$BF | Even reads buffered VDP data, odd reads VDP status and acknowledges the interrupt sources | Even writes data, odd writes one byte of the control pair. Canonical ports are $BE and $BF. |
| $C0–$FF | Only $C0/$DC and $C1/$DD read the two pad groups respectively | Unclaimed on the stock converter. |

The table follows MacDonald’s **MD with PBC** observations. Unclaimed I/O reads return $FF there, including $F2. His bare /M3-low MD gave zero or unstable values at unclaimed ports. The $3E evidence leaves card gating untested. For per-bit pad definitions and decode evidence see [system §§1.2–1.4, 6.2][system] and [U-0442][slots] (`single-source` for PBC mirrors and unclaimed reads). For a discriminating test hold pad A Up: $DC.D0 should clear while $DE and $F2 still read $FF.

## Timing and clocks

Use these nominal scheduler ratios for progressive 256×192 Mode 4. Count blanking lines in the frame total. Schedule from integer master ticks so rounded rates never accumulate error. [MD clock evidence](../md/vdp.md#clocks), [SMS regional timing](system.md#4-clocks-region-and-console-controls).

| Host region | Master Hz | Z80 Hz (master / 15) | H32 line | Lines/frame | Frames/s |
|---|---:|---:|---|---:|---:|
| NTSC | 53,693,175 | 3,579,545 | 342 dots × 10 ticks = 228 Z80 T-states | 262 | ≈59.923 |
| PAL | 53,203,424 | ≈3,546,894.93 | 342 dots × 10 ticks = 228 Z80 T-states | 313 | ≈49.701 |

Host oscillators and Z80 divisor are `consensus`. A Genesis running SMS software has 171 two-dot slots per active line (`hw-measured`). Using the host H32 ratios and regional frame totals for both PBC profiles is the project choice pending a named PAL PBC capture. [Genesis Mode 4 capture][trace], [U-0503][wait].

**Wait states (project choice).** Use ordinary Z80 bus-cycle lengths with zero additional T-states for cartridge fetch/read/write, WRAM fetch/read/write and VDP I/O. Preserve the CPU’s built-in I/O timing. A VDP port strobe and the internal VRAM transfer are separate events. Service queued byte transfers in order, one per eligible slot strictly after the strobe. Use the [active-line slot table](vdp.md#vram-and-cram-service-time) and its provisional phase on active and pre-active lines. Provisionally allow every two-dot slot on other lines and with display disabled. A buffered data read returns the current byte at the strobe and schedules its refill. Status and control-register accesses take effect at the strobe. Neither the VRAM capture nor Sega’s SMS software spacing guidance establishes a PBC /WAIT penalty. [U-0503][wait] (`unknown` for bus waits, overrun and blank-line service).

## Picture and sound

| Observable on MD through PBC | Evidence and confidence |
|---|---|
| Select Mode 4 with R0.D2 set and R1.D2 clear. Software sees one 4-bpp tile plane, a 16 KiB VRAM address space, 64 sprite entries and up to eight sprites on a line. SMS1 name-table row folding is absent. | [VDP comparison][vdp], [MacDonald §§7, 10, 13][cm] (`single-source`) |
| TMS9918 legacy selections display black. R1.D2 can select MD Mode 5, so a game that sets this otherwise unused SMS bit can leave Mode 4. The supported SMS picture is provisionally 256×192. The SMS2 224/240 selections are disputed. | [MacDonald §13][cm], [U-0500][height] (`single-source` for black, Mode 5 select and 192-only behavior, `unknown` for verified extended-height results) |
| R1.D1 selects 8×8 or 8×16 sprites. R1.D0 leaves their size unchanged. The 315-5246 doubles sprites on request, and the 315-5124 has partial horizontal doubling. | [SMS VDP sprite evaluation and PBC comparison][vdp] (`single-source`) |
| A lone first control byte leaves the old address effective. A data write leaves the old read buffer intact. Data writes with code 10 or 11 select CRAM. Whether a register write leaves code 10 active is disputed. The provisional choice retains it. | [MacDonald §13][cm], [VDP comparison][vdp], [U-0411](../../unknowns/U-0411-pbc-post-register-data-write.md) (`single-source` for each PBC observation) |
| A CRAM byte supplies two bits per channel, in the order xxBBGGRR. Codes 0–3 select MD DAC levels 0, 99, 162 and 255 on the normalized 8-bit scale. TmEE measured approximately 0, 368, 604 and 952 mV in SMS mode on MD1/MD2. | [VDP comparison][vdp] (`single-source` for PBC byte packing), [TmEE measurement](https://gendev.spritesmind.net/forum/viewtopic.php?t=2189#p27367), [MD DAC, claim 49](../md/vdp.md#video-dac-output-levels) (`hw-measured` for those boards) |
| MD active-line VRAM fetch blocks and CPU access opportunities have a published trace. The internal schedule across all line types and transitions remains open. Use the measured block positions for the observed case. | [Genesis timing capture](https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841) (`hw-measured`), [MD slot ledger U-0002](../../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md) (`unknown` for gaps) |

The host’s integrated Sega PSG supplies three tone channels and one noise channel through the SMS write ports. The original converter supplies no YM2413. The native MD YM2612 has no register window in this Z80 map. MacDonald reports $FF on reads at $F0–$F2 and ignored writes on his MD/PBC. Use that result for the stock profile. Reports of possible bus contention with external FM hardware leave readback on other board/adapter combinations open. [Port map][ports], [FM board discussion][signals], [U-0504][fm]. [MD PSG](../../../crates/top-psg/src/lib.rs), [system §§1.4, 6.2][system], [PBC hardware][board] (`single-source` for stock PBC routing).

## Pads, Pause and Reset

The two MD controller sockets serve the SMS pad groups. A passive pad grounds the direction and button pins when pressed. A three-button MD pad with TH high maps B/C to buttons 1/2. With TH driven low its multiplexer presents A/Start and pulls the two horizontal direction bits low. Thus software driving TH can read different inputs from the two pad types. $DD.D5 (CONT) is reported low on MD. Regional TR output readback remains [U-0454](../../unknowns/U-0454-sms-tr-output-readback-jp-gg-pbc.md). [MD I/O, passive pad](../../../crates/top-io/src/pad.rs), [system §1.3](system.md#13-pad-and-control-pins) (`official` for SMS pad wiring, `single-source` for PBC observations).

The MD has no console Pause button. The converter’s own switch asserts the Z80 NMI via the connector signal normally used for address bit A23. One press enters the Z80 NMI handler at $0066 on an eligible instruction boundary. Project input policy models an ideal active-low switch on VA23, one falling edge on press, no repeat while held, and re-arm on release. This follows the documented pin polarity and edge-triggered NMI. Physical contact bounce and any resulting extra edges are unmeasured. [Connector pin functions][pins], [U-0505][pause]. The game decides what that interrupt does. MD pad Start is a pad pin. The MD Reset button is a separate host reset source with unresolved warm-reset scope. [Connector observations](https://gendev.spritesmind.net/forum/viewtopic.php?t=1712), [PBC switch](https://nerdlypleasures.blogspot.com/2022/04/mastering-sega-master-system.html) (`single-source`), [Z80 interrupt behavior](../md/z80.md), [Sega SMS manual, interrupts](https://www.smspower.org/Development/SMSOfficialDocs) (`official`), [U-0448](../../unknowns/U-0448-sms-reset-line-scope-and-cart-mapper-reset.md) (`unknown` for reset domains).

## Reported software differences

The catalogue distinguishes original MD1/PBC reports from passive-adapter failures and export-region MD-pad reports. These are observations to reproduce with synthetic probes. Each title attribution is `single-source`. Preserve region, pad type, converter and VDP revision when comparing a report.

| Software | Behavior and source |
|---|---|
| F-16 Fighting Falcon | Gameplay selects a legacy video mode and goes black. A running CPU with a black raster is a distinct outcome from failure to fetch the card. [Compatibility catalogue][games], [MacDonald §13][cm] |
| Bart vs. the Space Mutants | Palette corruption when software expects a VRAM write with code bit 1 set. [MacDonald §13][cm] |
| Cosmic Spacehead, Micro Machines, Fantastic Dizzy | Extended-height dependence is reported for all three. Cosmic Spacehead additionally uses a first control byte to change the live address. These make separate probes. [MacDonald §13][cm], [compatibility catalogue][games], [U-0500][height] |
| Ys (Japanese release) | Missing SMS1 name-table mirroring affects the status display. Exercise R2.D0 with distinguishable tile rows. [MacDonald §13][cm], [board compatibility notes][board] |
| Alien Syndrome, Bomber Raid, Great Volleyball, Montezuma’s Revenge, Penguin Land, Shanghai, Tennis Ace, Where in the World Is Carmen Sandiego?, Wonder Boy in Monster Land | Reported controller incompatibilities on export hardware with an MD pad. Compare both pad types before attributing input failure to the converter. [Controller catalogue][games], [MD pad behavior](../../../crates/top-io/src/pad.rs) |
| 4 PAK All Action, Street Fighter II, Alien 3 | Reported respectively to return to the menu on selection, enter two-player play, and have an unspecified incompatibility. The catalogue establishes no common mechanism. [Compatibility catalogue][games] |

## Public diagnostics and acceptance

| Public test program | PBC observation to record |
|---|---|
| [FluBBa’s SmsVdpTest](https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md) | Compare port mirrors and raster phases against the **MD** results. In the tester’s coordinates the MD frame IRQ is at −14 dots and the line IRQ at −13 (both H=$F6). [Timing comparison](vdp.md#status-at-bf-and-interrupt-output) |
| [sverx’s SMSTestSuite](https://github.com/sverx/SMSTestSuite/blob/985bc04fef6f3dc3c3450fbc84242676f241d316/main.c#L671-L698) | Record sprite zoom detection and system information. Check undoubled MD sprites against an SMS2 positive control. |
| [SMSmemtest](https://github.com/sverx/SMSmemtest) | Record the RAM checks on the host. Pair this with a separate mirror/mapper-strobe probe for the two upper memory windows. |
| [ZEXALL-SMS](https://github.com/maxim-zhao/zexall-sms/tree/8bfcd2ca594fa95c8dd7be33da64043b706e5480) | Record Z80 instruction-group results after cartridge handoff. This exercises the executing CPU independently of the visible palette. |

Public diagnostics here supply `single-source` expectations until the exact version, board and result are recorded together. For a PBC golden also capture one NMI per press across several fields, status-read acknowledgement with line and frame IRQ pending together, four DAC steps, and the first cartridge fetch after bootstrap handoff. No ROM was downloaded or executed in this research pass.

[system]: system.md
[vdp]: vdp.md#mega-drive-mode-4-through-the-power-base-converter
[cm]: https://www.smspower.org/uploads/Development/msvdp-20021112.txt
[board]: https://consolemods.org/wiki/Genesis:Master_System_Games_Info
[games]: https://consolemods.org/wiki/Master_System:Game_Incompatibilites
[pla]: https://www.smspower.org/forums/14084-PowerBaseConverterInfo
[slots]: ../../unknowns/U-0442-sms-md-pbc-slot-and-port-decoding.md
[height]: ../../unknowns/U-0500-pbc-extended-height.md

[pins]: https://www.plutiedev.com/cartridge-slot
[signals]: https://gendev.spritesmind.net/forum/viewtopic.php?t=1712
[ports]: https://www.smspower.org/uploads/Development/smstech-20021112.txt
[trace]: https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841
[reset]: ../../unknowns/U-0501-pbc-warm-reset.md
[decode]: ../../unknowns/U-0502-pbc-byte-routing.md
[wait]: ../../unknowns/U-0503-pbc-bus-timing.md
[fm]: ../../unknowns/U-0504-pbc-fm-port-readback.md
[pause]: ../../unknowns/U-0505-pbc-pause-bounce.md
