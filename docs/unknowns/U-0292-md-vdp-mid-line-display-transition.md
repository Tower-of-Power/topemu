---
system: md
component: "MD VDP display"
question: "What happens when display enable or width changes mid-line?"
impact: medium
impact_note: "transitional pixels and VRAM accesses, HACK-0004"
---
# U-0292 — Mid-line display transition

The exact mid-line display transition behaviour remains unresolved for Mode 5 software that exercises it. See the VDP spec (`crates/top-vdp/src/lib.rs`) and the part 2 review. Confidence in the interim choice is `unknown`.

Sweep display-enable and width writes through a line while recording DAC and VRAM changes.

Current implementation choice: [HACK-0004](../hacks/HACK-0004-mid-line-display-transition.md). Apply the new enable and width immediately until the next H slot, omitting transitional leakage and corruption. Only report this on picture or border lines. A debug-register write while the raster runs is reported the same way.
