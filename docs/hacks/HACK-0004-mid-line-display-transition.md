# HACK-0004 — Mid-line display transition

- Status: active, enabled by default.
- Component: `top-vdp`, `HackId::DisplayTransition`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Interim model: Apply the new enable and width immediately until the next H slot, omitting transitional leakage and corruption. Only report this on picture or border lines.
- Also raised by: a write to the MD1 debug register (`$C0001C`) while the raster runs, which applies its layer forcing and scan freeze from the next dot. Its mid-line effect is equally unmeasured. Debug forcing itself is HACK-0009.
- Evidence needed: Sweep display-enable and width writes through a line while recording DAC and VRAM changes.
- Unknown: [U-0292](../unknowns/U-0292-md-vdp-mid-line-display-transition.md).
- prior discussion

In the 570-field MD digest gate, strict mode reaches this hypothesis in
field 0 of full-machine and field 7 of refresh, z80-bank and vdp-blank
(zero-based). Each completed strict field has the default video and audio
digests. The field containing the transition stops before the affected dot.
