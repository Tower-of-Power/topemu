---
system: ngcd
component: "SSG counter phases"
question: "After reset, a period edit or a shape write, which counter phase drives the next tone, noise and envelope transition? Is envelope period zero equal to one period or half of one?"
impact: low
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0747 — OPNB SSG counter phase and zero periods

- **Question** — After reset, a period edit or a shape write, which counter phase drives the next tone, noise and envelope transition? Is envelope period zero equal to one period or half of one?
- **Why it matters** — Fast SSG envelopes, noise restart timing, ultrasonic tone gating and DC modulation depend on these transitions even after host rate conversion.
- **What the references say** — Geolith adopts a /4 SSG input and /8 counter clock. It treats zero and one alike, with shape writes restarting shape position only. neocd_libretro's counter model reloads the envelope countdown on shape writes and uses a half-period at zero. The [wiki SSG page](https://wiki.neogeodev.org/index.php/SSG) gives nonzero rate formulas twice those derived from the two model families. Single-source per disputed behaviour. `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:773-775`, `ref: Geolith@b165a0d:src/ymfm/ymfm_ssg.c:166-235,321-329`, `ref: neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:1983-2041,3029-3032`.
- **How it could be settled** — Capture the SSG analogue pin with the chip clock and Z80 strobes. Record periods 0, 1, 2 and a long period, then update the same shape at each offset from a counter edge. Repeat for tone and noise with separate gate masks and a known reset.
- **Current implementation choice** — Geolith counter rules with fixed rational clock periods. Board gain, calibration and filtering live in U-0750.
