<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1320 · Power, serial and analog inputs

**Question.** How are Power edges sampled across gating, what drives AN1–3 and what
is the disconnected link level? Does gear affect the serial bit period? What does
the Dreamcast link cable (NEOP-22020) do to SIO0 levels, baud, handshake and
link sense?

**Why it matters.** Medium — power and no-peer detection.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
[2] polls Power per line, reads full scale on spare ADC inputs and holds B1.2 high.
[3] uses a change callback. [4] FF2B26–2B9E samples battery and Power. Secondary [7]
identifies B1.2 as peer sense. These do not settle gate timing or unused analog
levels. SNK [9] specifies 19,200 bit/s. With the firmware setup [4] and
generator formula [1] pp. 134–136 this is consistent with fc at 6.144 MHz.

**How it could be settled.** Hold Power across B3 changes and log NMI and B1 at both
edges. Scan AN0–3 with known batteries. Compare B1.2 and TX pending with no cable,
open cable and peer RTS toggled. Measure TX bit widths at each gear.

**Current implementation choice.** BOOTIO1 tracks the active-low Power pin
through gate changes. Only transitions while enabled can request NMI,
including releases with IIMC.0 set. Opening the gate on a held press does
not generate a transition (ADR-0019). Use full-scale default samples and
disconnected high link sense (single-source (ares) [2]). Provisionally hold
CTS0 high, so enabling flow control stalls the next frame. There is no
peer RX or external clock. Count one master tick per fc period for SIO
regardless of gear (320 master ticks per BIOS UART bit). Check the idle
CTS level, first-bit phase, and writes during a pending transfer on hardware.

See also [U-1329](U-1329-ngp-power-panel-input-lines.md).

## Dreamcast link cable (#311)

The research note is
[ngp-dreamcast-link.md](../research/ngp-dreamcast-link.md). The cable is a peer
on this port. The implementation follow-up is
[#1194](https://github.com/Tower-of-Power/topemu/issues/1194). U-1356 is the
stock-BIOS boot-audio unknown. U-1357..U-1359 stay reserved and have no
files, so the Dreamcast questions stay on this serial entry.

**Added questions.** What voltage and polarity does the handheld plug present,
and do the line drivers in the mid-cable box invert, buffer or translate?
What is the pinout at both ends? What does `$B1.2` read with no cable, with
this cable and the Dreamcast off, and with the Dreamcast on? Do retail
Dreamcast menus use CTS/RTS? Which clock gear does each paired title hold
while it transfers, given SNK's statement that the serial speed follows the
gear? Can a monochrome console complete any of these menus? What are the
byte layouts of the pairs that have no public capture, and which bytes
inside the two captured fighter uploads are still hypotheses? Which
*King of Fighters '99: Evolution* SKUs contain the link menu?

**What the references say.** SNK's serial manual (rel 1.0, 1998-12-09) specifies
19,200 bit/s, 8N1 and CTS/RTS, and says the speed depends on the clock gear
(`official`). Comstedt's 2004 adaptor notes, from a retail lead he opened,
describe line drivers in the mid-cable box and a 3.3 V CMOS Dreamcast serial
port (`single-source`). They do not publish the handheld pinout. Game menus
and catalogs identify paired titles; they do not specify bits on the wire.
A 2026 emulator capture of two fighter pairs is `single-source` and leaves
several fields as hypotheses. Detail and citations are in the research note.

**How it could be settled.** Open one NEOP-22020 and record both pinouts, the
driver topology and whether any signal is inverted. On a Color unit and a
monochrome unit, log `$B1.2`, TX, RX, RTS and CTS with the cable absent, the
Dreamcast off, and the Dreamcast waiting in a link menu. Measure the TX bit
width and the CPU gear byte during one transfer of each paired title.

**Current implementation choice.** Unchanged. No peer supplies RX, and the
Dreamcast cable is not a separate device. Baud stays one master tick per `fc`
period regardless of gear, which conflicts with the serial manual until the
measurement above lands. Do not invent a sense level for "Dreamcast present".
