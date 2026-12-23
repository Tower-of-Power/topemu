---
system: all
component: "Movie lag counter"
question: "For each family, which guest access means that the program read its controllers during a field, so that a field without it counts as a lag frame?"
impact: low
impact_note: "the lag counter of the movie container (ADR-0042 §2.8); no emulation result depends on it"
filed_from: "[ADR-0042](../adr/0042-movie-container.md) §2.8 (issue #162)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3795 — What counts as a lag frame

## Question

A lag frame is a field in which the running program did not look at its
controllers, so the input given for that field had no effect. The movie
container stores, per machine, how many fields of a recording were lag
frames. For each family, which access by the guest is "looking at the
controllers"?

The candidates differ by how the hardware exposes its pads:

- a read of a controller data port (Mega Drive, Master System, Atari);
- a strobe or latch write followed by serial reads (NES, SNES manual reads);
- a read of a register that the hardware filled on its own (SNES automatic
  joypad read, where the hardware polls every field whether or not the
  program reads the result);
- a read of a key matrix or a memory-mapped input register (Game Boy, Game
  Boy Advance, Neo Geo, Lynx);
- a serial peripheral protocol with several devices on one port (3DO, PC-FX,
  multitaps), where one transaction covers many pads.

Open points: whether one access to any port is enough or each port counts
alone; whether a read by firmware (a BIOS that polls on its own) counts;
what a machine with no field of its own input sampling reports; and where
the field boundary lies when the program reads in vertical blank just before
or just after our field cut.

## Why it matters

Only the lag counter depends on it. It is a figure that tool-assisted
recordings show and that people compare between emulators, so a definition
that differs from the community's for a family makes our figure misleading
there. No emulation result, state hash or replay depends on it.

## What the references say

- Our code: nothing observes controller reads for this purpose. The search
  for a lag or polled-input signal in the workspace at `26162cf19` found
  none. Confidence: high (searched, not sampled).
- The community formats that carry a lag count define it per emulator. Their
  definitions were not read for this file; that is the research of the
  converter for each format (ADR-0042 §2.14). Confidence: none yet.

## How it could be settled

Per family: read the format documentation of the emulators whose movies we
import for that family, under the clean-room rules, and write the definition
in our own words in the header of the module that reports the signal. Where
two references disagree, record both and pick the one whose movies we import.
A project test ROM that reads its pads on chosen fields only gives the
expected count for a check.

## Current implementation choice

No machine reports the signal. The movie container writes "cannot tell" for
every machine (ADR-0042 §2.8), which a reader shows as no figure, not as
zero. The signal, when a family gains it, is an output of a field and not
machine state, so it changes no savestate layout.
