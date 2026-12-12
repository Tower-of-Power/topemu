# HACK-0003 — First blank line schedule

- Status: replaced-by-model. See [VDP specification](../specs/md/vdp.md#slot-schedule).
- Component: `top-vdp`, `HackId::FirstBlankSchedule`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Place the four sprite-pattern fetches at slots 1–4 and use the inactive schedule elsewhere on this line.
- Evidence needed: Sweep DMA and sprite pattern writes across the first blank line.
- Unknown: [U-0291](../unknowns/U-0291-md-vdp-first-blank-line-schedule.md).
- prior discussion
