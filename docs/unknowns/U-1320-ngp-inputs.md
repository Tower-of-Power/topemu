<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1320 · Power, serial and analog inputs

**Question.** How are Power edges sampled across gating, what drives AN1–3 and what
is the disconnected link level? Does gear affect the serial bit period?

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

**Current implementation choice.** Spec only. Use timestamped Power and the ares
active-low gated line, full-scale default samples and disconnected high input
(single-source (ares) [2]). No fabricated peer RX. Provisionally use one master
tick per fc period for SIO regardless of gear (320 ticks per BIOS UART bit).

See also [U-1329](U-1329-ngp-power-panel-input-lines.md).
