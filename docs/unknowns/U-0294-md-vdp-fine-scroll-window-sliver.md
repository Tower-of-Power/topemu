# U-0294 — Fine-scroll window sliver

Resolved in VDP-Q by die analysis. The first fine-scroll pixels after a left window repeat the next two-cell column. See the VDP specification (`crates/top-vdp/src/ports/render.rs`) and the [console confirmation queue](U-0303-md-vdp-die-model-console-confirmation.md).
