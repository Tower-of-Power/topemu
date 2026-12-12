# HACK-0005 — Line zero sprite prefetch

- Status: replaced-by-model. See [VDP specification](../specs/md/vdp.md#slot-schedule).
- Component: `top-vdp`, `HackId::LineZeroPrefetch`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Scan sprites for line zero in the tail of line 510 despite the inactive schedule.
- Evidence needed: Rewrite sprite Y during line 510 and capture which sprites reach line zero.
- Unknown: [U-0293](../unknowns/U-0293-md-vdp-line-zero-sprite-prefetch.md).
- prior discussion
