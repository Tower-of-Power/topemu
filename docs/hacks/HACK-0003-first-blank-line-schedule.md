# HACK-0003 — First blank line schedule

- Status: replaced-by-model. See VDP specification (`crates/top-vdp/src/slots.rs`).
- Component: `top-vdp`, `HackId::FirstBlankSchedule`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Place the four sprite-pattern fetches at slots 1–4 and use the inactive schedule elsewhere on this line.
- Replacement: The row of the last active line keeps the active column through slot 178 (H40) or 146 (H32), then uses the inactive column. The four sprite-pattern fetches are slots 175–178 or 143–146 of that row, not slots 1–4 of the next one.
- Confidence: `hw-measured` by die analysis (Nuked-MD simulation, NTSC V28; claim 40 in `crates/top-vdp/src/lib.rs`), and the fetch count agrees with Kabuto's console measurement. V30 and PAL were not simulated and are expected to match.
- Tests: `all_active_and_inactive_slots_match_the_spec` (`crates/top-vdp/tests/tables.rs`), `line_kind_tracks_v_through_the_frame` and `blanking_transition_rows_have_the_documented_slot_budget` (`crates/top-vdp/tests/spec_coverage.rs`).
- Runtime: no code path raises this ID. The `HackId` value stays reserved because registry bits are saved and exported.
- Unknown: [U-0291](../unknowns/U-0291-md-vdp-first-blank-line-schedule.md) (resolved). Console confirmation: [U-0303](../unknowns/U-0303-md-vdp-die-model-console-confirmation.md).
- Issue: #187
