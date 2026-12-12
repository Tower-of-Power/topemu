# HACK-0010 — SVP cartridge boot without internal ROM

- Status — active, enabled by default when the selected SVP board has no IROM image.
- Affects — SVP cartridges loaded without a separate internal ROM. See the [SVP spec](../specs/md/svp.md#retail-irom-access-traces) for measured cartridge identities.
- Component — `top-svp`, `HackId::SvpCartridgeBoot`.
- Symptom with the switch disabled — loading an SVP cartridge requires a supplied 2,048-byte internal ROM.
- Interim model — DSP reset enters cartridge word `$0400` directly. Play maps external cartridge ROM over `$FC00–$FFFF` through the usual cartridge arbiter. An Exact run stops before an attempted fetch or read in that region and reports the hack ID. A supplied IROM uses the separate internal mapping and normal reset vector.
- Hardware difference — the physical processor vectors through IROM, initializes registers, installs IRAM handlers, and checks the cartridge header before transfer to the entry point. The direct entry and overlay are compatibility behavior.
- Evidence needed — capture boot and the first cartridge instruction on hardware with a probe that reports IRAM handler locations, PM4 cursor state, and raw EXT0 status. Repeat with altered header fields and a warm reset. Capture program-region accesses during retail races and menu, demo and reset paths.
- References — SVP spec [reset behavior](../specs/md/svp.md#program-space-reset-and-interrupts), [model divergences](../specs/md/svp.md#divergences), and [U-0197](../unknowns/U-0197-md-svp-retail-irom-coverage.md).
- Issue — reference 372.
