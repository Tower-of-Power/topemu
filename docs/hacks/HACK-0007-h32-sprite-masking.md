# HACK-0007 — H32 sprite masking

- Status: replaced-by-model. See VDP specification (`crates/top-vdp/src/ports/render.rs`).
- Component: `top-vdp`, `HackId::H32SpriteMask`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Use the H40 X = 0 masking rule in H32.
- Evidence needed: Run the sprite masking fixture in H32 and record its output.
- Unknown: [U-0110](../unknowns/U-0110-md-vdp-h32-sprite-mask.md).
- prior discussion
