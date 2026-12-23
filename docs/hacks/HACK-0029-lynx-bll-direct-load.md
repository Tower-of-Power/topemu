<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0029 — Atari Lynx BLL .o direct load

- Status: active
- Affects: Atari Lynx BLL `.o` (`BS93`) direct RAM homebrew executables (no stock encrypted cartridge bootstrap; identified by `[$80, $08]` + `"BS93"` header and full image / payload SHA-1 & SHA-256).
- Component: `top-core` (`lynx`, `HackId::LynxBllDirectLoad`)
- Symptom without the hack: BLL `.o` executables carry no RSA-encrypted cartridge bootstrap and cannot boot through the stock 512-byte Atari Lynx boot ROM (`lynx-boot`), which expects an encrypted first-stage frame on `RCART0`.
- What the hack does: Validates the 10-byte big-endian `BS93` header strictly before any mutation (`len > 10`, `bytes[0..2] == [$80, $08]`, `bytes[6..10] == "BS93"`, `total_len > 10`, `bytes.len() >= total_len`, `load_addr + (total_len - 10) <= $FC00`), zeroes 64 KiB DRAM, loads the payload directly into DRAM at `load_addr`, and synthesizes post-boot CPU and Mikey state (`PC = load_addr`, `A/X/Y = 0`, `S = $FF`, `P = $34` with `I = 1, D = 0`, `TIM0BKUP = $9E`, `TIM0CTLA = $18`, `TIM2BKUP = $68`, `TIM2CTLA = $1F`, `DISPCTL = $09`, `PBKUP = $29`, zeroed palette `$FDA0..=$FDBF`, `MAPCTL = $0C`).
- Hypothesis about the real hardware behaviour: On real Atari Lynx hardware, BLL `.o` binaries are transferred over ComLynx into DRAM by a resident BLL loader cartridge that already completed the stock 512-byte boot ROM sequence; exact handoff CPU/Mikey register values and remaining RAM contents depend on the loader revision ([U-2258](../unknowns/U-2258-lynx-bll-direct-load-handoff-and-epyx-headerless.md)).
- Evidence that would settle it: Capturing the exact CPU and Mikey register state handed off by 42Bastian's real BLL cartridge loader on hardware (`U-2258`), or replacing direct RAM loading with a boot-ROM-authenticated ComLynx BLL loader stub.
- References: [ADR-0027](../adr/0027-atari-lynx-family.md) (§9.2, §11.3), [U-2258](../unknowns/U-2258-lynx-bll-direct-load-handoff-and-epyx-headerless.md), `crates/top-cart/src/lynx/mod.rs`, `crates/top-core/src/lynx/cart.rs`.
- Disable / integrity policy: Enabled by default (`default = true`) for BLL `.o` media; disable via `LynxConfig { bll_direct_load: false, .. }` so strict mode refuses BLL cleanly without mutating live state. Bound into machine launch and `File` savestate identity, visible via `System::<Lynx>::lynx_active_hack()`, and unconditionally refused under all integrity claims (`Hardcore`, `Ranked`, `Verify`).
- Removal criteria: Replace if a verified stock-boot-ROM ComLynx BLL stub flow supersedes direct RAM loading or hardware captures settle the exact BLL handoff contract.
- Issue: #2264
