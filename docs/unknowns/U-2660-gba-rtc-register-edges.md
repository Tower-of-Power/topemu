---
system: gba
component: "S-3511A RTC register and serial edges"
question: "What are the exact hour flags, data writes, reset, NVRAM-loss, command 6Ch force-IRQ and minute IRQ behavior on each RTC batch?"
impact: medium
filed_from: "S-GBA-CART (#471)"
---
# U-2660 — GBA S-3511A RTC register and serial edges

**Question.** What are the exact hour flags, data writes, reset, NVRAM-loss, command `0x6C` force-IRQ and minute IRQ behavior on each RTC batch?

**Why it matters.** Time-based game logic, set-clock utilities and tight serial probes rely on these details.

**Evidence.** GBA now composes `top-s3511a` (`GBAK 1`) beside `top-cart` inside `top-core/src/gba/` (#4359), with remaining chip-level questions in [U-3540](U-3540-s3511a-factory-test.md), [U-3541](U-3541-s3511a-serial-and-divider-transitions.md) and [U-3542](U-3542-s3511a-command-101.md). Wire arrival order is `0, 1, 1, 0, C2, C1, C0, RW` across the Seiko datasheet, NanoBoyAdvance (`rtc.cc:92–145`), mGBA (`gpio.c:159–327`) and Mesen2 (`GbaRtc.cpp:293–340`).

| Divergence | Old GBA baseline | S-3511A datasheet | GBA references | Current choice (confidence) |
|---|---|---|---|---|
| Command numbering & byte reversal | Reversed `C2:C1:C0` labels; reverses byte when `cmd & 0x0F == 6` | `0,1,1,0,C2,C1,C0,RW` MSB-first, no reversal | NBA/mGBA shift LSB-first and index `C0:C1:C2`; Mesen2 shifts MSB-first; only NBA reverses | Datasheet / `top-s3511a` (`consensus` on wire order; `official` on no reversal) |
| Hour bit 7 (PM flag) | `+64` pre-BCD in 12h (`0x65`); clear in 24h (`0x13`) | Bit 7 (`0x80`) in both 12h and 24h; ignored on 24h writes | Mesen2 sets bit 7 in both modes and masks `0x3F`; mGBA omits bit 7 in both; NBA `+64` in 12h only | Datasheet / `top-s3511a` (`official`, matches Mesen2) |
| Reset (`0x60`/`0x61`) | `0x60` clears control only, keeps date; `0x61` no-op | Clears calendar, status, INT, TEST, latches on either dir | NBA/mGBA clear control only; Mesen2 resets calendar on either dir | Datasheet / `top-s3511a` (`official`, matches Mesen2) |
| Power-on status / `POWER` | `0x40` (24h, `POWER=0`) | `0x82` (`POWER=1`, 1 Hz), cleared after status read + sample | GBA carts are battery-backed and treat `POWER=1` as a dead battery | GBA seeds `top-s3511a` running (`0x40`, `POWER=0`, weekday 6); datasheet reset afterwards |
| Date/time writes (`0x64`/`0x66`) | Consumed and ignored | Applied with BCD normalization, invalid second retention, midnight alarm | NBA/mGBA ignore; Mesen2 applies | Datasheet / `top-s3511a` (`official`, matches Mesen2) |
| Interrupt modes & `0x6C` strobe | No periodic/alarm/minute INT; `0x6C` (old `0x66` label) strobes IRQ | Alarm, frequency, minute edge/steady on open-drain INT; `0x6C` is factory TEST start | Only NBA raises IRQ on `0x6C` (mGBA logs stub; Mesen2 omits) | Datasheet INT modes on Game Pak IRQ (falling edge, lazy deadline); `0x6C` force-IRQ kept via chip option `Options::force_irq_on_test_start` (`single-source (NanoBoyAdvance)`) |
| Reply shift edge & idle level | Shifts on rising SCK; `clock = false` idle | Shifts on falling SCK; `sck = true` idle | mGBA and Mesen2 shift on falling edge; NBA on rising edge | Datasheet / `top-s3511a` (`official`, matches mGBA/Mesen2) |
| SIO level with CS low | Drives `0` when CS low | Open-drain (released/high when pulled up) | NBA returns `0` when CS low; Mesen2/mGBA return `1` | GBA GPIO wrapper gates SIO low when CS is low (`single-source (NanoBoyAdvance)`) |

**How to settle it.** Exercise midnight/noon, bit-7 power-loss clear, date/time writes, command `0x6C` on INT, and serial edges on a real RTC cartridge while logging SCK, SIO and Game Pak IRQ.

**Current choice.** GBA follows `top-s3511a` (datasheet) with the GBA battery-backed seed, the `Options::force_irq_on_test_start` option for `0x6C`, and CS-low SIO=0 gating in `GbaRtc`. Source pins and verification notes are in [`crates/top-cart/src/gba/cart/rtc.rs`](../../crates/top-cart/src/gba/cart/rtc.rs).
