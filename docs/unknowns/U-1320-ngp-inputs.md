<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1320 · Power, serial and analog inputs

**Question.** How are Power edges sampled across gating, what drives AN1–3 and what
is the disconnected link level? Does gear affect the serial bit period? What
bytes, addresses and radio framing does the NEOP21020 wireless unit use on the
communication connector?

**Why it matters.** Medium — power and no-peer detection, and whether a
shipped radio accessory can be a peer later.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
[2] polls Power per line, reads full scale on spare ADC inputs and holds B1.2 high.
[3] uses a change callback. [4] FF2B26–2B9E samples battery and Power. Secondary [7]
identifies B1.2 as peer sense. These do not settle gate timing or unused analog
levels. SNK [9] specifies 19,200 bit/s. With the firmware setup [4] and
generator formula [1] pp. 134–136 this is consistent with fc at 6.144 MHz.
SNK's 1998 serial manual also says the bit rate depends on the clock gear, and
still prints 19,200 bit/s, without naming the gear or the divider. That manual
is the wired pipe. It does not describe the wireless unit. The unit's public
evidence is collected in the [wireless-unit note](../research/ngp-wireless-adapter.md).

**How it could be settled.** Hold Power across B3 changes and log NMI and B1 at both
edges. Scan AN0–3 with known batteries. Compare B1.2 and TX pending with no cable,
open cable and peer RTS toggled. Measure TX bit widths at each gear.
For the wireless unit, capture the five connector lines during a Japanese
*Dive Alert* session with two NEOP21020 units, then with a third unit in
range, and record the carrier near 320.7 MHz. Repeat one session on the wired
cable. Compare link sense with the unit fitted and with the connector empty.

**Current implementation choice.** BOOTIO1 tracks the active-low Power pin
through gate changes. Only transitions while enabled can request NMI,
including releases with IIMC.0 set. Opening the gate on a held press does
not generate a transition (ADR-0019). Use full-scale default samples and
disconnected high link sense (single-source (ares) [2]). Provisionally hold
CTS0 high, so enabling flow control stalls the next frame. There is no
peer RX or external clock. Count one master tick per fc period for SIO
regardless of gear (320 master ticks per BIOS UART bit). Check the idle
CTS level, first-bit phase, and writes during a pending transfer on hardware.
No wireless endpoint is attached (#312). Link sense stays at this
disconnected level when the connector is empty. The radio model waits on
the capture above.

The U-1300..U-1359 range has no free number, so the wireless-unit questions
from #312 extend this entry. They are:

1. Does the unit use the wired UART, RTS and CTS, or a different electrical contract?
2. What bytes a Japanese *Dive Alert* session sends, and whether addresses and collision recovery live in the game or in the unit.
3. Whether any shipped game addresses more than one peer, or uses the published "64 stations" and "mixed games" claims.
4. Which editions enable the mode beyond the SNK *Dive Alert* row: *Party Mail*, *Neo Twenty-One*, *Gekitotsu Card Fighters*, *Neo Baccarat*, *Card Fighters 2*, and non-Japanese *Dive Alert*.
5. Which carrier, deviation and cell a measured unit uses. Public figures disagree (320.7 MHz and 320.65 MHz; AAA and AA).
6. Whether fitting a silent unit changes link sense.

See also [U-1329](U-1329-ngp-power-panel-input-lines.md).
