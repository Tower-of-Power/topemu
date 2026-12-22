---
system: md
component: "MD VDP sprites"
question: "When does the sprite prefetch for line zero begin?"
impact: resolved
impact_note: "by die analysis; console check U-0303"
---
# U-0293 — Line zero sprite prefetch

Resolved in VDP-Q by die analysis. The final part of row 510 uses the active schedule, including phase 1 for line zero. See the VDP specification (`crates/top-vdp/src/slots.rs`) and the [console confirmation queue](U-0303-md-vdp-die-model-console-confirmation.md).
