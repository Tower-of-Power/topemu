# HACK-0010 — SVP cartridge boot without internal ROM

- Status — active, enabled by default when the selected SVP board has no IROM image. The bootstrap follows the documented one since issue 228. Its duration and the library region remain a workaround.
- Affects — SVP cartridges loaded without a separate internal ROM. See the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (retail IROM traces, note 6) for measured cartridge identities.
- Component — `top-svp`, `HackId::SvpCartridgeBoot`.
- Symptom with the switch disabled — loading an SVP cartridge requires a supplied 2,048-byte internal ROM.
- Settled part — DSP reset applies the bootstrap's documented result (boot header and note 5 of the SVP header, `hw-measured` recovered code). It checks the cartridge header, spins at `$FC00` when a check fails, installs the three IRAM interrupt stubs, sets the raw EXT0 status, registers and PM4 cursors, and enters at the header's entry word. The rejection loop, the default interrupt handler and the four vectors answer as internal memory.
- Interim part — the bootstrap completes on one DSP edge and issues no cartridge reads. A supplied candidate IROM reached the US cartridge entry at tick 1141, against tick 42 for direct entry (note 6). Play maps external cartridge ROM over the rest of `$FC00–$FFFF`, which holds the data-movement and maths library, through the usual cartridge arbiter. An Exact run stops before an attempted fetch or read there and reports the hack ID. A supplied IROM uses the separate internal mapping and executes its own bootstrap.
- Hardware difference — the physical processor spends time executing the bootstrap and answers the whole region from IROM. The overlay is compatibility behavior shared with PicoDrive, Genesis Plus GX and MAME (note 10).
- Evidence needed — the hardware test design in [U-0197](../unknowns/U-0197-md-svp-retail-irom-coverage.md). A title that calls the library would also justify an independently written replacement for the routines it requests.
- References — SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (boot header, reset behavior in note 5, model divergences in note 10), and [U-0197](../unknowns/U-0197-md-svp-retail-irom-coverage.md).
- Issue — [topemu 228](https://github.com/Tower-of-Power/topemu/issues/228), legacy reference 372.
