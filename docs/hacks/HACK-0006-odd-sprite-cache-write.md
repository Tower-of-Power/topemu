# HACK-0006 — Odd sprite cache write

- Status: replaced-by-model (2026-12-22). See Sprites, phase 1, in the VDP specification (`crates/top-vdp/src/ports/render.rs`).
- Component: `top-vdp`, `HackId::OddSatWrite`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Update the cache lane addressed by the odd 64 KiB write and report the uncertainty until reset.
- Model: the cache takes the port word and ignores address bit 0, so an odd-address word leaves it byte-swapped against VRAM. Die analysis by static netlist trace. BlastEm, ares and Genesis Plus GX differ and match the former interim model.
- Savestates: older states still load, including those that fired this hack. A state saved with this hack switched off by hand no longer matches its configuration, because the switch is now ignored.
- Evidence still wanted: a console run of the test in U-0109.
- Unknown: [U-0109](../unknowns/U-0109-md-vdp-sprite-cache-odd-byte-64k.md).
- Issue: #188
