# HACK-0006 — Odd sprite cache write

- Status: active, enabled by default.
- Component: `top-vdp`, `HackId::OddSatWrite`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Interim model: Update the cache lane addressed by the odd 64 KiB write and report the uncertainty until reset.
- Evidence needed: Compare visible sprites after odd and even writes into their cached Y and size/link words.
- Unknown: [U-0109](../unknowns/U-0109-md-vdp-sprite-cache-odd-byte-64k.md).
- prior discussion
