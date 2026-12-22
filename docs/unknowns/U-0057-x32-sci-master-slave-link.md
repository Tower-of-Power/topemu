---
system: 32x
component: "SH-2 SCI on 32X"
question: "Is the SH-2 SCI channel cross-connected between master and slave on the 32X (including the clock pin), as the manual states, and can software use i..."
impact: medium
impact_note: "Mars Check SCI startup variant needs it"
---
# U-0057 — SH-2 SCI master/slave cross-connection on 32X (conflicting sources)

- System: `32x`
- Component: SH-2 SCI on 32X
- Impact: **medium** — Mars Check SCI startup variant needs it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Is the SH-2 SCI channel cross-connected between master and slave on the 32X (including the clock pin), as the manual states, and can software use it as Sega describes?

## Why it matters

Sources conflict in status if not in text: the 32X manual wiring is official, but the Fable review flags cross-connection as a [lead] to confirm in E0.6, the SH-2 pass found no SCI connection in the one jgenesis bus file opened, and a MAME Mars Check variant fails to boot for SCI reasons. Recorded here as a conflict to resolve, not as settled wiring.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.6/§6.7 and §9 item 19** — wiring `official` (MAR-32: TX/RX tied, clock pin tied, internal clock required); emulator connection `unknown` (jgenesis bus file not connected; ares not read). 'Not connected is unknown, not a finding that the wires are absent.'
- **docs/research/reviews/stack-review-fable.md, §2.4** — 'Also confirm in E0.6 whether the two SH-2 serial ports are cross-connected in the 32X' (`[lead]`). Conflict: official text vs unconfirmed status.
- **docs/research/known-bugs.md, row 32X-058** — Mars Check Program SCI startup variant requires master/slave SCI and fails to boot in MAME driver notes (`single-source`).

## How it could be settled

Document route first: 32X schematics plus MAR-32 SCI section to confirm nets. Then a self-measuring ROM (E1.7): master transmits a timed byte pattern, slave timestamps reception (and vice versa, both clock roles), results in save RAM. Emulator wiring follows the measurement, not the other way round.

## Current implementation choice

The 4d pair offers wired and unwired board profiles. The wired profile
cross-connects TXD/RXD and SCK as documented above. Its private CPU
resource rows include the peer CPU. The unwired fixture omits it.
Both profiles include the local CPU and its DMAC. The selected Fast row
and, for the wired profile, the SCI access minimum enter machine identity.

A newly selected SCI write can change TXD when its bus effect lands.
For peer frontier p, select ≥ p and grant ≥ select. The 4d profile
applies the register write at grant + 11 S clocks, so a private window
ending exclusively at p + 11 S clocks leaves that effect pending.
This uses the **single-source** Bulletin 32 register-access minimum
([SH7604, Board bus and BSC](../../crates/top-sh7604/src/lib.rs),
[U-0043](U-0043-sh2-bus-sharing-handover-cost.md)). Its physical
timing still needs measurement. Already posted selects, granted effects,
DMA starts, watchdog events and active SCK edges retain their own bounds.
On SCK the pair samples both pre-edge TXD pins before shifting either end.
Module stop and standby initialize SCI (SH7604, “DMA and peripherals”,
H table 14.3). Returning TXD to idle can affect the receiver at an
already bounded SCK edge. If software programs a fresh frame while
the module is stopped, releasing it starts at phase zero. Even the
fastest synchronous first bit takes 16 S clocks (H §13.2.8,
`official`), longer than this window's lead.
