# HACK-0002 — NTSC V30 picture

- Status: replaced-by-model. See [VDP specification](../specs/md/vdp.md#vertical-counter).
- Component: `top-vdp`, `HackId::NtscV30`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Emit the 512-line raster without DAC vertical blanking.
- Evidence needed: Capture NTSC V30 sync and DAC output across fields.
- Unknown: [U-0100](../unknowns/U-0100-md-vdp-ntsc-v30-picture.md).
- prior discussion
