# HACK-0001 — H32 slot phase

- Status: replaced-by-model. See VDP specification (`crates/top-vdp/src/slots.rs`).
- Component: `top-vdp`, `HackId::H32Phase`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Place H32 slot 22 at display X = −3.
- Replacement: H32 slot 22 (E1) starts at internal H `0x015` and its CRAM dot is at display X = −3. The die-model trace gives the same phase as the former guess, so the position is now a cited model value. The one H32 position that differs from the H40 rule is E14 at slot 157, X = 267.
- Confidence: `hw-measured` by die analysis (Nuked-MD simulation, NTSC V28; claims 42 and 47 in `crates/top-vdp/src/lib.rs`). No console capture exists.
- Tests: `h32_cram_dots_match_the_visible_x_column` (`crates/top-vdp/tests/render_spec.rs`) and `all_active_and_inactive_slots_match_the_spec` (`crates/top-vdp/tests/tables.rs`).
- Runtime: no code path raises this ID. The `HackId` value stays reserved because registry bits are saved and exported.
- Remaining console confirmation: [U-0301](../unknowns/U-0301-md-vdp-h32-burst-external-slot.md) (E14), [U-0303](../unknowns/U-0303-md-vdp-die-model-console-confirmation.md) and [U-0304](../unknowns/U-0304-md-vdp-h32-picture-position.md) (picture position). [U-0002](../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md) stays open for other cases.
- Issue: #187
