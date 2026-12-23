---
system: md / pbc
component: "PBC bus waits and regional timing"
question: "Does the host stretch Z80 cycles, what happens on overlapping VDP requests, and do the die-model slot phase and blank schedule hold on consoles?"
impact: medium
impact_note: "polling loops and raster effects in SMS software on MD"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0503 — PBC bus waits and regional timing

## Question and impact

Does the host stretch Z80 cartridge, WRAM or VDP cycles? What happens on overlapping VDP requests, and does a PAL PBC follow the nominal H32 frame schedule? Do the VDP slot phase and blank schedule read from the die model hold on consoles? These affect polling loops and raster effects.

## What the references say

- The [Genesis SMS-program VRAM trace](https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841) measures active-line service and its alignment to /HSYNC (`hw-measured`, one unidentified console, about two lines). It does not record Z80 /WAIT, a blanked line, the video output or a PAL frame.
- The same thread reports the V increment and the line event 50 capture-clock ticks after /HSYNC falls, which is 25 dots (`hw-measured`, Genesis mode). The die model gives the same 25 dots. In compatibility mode it appears to raise the frame flag with the V increment (`single-source`).
- The die model (Nuked-MD, read statically) has five refresh slots per blanked line, stops sprite and background fetches while blanked, and switches schedule at slot 29. With a fifth byte pending it appears to overwrite the oldest of four entries (`single-source`, our inference). It has no path from a full FIFO to Z80 /WAIT.
- `BlastEm` agrees on 166 free slots per blanked line, places the refreshes elsewhere as a stated guess, and delays the writer when four entries are pending (`single-source`).
- Host timing (`crates/top-vdp/src/lib.rs`) gives nominal regional clock ratios (`consensus`) and measured H32 geometry.

Citations with file and line are in the *Slot schedule* section of `crates/top-vdp/src/ports/pbc.rs`.

## How it could be settled

Use an MD1 and an MD2 with the original converter, at least one of them PAL. Record MCLK, Z80 clock, /WAIT, /M1, /MREQ, /IORQ, /WR, VRAM /RAS, /CAS, /WE and /OE, address and data, /HSYNC, and one analogue video channel on the same time base. Note the board and VDP marking. Repeat every sweep in active video, vertical blank, the pre-active line and with R1.D6 clear.

1. **Phase and commit pixel.** Write one CRAM byte to the visible backdrop at a strobe swept in Z80 T-states across a line. Record the slot that commits it and the dot where the colour changes. Expected: slot 14 starts 65 dots before source X=0.
2. **Reads and sprites.** Repeat with a buffered VRAM read, then with a SAT Y write next to its scan slot, and note which line first shows the change.
3. **Blank service.** Fill the queue on a blanked line and list the free slots. Expected refreshes: slots 32, 64, 96, 128 and 160. Check whether any SAT or pattern read remains.
4. **Transitions.** Sweep an R1.D6 change across two slots in both directions. Record the first slot with the new schedule. Do the same for the line 191/192 and 510/511 boundaries. Expected: slot 29.
5. **Overrun.** Send runs of 2 to 12 distinct bytes with `OUTI` and `OTIR` in active video, to consecutive addresses holding sentinels. Read them back at safe spacing. Record /WAIT and which addresses changed. This separates loss, delay and a deeper queue.
6. **Events.** Record the dot of the V increment, line interrupt, frame interrupt and status flag from /HSYNC, with the Z80 in compatibility mode. Expected: all four 25 dots after /HSYNC falls (d=318). Read the status port across that dot to find which side the flag lands on.
7. **Region.** Count lines and MCLK between frame interrupts on the PAL host. Compare isolated and consecutive transactions for added wait states.

## Current implementation choice

Use the regional ratios, zero added waits and the ordered, lossless byte service of `crates/top-vdp/src/ports/pbc.rs`. The slot phase and blank schedule follow its *Slot schedule* section, which replaced [HACK-0012](../hacks/HACK-0012-md-pbc-mode4-slot-phase.md). Known differences from the evidence above:

- Fetches keep running while the display is disabled.

The V increment, line event and frame flag are at d=318, as described in the *Counter and interrupt events* section of the same file. The first two follow the Genesis-mode measurement, and the frame flag follows the die model. None of the three has been captured with the converter connected.
