<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0019 — 32X adapter reset readiness

- Status: replaced-by-model. See **Before ADEN** in the [32X register specification](../../crates/top-core/src/x32/map.rs).
- Component: `top-core`, `HackId::X32ResetEnable`. The ID stays reserved.
- Affects: 68000 reads of the adapter-control low byte or word, including the cold start of cartridge SHA-1 `9cf575feb036e2f26e78350154d5eb2fd3825325`.
- Former symptom with the switch disabled: the initial program polls REN indefinitely and never enables the adapter.
- Former interim model: REN read 1 from the first access, independent of ADEN and RES.
- Replacement: the same behaviour, in every profile, with no switch and no strict stop. 32X CD disc sessions, where the switch was off by default, now follow it too.
- Evidence: ares, jgenesis and PicoDrive agree (`consensus`). Sega defines REN as read-only and waits for it (`official`). PicoDrive annotates its power-on value as verified but gives no board or method, so this is not recorded as a measurement.
- Evidence still wanted: the first readable high relative to MD and adapter reset on a cold start, front-panel reset and software RES transition, on identified board revisions.
- Unknown: [U-0201](../unknowns/U-0201-x32-system-decode-masks-holes.md).
- Issue: #255
