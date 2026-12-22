---
system: sc3000
component: "I/O read bus"
question: "What does the CPU sample when neither or both of the VDP and PPI drive a read?"
impact: low
impact_note: "port aliases; HACK-0017"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0521 · What does the SC CPU sample when multiple or zero devices drive a read?

**Why it matters.** Reads from aliases can advance the VDP and expose bus history.

## Evidence

| Source | Float ($60–7F, $E0–FF) | Overlap ($00–1F, $80–9F) | Confidence |
|---|---|---|---|
| [SC service manual](https://manuals.plus/m/4b9d3d135ea75460aa97ebe3b9a98b7b377636a762f8f276589c4dc070de717d.pdf) §2-9 | no read driver enabled | both read drivers enabled | `official` for the enables, silent on the value |
| [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt) §4 | cartridge ROM byte at the offset held in `R`, plus one | PPI value with a few corrupted bits | `hw-measured` on one SC-3000H (TMS9929ANL) with one test cartridge |
| [MAME](https://github.com/mamedev/mame/blob/14a711c3e117/src/mame/sega/sg1000.cpp#L284-L309), with the [default cartridge response](https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sega8/sega8_slot.h#L64) | $FF | AND of both devices | `single-source` for the overlap |
| [ares](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/sg/cpu/memory.cpp#L35-L58) | $FF at $60–7F, PPI value at $E0–FF | not modelled: A7:6 select one device | agrees with MAME at $60–7F only |

[Cega](https://gitlab.com/jgemu/cega/-/blob/6748abcc5b5692eb538bc2610536577f196d63ce/src/cega_sg.c#L73-88),
the project reference for the 8-bit family, and
[Genesis Plus GX](https://github.com/ekeeke/Genesis-Plus-GX/blob/f726723fee6c4195bc578709cd9952b18e03741d/core/memz80.c#L772-L797)
model the SG-1000 decode and have no SC-3000 PPI. They settle nothing here.

The measurement and the emulators disagree on the float, and the emulators
disagree with each other at $E0–FF. The measurement cannot
be implemented as reported. It omits the input instruction, the value of `I`, the
moment at which `R` was read and the cartridge wiring, and its author expected
other cartridges to differ. One reading, `unknown`, is that a ROM enabled without
/RD drives the bus during refresh and leaves its byte there. Then `IN r,(C)`
returns the byte at the refresh address of its second M1, which is `R` at the
start of the instruction plus one. `IN A,(n)` fetches its operand after the
refresh and would return `n` instead.

## How to settle it

Record the board and chip markings, region, cartridge wiring (whether /RD gates
the ROM outputs) and whether the machine is warm. Disconnect printer, cassette
and SF-7000. Log results to VRAM and show them as hex, since the
base machine has no save RAM. Repeat every sample at least 256 times and keep the
histogram, because a floating or contended value need not be stable.

1. **Float.** Fill a 256-byte ROM page, aligned at `I`, with a permutation of
   0–255 so each byte names its offset. For ports $60 and $E0, set `R` with
   `LD R,A` and read through `IN r,(C)`, `IN A,(n)` and `INI`. Sweep all 128
   values of `R` with bit 7 clear and set. Repeat with `I` pointing at a second
   ROM page, at work RAM and at unmapped cartridge space, and with the reading
   code in ROM and in RAM. Constant $FF supports a pull-up. The permuted byte
   supports refresh residue, and $E0 from `IN A,($E0)` supports last-read
   residue. Repeat with a cartridge whose ROM is gated by /RD.
2. **Overlap.** Program PPI port C as output and disconnect everything it drives.
   Port $9E then reads the VDP data buffer and the port C latch together, and
   software controls both bytes. Before each read, load the VDP buffer from VRAM
   and check port C alone at $DE. Cover all 256×256 pairs, or at least walking
   ones and zeros against $00, $FF, $55 and $AA. Compare with AND, OR, PPI alone
   and VDP alone for each bit. Repeat at $1E.
3. **Read effects.** After one overlapping read at $9E, read $BE and check that
   the VRAM address advanced once. With the frame flag set, read $9D (status and
   port B), then $BF, and check that the flag was cleared. Do the same
   with a floating read and check that neither changed.
4. **Controls.** Read VDP-only $BE/$BF and PPI-only $DC–DE with the same patterns.

A pin capture of D7:0, /IORQ, /RD, /RFSH and the cartridge ROM enable is only
needed if a histogram is unstable. Avoid $9F and $DF reads: the 8255A does not
define reading its control register.

**Current choice.** Preserve every selected strobe. [HACK-0017](../hacks/HACK-0017-sc-bus-read.md) supplies $FF on float and combines overlapping reads with AND under ADR-0015 Q-13. The electrical result remains unknown, and the float value is contradicted by the only published measurement.
