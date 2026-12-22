<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0022 — XBAND disconnected modem status

- Status: active
- Affects:
  - Mega Drive USA XBAND SHA-1 `f4d9c4e2b09f1cb9ba9137b5cdc4f5e92d8d8bd6` with a game fitted
  - SNES USA v1.0.1 XBAND SHA-1 `3f56b109a05097f09fd8859205ea635453d1cb45` (SHA-256 `6bf730cc8c70d086fd09e34209e079ff817f04b90e4da6742b77d751aa1ff3d9`) and Japan XBAND SHA-1 `0ea7c97f82debaef88f27c446a45de784efb145f` (SHA-256 `cb804a832aa25aac23ceaee24b1c21c26948de2ae0c3407809c83aa8fb921017`) with a game fitted
- Component: XBAND cartridge modem decode (`top-cart::xband_asic`, MD `top-cart::xband`, SNES `top-core::snes::xband`)
- Symptom without the hack: On MD, late initialization at `$206406` can wait indefinitely for D3 of `$3BC1BD` on the undriven bus. On SNES, BIOS initialization and dial-tone checks poll the translated Rockwell indices `$1E` (`$FB:C1BC`) and `$0B` (`$FB:C196`).
- What the hack does: Translates the same two Rockwell data-pump register bits via `top_cart::xband_asic::State::offline_pump_status` whenever XBAND owns the bus:
  - Rockwell index `$1E` (`$3BC1BD` odd lane on MD, `$FB:C1BC` even byte on SNES): drives D3 high (`$08/$08`, empty modem transmit buffer).
  - Rockwell index `$0B` (`$3BC197` odd lane on MD, `$FB:C196` even byte on SNES): drives D7 low (`$00/$80`, no energy at the call-progress tone detector).
  - Other bits retain console bus residue (MDR on SNES, open bus on MD).
- Hardware evidence: The archived Genesis driver, Fullsnes SNES port survey, and Rockwell RC2324DPL/RC2424DPL interface documentation identify both bits. The settled values agree with an empty transmitter and absence of dial tone. The hack holds them constant and leaves other bits to bus residue.
- Evidence that would settle the remaining approximation: Capture the timing, full bytes, lane drive and preceding modem writes after reset and in dial mode on Genesis and SNES XBAND hardware (including U-3064 configuration waits). Compare a disconnected jack and a line simulator. [U-0601](../unknowns/U-0601-md-xband-asic-modem.md) holds the Mega Drive test design and the decision rule.
- References: [MD data-pump mapping and offline status](../../crates/top-cart/src/xband.rs) (behaviour note 7), [SNES XBAND specification](../../crates/top-core/src/snes/xband.rs) (behaviour note 5), [shared ASIC module](../../crates/top-cart/src/xband_asic.rs), and [U-3064](../unknowns/U-3064-snes-xband-modem-idle.md).
- Disable in the XBAND session's hypothesis settings (or `--no-offline-modem` in SNES headless launch); active status is bound into machine and File savestate identity. SNES sessions refuse Hardcore, Ranked and Verify claims while it is on. Mega Drive sessions accept it at its registry default and list it in the integrity report.
- Issues: #265 (hardware measurement, legacy #689), #947 (SNES adapter)
