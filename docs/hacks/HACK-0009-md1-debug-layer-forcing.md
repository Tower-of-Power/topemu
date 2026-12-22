# HACK-0009 — MD1 debug layer forcing

- Status: active, enabled by default.
- Component: `top-vdp`, `HackId::DebugForcing`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Settled part: the backdrop is not part of the AND. Where the backdrop would win, the forced layer shows alone (`consensus`, debug register section of `crates/top-vdp/src/ports.rs`).
- Interim model: Use the digital AND and retain border plane data during debug forcing. Keep the plain backdrop while register `$01` bit 6 disables the display. Omit transient bus values and early-die CRAM corruption.
- Evidence needed: Sweep debug bits 6–8 and capture borders, DAC and CRAM on an identified die.
- Unknown: [U-0003](../unknowns/U-0003-md-vdp-debug-register-per-revision.md).
- Issue: #188
