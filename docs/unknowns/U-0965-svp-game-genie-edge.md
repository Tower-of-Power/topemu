---
system: md
component: "SVP Game Genie"
question: "Does a patch follow the connector (68000 reads, DMA beats after the latch) and never reach DSP ROM reads?"
impact: low
impact_note: "only codes on DSP code or latched DMA words differ"
---
# U-0965 — Game Genie on an SVP cartridge

**Question.** With a Mega Drive Game Genie between the console and an
SVP cartridge (*Virtua Racing*), which reads does a patch affect? In
particular: does it replace the word the SVP releases from its one-word
VDP DMA latch on the beat at the patched address, and can it ever reach
the SSP1601's own ROM reads?

**Why it matters.** ROM cheat codes on *Virtua Racing* go through this
path. A code aimed at 68000 code or data works either way; a code aimed
at DSP code, or at graphics fetched by VDP DMA through the latch, gives
a different result depending on the answer.

**What the references say.** B. Westley's "lamp.c" header (1993, high
confidence for the code format) describes the device as substituting
the data of reads that match an address on the cartridge connector. No
period document describes the device on an SVP cartridge. The SVP
model in `crates/top-svp` (module header, quirk 8) places the ROM
behind the SVP gate array, with the DSP's ROM port on the cartridge's
internal bus. That the patch follows the connector and not the ROM is
an inference from this topology (medium confidence).

**How it could be settled.** On real hardware, run *Virtua Racing* (or
a synthetic SVP test cartridge) through a Game Genie with one code on a
68000-read word, one on a word fetched by VDP DMA, and one on a DSP
program word, and compare the screen and VRAM against the unpatched
run.

**Current implementation choice.** `chips::svp_cheat` in
`crates/top-core/src/md/chips.rs` applies Mega Drive ROM word patches
to every 68000 read and VDP DMA source beat the SVP acknowledges in
its ROM window `0x000000..=0x1FFFFF`, keyed by the bus address of the
beat, after the SVP's DMA latch. DSP program fetches and
programmable-port ROM reads stay unpatched. See `top-cheats` quirk 4.
