# HACK-0001 — H32 slot phase

- Status: replaced-by-model. See [VDP specification](../specs/md/vdp.md#h32-x-column-die-model).
- Component: `top-vdp`, `HackId::H32Phase`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Place H32 slot 22 at display X = −3.
- Evidence needed: Sweep FIFO stalls and CRAM dots against the H counter in H32.
- Unknown: [U-0002](../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md).
- prior discussion
