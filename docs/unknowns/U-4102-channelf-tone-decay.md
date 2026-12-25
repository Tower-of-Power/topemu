---
system: channelf
component: "Channel F tone output"
question: "How fast does a tone decay after it is selected, and what starts it again?"
impact: medium
impact_note: "loudness of every sound; nothing a program can read"
filed_from: "[tone circuit](../../crates/top-channelf/src/tone.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4102 — Decay of the tone output

**Question** — With what curve and time constant does the output fall after a tone is selected on port 5, does writing the same tone again restart it, and is silence immediate? Is the second board the same?

**Why it matters** — Programs shape their sounds by rewriting the port, so the decay decides how loud and how long each one is.

**What the references say** — The hardware wiki gives about 50 ms to silence unless the port is rewritten. MAME (`src/mame/fairchild/channelf_a.cpp:62`, commit `43299ee9`) uses an exponential with a half-life of about 9 ms and calls it measured. BizHawk (`ChannelF.ISoundProvider.cs:12`, commit `b4775057`) multiplies by 0.998 per sample at 44,100 Hz, a half-life of about 7.9 ms. Both restart only when the selection changes and silence at once (consensus).

**How it could be settled** — A recording of the output with one long tone, with the same tone rewritten every 10 ms, and with a change to silence.

**Current implementation choice** — A half-life of 9 ms applied once per scanline, a restart only on a change of selection, and immediate silence. No source gives a loudness: full amplitude is a third of the mixer's range, the level of one sound channel of the Intellivision in this project.
