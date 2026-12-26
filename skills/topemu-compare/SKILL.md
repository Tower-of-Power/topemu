---
name: topemu-compare
description: Compare two ports or builds of a game side by side on the same or different consoles inside one TopEmu MCP server (for example Neo Geo vs Sega 32X, arcade vs console port, or baseline vs patched ROM). Use to hold two sessions open simultaneously, step them in lockstep by frames or matched virtual time, generate side-by-side composite and amplified pixel-diff heatmap PNGs, capture synchronized animation filmstrips, compare audio loudness/stereo/spectrum/timing and export split-channel comparison WAVs, and inspect pixel coordinates and palettes. Load topemu-run first for general session, address and debugger basics.
---

# Compare two ports side by side in TopEmu

One `topemu --mcp` server can hold multiple sessions open at the same time so
you can compare an original game against a port (even across different consoles
with different refresh rates and resolutions) without closing either session.

## 1. Open both games with aliases

Pass `name` to `session.load_rom` to assign a short alias and keep existing
sessions open:

```text
session.load_rom {"path": "/path/to/original.zip", "name": "neogeo", "options": {"neogeo_dip_free_play": "on"}}
session.load_rom {"path": "/path/to/port.32x",     "name": "32x"}
session.list     {}
```

- Any tool accepts `"session": "neogeo"` or `"session": "32x"` without changing
  the active session. Use `session.select {"target": "neogeo"}` to switch the
  default.
- `session.options` lists valid option keys, defaults, current values and
  allowed values for the open system. Options that take effect on load (such as
  board variant, region or execution profile) belong in `options` on
  `session.load_rom`.
- `session.info` and `session.list` return `av` (`width`, `height`, `fps`,
  `sample_rate`, `aspect_ratio`) and `virtual_time_ms`.
- Pass a non-empty `name` to keep existing sessions open; an omitted `name`
  replaces the active session, and an empty/blank `name` is refused.

## 2. Reach matching scenes cleanly

Different ports have different boot sequences, intros and coin/start flows:

- Use `input.console` for arcade coin chutes and console switches (e.g.
  `{"session": "neogeo", "action": "coin1", "step_frames": 4}`).
- Use `input.tap` to press, hold, release and wait in one call. For Neo Geo use
  `neogeo_buttons` (`a`, `b`, `c`, `d`, `start`, `select`, directions); for
  Mega Drive / 32X use `md_buttons` (`a`, `b`, `c`, `x`, `y`, `z`, `start`,
  `mode`, directions).
- Use `run.step_until` with `"mode": "non_solid"` to skip black/fade frames,
  `"mode": "change"` to wait for a screen transition, or `"mode": "stable"` to
  land cleanly on a menu or title screen.
- Save named checkpoints with `state.save` on both sessions at each matched
  landmark (title screen, character select, Stage 1 start) and inspect them with
  `state.list`. `state.load` restores the machine state, held pads, fractional
  step remainder and last picture, and clears stale captured audio.
- On scrolling gameplay or animations where a 1-frame offset can swing mismatch
  from 4% to 50%, use `compare.find_frame` to scan forward on one session and
  automatically park it on the best-matching frame:

```text
compare.find_frame {
  "a": "neogeo",
  "b": "32x",
  "search": "a",
  "max_frames": 120,
  "exclude_regions": [
    {"x": 0, "y": 0, "width": 320, "height": 24},
    {"x": 0, "y": 208, "width": 320, "height": 16}
  ],
  "restore_best": true
}
```

## 3. Step both sessions together

Use `compare.step` to advance both sessions in one call:

```text
compare.step {
  "a": "neogeo",
  "b": "32x",
  "duration_ms": 1000,
  "clear_audio": true,
  "input_a": {"neogeo_buttons": ["a"], "hold_frames": 6},
  "input_b": {"md_buttons": ["a"], "hold_frames": 6}
}
```

- Prefer `duration_ms` when comparing two consoles with different refresh rates
  (for example Neo Geo ~59.1856 Hz vs Sega 32X NTSC ~59.9227 Hz). TopEmu
  carries the fractional frame remainder per session so long runs stay aligned
  in virtual time instead of drifting.
- Use `frames` when you specifically want the exact same field count on both
  systems.

## 4. Compare visuals (metrics + side-by-side diff PNGs)

Capture the **raw comparison first** (without `trim_borders` or `auto_align`)
before applying any transform:

```text
compare.frames {
  "a": "neogeo",
  "b": "32x",
  "path": "/scratch/compare-stage1.png"
}
```

- Enable `trim_borders: true` **only** after checking `active_bounds` confirms
  real hardware pillarboxing (such as Neo Geo's 8 px sidebars on a full-bleed
  scene). On black-background menus or title screens, trimming can crop
  differently if one port draws extra corner text — always inspect
  `metrics.a.applied_crop`, `metrics.b.applied_crop` and `metrics.resampled`.
- Enable `auto_align: true` to search small offsets (capped to at least 50%
  overlap, breaking ties toward `(0, 0)`) and check `metrics.overlap_pct` and
  `metrics.compared_pixels`.
- Read `metrics`:
  - `mae_rgb`, `rms_rgb`, `psnr_db`, `diff_pixel_pct`, `compared_pixels`,
    `overlap_pct` for overall similarity and validity.
  - `channel_bias_b_minus_a` (`r`, `g`, `b`, `luma`) to spot palette gamma,
    brightness or RGB555 color-conversion shifts.
  - `unique_colors` and `active_bounds` on each side.
  - `hotspots`: worst-differing grid tiles with exact `(x, y, width, height)`.
- Note: the diff heatmap dims matching pixels into low-contrast grayscale so
  layout context stays legible; rely on the numeric metrics for exact counts.
- Inspect a hotspot closely with `video.screenshot` using `crop`, `scale: 3`
  and `grid: 16`, or inspect exact dominant colors with `video.analyze`.
- Use `compare.filmstrip` to capture 2–12 synchronized frames spaced by
  `every_frames` or `every_ms` into one contact sheet (row 0 = A, row 1 = B,
  row 2 = diff) to compare animations, scroll speed, bullet patterns and timing.
  Check `stopped_early` and `breakpoint_hit` if debugger points are armed.

## 5. Compare audio (spectrum, stereo, loudness, WAVs)

Audio capture is active by default (30 s rolling buffer at 48 kHz stereo). Call
`audio.clear` (or `clear_audio: true` on `compare.step`) before a scene or
sound effect, step for a few seconds, then compare:

```text
compare.audio {
  "a": "neogeo",
  "b": "32x",
  "path_a": "/scratch/stage1-neogeo.wav",
  "path_b": "/scratch/stage1-32x.wav",
  "mix_path": "/scratch/stage1-split-LR.wav"
}
```

- Check `delta.rms_mono_db` and `peak_db` (volume mismatch / clipping),
  `channel_mode` and `stereo_correlation` (mono collapse or swapped/missing
  channels), `delta.bands_db` (`sub_bass`, `bass`, `low_mid`, `mid`, `high_mid`,
  `treble` — missing instruments, FM/PWM tonal mismatch, wrong filter), and
  `envelope_correlation` / `envelope_best_lag_ms` (null on silence/zero-variance;
  treat low correlation on unrelated sounds as inconclusive).
- `compare.audio` requires non-empty captured audio on both sessions.
- `mix_path` writes a split-stereo WAV (`Left = session A`, `Right = session B`)
  for quick headphone auditioning by the developer.

## Rules

- Write all screenshots, filmstrips, states and WAVs to a scratch folder outside
  the repository.
- Never commit ROMs, BIOS files, memory dumps, screenshots or WAVs.
- Report exact observations (frame numbers, virtual times, pixel coordinates,
  color hex values, dB deltas) rather than vague impressions.
