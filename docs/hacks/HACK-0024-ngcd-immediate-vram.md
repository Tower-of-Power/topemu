<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0024 — Neo Geo CD immediate VRAM port access

- Status: active. Enabled by default on all Neo Geo CD boards.
- Affects: Firmware and software that use VRAM ports inside the 12/16-cycle spacing.
- Component: `top-core::ngcd` and `top-lspc`.
- Symptom without the hack: Strict execution stops on the first strobe within the documented 12/16-cycle spacing.
- Hypothesis about the real hardware behaviour: Early accesses may complete immediately. Their actual wait slots remain unmeasured.
- What the hack does: Service the VRAM strobe immediately at its effect tick. Strict mode stops before an early strobe commits. The board records the ID and its firing tick.
- Evidence that would settle it: On GRC and GRZ, sweep read and write spacing across both zones and capture the returned words and accepted writes against video sync.
- References: [Geolith at the pinned LSPC reference revision](https://github.com/libretro/geolith-libretro/tree/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43), [LSPC §1.1](../specs/neogeo/lspc.md#11-cpu-spacing-and-video-visibility), [U-0730](../unknowns/U-0730-lspc-vram-access-slots.md).
- prior discussion.
