---
system: tdo
component: "CLIO reset / WDOG / ADBIO"
question: "Which CLIO registers survive `SOFTRES`/`DIPIR`, what are the watchdog RC constants and `ADBIO` readback rules, and what do Anvil `0x0010..0x0024` extensions do? (Stage 2 contract settled: `AUDIN`/`AUDOUT` reset on `PON`/`ROD` only, not read-clear; retail `WDOG` models a 180-field RC charge dwell -> 189 fields ≈ 3.15 s NTSC total with immediate forced `ADBIO` bit 3 `ROD`; board RC constants and Anvil extensions open.)"
impact: medium
impact_note: "cold-boot POST, soft/DIPIR reset paths and Anvil ROMs"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1050 — CLIO watchdog RC timing, SOFTRES register retention, ADBIO readback, and Anvil extensions

- System — `tdo`
- Impact — medium
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §5, register map), S-CLIO-DSPP #442, M-3DO epic #422

## Question

Which CLIO registers survive `SOFTRES` / `DIPIR` reset versus hard `PON`/`ROD` reset, what are the board-specific watchdog RC timeout constants and `ADBIO` pad readback behaviours when direction bits are 0 vs 1, and what do Anvil's `0x0010..=0x0024` extensions (`ClioDigVidEnc`, `ClioSbusState`, `0xF400_0000` to `AUDIN`, `0xE001_1F1F` to `AUDOUT`) control?

## Why it matters

Boot ROMs inspect `CSTATBITS` and `DIPIR1`/`DIPIR2` across soft/DIPIR resets, tickle `WDOG` (`0x002C`) during boot waits (including a ~600 ms XBUS startup delay where an overly short watchdog timeout causes a premature `ROD` reboot), read/write `AUDIN`/`AUDOUT` (`0x0020`/`0x0024`), probe `ADBIO` for NTSC/PAL and ROM2 switching, and Anvil-era FZ-10/GoldStar/Sanyo ROMs execute distinct init sequences when `CLIOREV == 0x0400_0000`.

## What the references say

- **Watchdog (`0x002C`) and `CSTATBITS` (`0x0028`):** The 1993 *Opera Hardware Specification* (§6.1.1 p. 112, §6.3 pp. 115–116, `official`) specifies that the watchdog stays inactive after `PON`, `ROD`, or `SOFTRES` until a write of low nibble `0xB` to `0x002C`, discharges the external capacitor during counts `0..=7` (8 vertical fields), checks the `WDOG` pin at count `8` (holding at `8` with `CSTATBITS` bit 3 set if no capacitor is fitted), and otherwise holds at count `9` while the external RC circuit charges until the pin goes high (**0.25–3 s** normal, ~4 s nominal; **25–200 ms** forced when `ADBIO` bit 3 is driven high as an output) before advancing to `10` and issuing `ROD`. It leaves `SOFTRES` / `DIP` watchdog interaction and per-register retention partially marked `[TODO]`. Neither Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:59,73,671–698,829–830`) nor MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:333–340`) runs an automatic `ROD` rollover timer.
- **`AUDIN` (`0x0020`) and `AUDOUT` (`0x0024`) reset vs readback (`official` + `consensus`):** *Opera Hardware Addresses* (pp. 5, 22, `official`) defines `(R)` as hardware real reset (`PON`/`ROD`), not CPU read; `(R)->go to 0` on `0x0020` and `0x0024` means cleared on hardware reset. Both pinned Opera (`libopera/opera_clio.c:802,877`) and pinned MAME (`src/mame/misc/3do_clio.cpp:282–297`) treat `AUDIN` and `AUDOUT` as plain 32-bit R/W registers with **no read-clear side effect**.
- **`ADBIO` and Anvil extensions:** *Opera Hardware Addresses* (p. 26, `official`) specifies `ADBIO` live-pad reads with 22 kOhm pulldowns. 3dodev.com `memory_mappings` notes FZ-10 ROM writes `0x2000` to `0x0010`, `0xF400_0000` twice to `0x0020`, and `0x6001_1F1F` then `0xE001_1F1F` to `0x0024` when `CLIOREV == 0x0400_0000`. Neither Opera nor MAME models Anvil's `0x0010..=0x0017` registers.

## How it could be settled

Run a reset-sentinel probe across `PON`, `SOFTRES`, `SOFTRES|CLRDIP`, and forced `ROD` on Green (FZ-1) and Anvil (FZ-10) consoles, dumping CLIO registers immediately after ROM handoff; measure the exact `WDOG` pin RC charge duration to `ROD` on retail boards with and without `ADBIO` bit 3 asserted; test Anvil `0x0010..=0x0024` write/readback behaviour.

## Current implementation choice (settled Stage 2 contract)

- Target Green CLIO (`0x0202_0000`) as the default retail baseline: preserve timers, interrupt enables, `ADBIO`, and shifted `DIPIR` latches across `SOFTRES` (clearing `DSPPGW` and shifting `DIPIR` on `CLRDIP`), and accept Anvil register writes without faulting.
- **`AUDIN` (`0x0020`) / `AUDOUT` (`0x0024`):** Plain 32-bit R/W registers cleared to `0` on `PON`/`ROD` only — **never** cleared on CPU read (`official` + `consensus`).
- **Watchdog (`0x002C`):** Model the vertical-clocked state machine with a deterministic implementation dwell modelling the external analog RC charge period inside state `9` (not a 189-step silicon counter): `0..=7` discharge, `8` capacitor check with `CSTATBITS` bit 3 = `1`, `9..=188` 180-field charge-hold dwell, and `WDOG_EXPIRY = 189` vertical fields (≈ **3.15 s** NTSC / 3.78 s PAL total from the last `0x0B` tickle, fitting in the existing `u8` counter) asserting `WDOG` pin high + `ROD` reset, avoiding premature ~166 ms cold-boot resets during XBUS startup waits. Driving `ADBIO` bit 3 high as an output (`adbio & 0x88 == 0x88`) exposes `CSTATBITS` bit 2 = `1` and jumps an armed watchdog to `ROD` expiry on the next vertical tick (~16.7 ms NTSC / 20 ms PAL — an immediate digital approximation faster than the official 25–200 ms RC charge window). Genuine hardware RC time constants on retail boards and forced-charge latency remain open.

## Provenance

Updated by Stage 1 clean-room research reading official vendor PDFs and pinned Opera/MAME source; this researcher will not implement `top-clio`.
