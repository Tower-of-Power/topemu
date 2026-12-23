<!-- SPDX-License-Identifier: MPL-2.0 -->
# Performance recordings

View → Performance → Record and Debug → Record performance start the same
recording. The red dot shows elapsed seconds. Stop ends it early; recording
ends automatically at 120 seconds, even if the UI is paused or hidden. Closing
a game also stops its recording. The save notice offers the existing Show in
folder action (Finder selects the file on macOS).

Files live in the data folder's `Performance` directory, normally
`Documents/TopEmu/Performance/<title>-<timestamp>.topperf.jsonl`. Existing
installs may still use `Documents/Tower of Power/Performance`.
Folder overrides use the same settings as the other data directories. The title
comes from the game filename; the timestamp is Unix epoch nanoseconds, used
only for naming. Files are created without overwriting an earlier recording.

Read on Linux without launching the desktop:

```sh
cargo run -p top-bench --bin top-perf -- /path/to/game.topperf.jsonl
```

The CLI prints nearest-rank p50/p95/p99/max for all numeric frame fields and
sampled stage times/work, the ten longest presentation intervals with complete
rows, and underrun clusters. Events separated by no more than 250 ms belong
to one cluster. Each cluster includes the three preceding presented frames
and every frame through the last event. Frame numbers are zero-based.

The sample-cost table prints each runtime field and timestamp, accounted wall time,
and work-normalized slowdown. Expected time is the sum of each stage’s work
multiplied by that stage’s recording-median milliseconds per work unit. A value
of 2x means the measured stages took twice their expected time for that work.
Zero-work stages are excluded; absent usable work reads `n/a`. This is evidence
of a host or execution-cost change, not proof of CPU migration or QoS demotion.
Boolean flags remain in the detailed rows, rather than receiving numeric percentiles.

## JSON Lines v1

UTF-8; one JSON object per line, tagged by `type`. Objects may arrive from two
threads, so use `host_ns` to correlate them rather than assuming row order is
monotonic. Durations are milliseconds; timestamps are integer nanoseconds from
the runtime monotonic clock's origin, shared by the core and desktop. They
are CPU wall times, **not GPU execution timestamps or physical scanout times**.

* `header`: `version: 1` and `metadata`. Metadata contains app version, git
  commit, Cargo build profile, OS/version, CPU model and logical core count;
  display refresh, window physical size and fullscreen state; video backend,
  vsync and pacing mode; audio device rate, hardware buffer samples (null if
  unavailable), ring target/capacity in stereo samples, dynamic rate-control
  settings and device availability; filename title, original-file SHA-256,
  and system (`md`, `mcd`, `32x`, `32xcd`, `md-pbc`, `sms`, `gg`, `sg1000`,
  `sc3000` or `ngcd`). These are a snapshot at the start. `stage_names` specifies
  the sampled array order with labels for the running system.
  `sample_period_fields` is currently 30. New recordings identify their estimated
  stage timing with `stage_timing: "sparse_adjacent_boundaries"`.
* `frame`: one row for **every successful desktop presentation**, including
  UI-only redraws and repeated pictures. `host_ns` is read after the present
  call returns. `interval_ms` is the difference between successive successful
  presentations; the first is null. `emulation_ms` and `core_idle_ms` belong
  to the exact newly consumed mailbox picture; they are null on a redraw,
  rewind picture or a picture produced before measurement started. Never
  substitute a previous field's timing. `core_idle_ms` is the core's preceding
  timer sleep / presenter-acknowledgement wait, not just sleeping CPU time.
  `drawable_wait_ms`, `upload_encode_ms`, `submit_present_ms`, `frontend_ms`,
  and `frontend_sleep_ms` describe the other thread (see below).
  `audio_fill_samples` and `underrun_events` are atomic observations of the
  audio ring at presentation time. The latter is the number of short enabled
  device pulls since the preceding recorded presentation, with a baseline
  taken at recording start. `speed_percent`, `fast_forward`, and `rewind`
  are the current runtime indicators. New rows include `pacing`, `audio_band`,
  and cumulative `missed_deadlines` and `timer_slips` (timer pacing only).
  In a slowdown, rising timer counts indicate late core completions. In
  vsync mode, long drawable or present times alongside core idle point to a
  presentation wait. Falling audio fill and short pulls show that production
  failed to keep up with the device. `pitch_changing` indicates measured
  speed below the audio threshold, and `recovering` marks the hold after
  speed is back in range. Device-rate conversion runs independently of band
  selection. Input latency fields are described below.
  `present_submitted_ns` is the clock just before the present call, on the
  clock of `host_ns`. `vblank_estimate_ns` is the presenter's estimate of the
  display boundary by which the next field must be submitted. It is an
  estimate from a validated cadence of synchronized presentations, never a
  measured scanout time, and it is null on the timer and until sixteen
  presentations in a row hold one grid of the announced refresh period (see
  the header of `crates/top-gfx/src/refresh.rs`, which also gives the
  procedure to validate it on a real display from these three fields).
  The summary sets each estimate against the next presentation:
  `vblank_estimate.submit_margin_ms` is how long before the estimated
  boundary that picture was submitted, and `vblank_estimate.return_after_ms`
  how long after the boundary its present call came back.
* `sample`: the existing once-per-30-fields core instrumentation, independent
  of whether that picture survives the mailbox. Contains `host_ns`, the
  runtime `field` counter, `wall_ms` (estimated exclusive stage CPU wall times),
  and `work` (deterministic unit counts indexed by `stage_names`). `clock_read_ns`
  is the cost of one clock read, calibrated for that field and already subtracted
  from each timed segment. `unattributed_ms` estimates the clock reads inside the
  field; the stages and it add up to the measured time. Rows without these two are
  from before the calibration: their stages of many tiny segments read too high,
  so do not compare their shares with newer ones. Runtime field counters
  may change across resets/restores; timestamps remain monotonic.
* `field`: one row for **every completed core field** except the first, whether
  or not the shell showed its picture. `field` is the counter `sample` uses.
  `machine_ms`, `disc_ms`, `rewind_ms`, `audio_ms`, `other_ms` and `wait_ms`
  add up to the time from the start of the field to `host_ns`, the start of the
  next. `rewind_ms` covers saving the field into the rewind history, the
  worker's result and dropped old cuts. It is not part of `emulation_ms`. The
  NES, SNES, Game Boy, Neo Geo Pocket, Atari 2600 and Mega LD sessions capture
  inside their field, so most of that cost is in their `machine_ms`.
  `captured` is `full`, `delta` or null: what the field stored in the rewind
  history. `rewind` and `pictures` hold counts, not times: see `RewindActivity` and
  `PictureActivity` in `top-runtime`. The CLI prints the times of full and
  delta captures apart, and the counts at the last field. Recordings made
  before this row existed have none, and a `top-perf` from before it rejects a
  recording that has it.
* `end`: `dropped_rows`, the number of rows rejected by the bounded writer
  channel. A nonzero value means the recording is incomplete. A missing end
  row means it was interrupted or writing failed; the CLI marks this explicitly.

No ROM bytes, save contents, key or button values, game paths, device names,
usernames or hostnames are recorded. Only the requested filename title and
content hash identify a game. The worker reports filesystem errors through
the desktop notice. An interrupted recording can still be inspected up to its
last complete JSON line.

## Input latency

A `frame` row that shows a field for the first time also follows its input.
All times are on the shared host clock. A field is null, or absent in older
recordings, when it is unknown or does not apply. A redraw has none of them.

| Field | Meaning |
|---|---|
| `input_publication` | Number of the publication of controls that the field latched |
| `input_change` | Number of the newest control change, only on the first picture that can show it |
| `dequeue_to_publish_ms` | From reading that change from the SDL queue to offering it to the core |
| `dequeue_to_latch_ms` | To the start of the first field that latched it |
| `dequeue_to_return_ms` | To the return of the present call of this picture |
| `missed_latch` | An earlier field latched after the change was read and before it was published |
| `latch_to_post_ms` | From this field's latch to handing its picture over |
| `post_to_take_ms` | From there to the desktop taking the picture |
| `latch_to_submit_ms` | From this field's latch to just before the present call |

`top-perf` prints how many samples stand behind these columns and how many
latches were missed, then their p50/p95/p99 with the other columns. The session
diagnostic log has one summary line for each five seconds with a change.

What the numbers do not say:

* The first time is when the application **reads** the event. The device, the
  system and SDL's queue can hold it before that. An event that waited in the
  queue during a swap is not counted as a missed latch, because its arrival
  time is not known.
* The last time is when the present call returns, not when the display shows
  the picture.
* Only buttons and keys that reach the game are numbered. Sticks, pointer
  devices and captured keyboards are not. If several changes arrive before one
  field, the newest is followed.
* A picture that is overtaken before it is shown hands its change to the one
  that replaced it. A change from before a pause, a load or another playback
  jump is dropped, and so is one whose picture was never drawn because the
  window was hidden.

Button to screen, including the device and the panel, needs an external test:
film the controller and the screen at a high frame rate, or use a light sensor
on the screen. Keep that result apart from these columns.

## Accounting and presentation boundaries

The emulation thread and presenter run concurrently. In presenter-paced mode,
the core parks awaiting an acknowledgement while the desktop renders and
waits for the display. Adding that core wait to the desktop's presentation
cost counts the same elapsed time twice.

The panel's component bars now partition **one core field plus its preceding
core wait**, averaged over the same eight sampled fields. Percentages use the
sum of those exclusive durations, so they partition measured time even when
a slow field exceeds the nominal content budget. The nominal budget and
frame interval graph remain separate. The runtime's unclassified root time is
called **Frame overhead**, rather than Presentation. Presenter call phases
are shown separately in milliseconds, with no percentages added to that
partition. They overlap the core wait and must not be added to it. The
additional UI diagnostic includes UI upload calls and the panel diagnostic
is its exclusive profiling scope; these diagnostics are not extra frame
budget components. The UI row explicitly labels its overlap with Upload /
encode. Drawable averages exclude unavailable observations and read `n/a` if
none are available.

The desktop uses SDL's Metal renderer, not wgpu. With timing enabled:

1. Source conversion/upload, UI texture/mesh calls and flushing the offscreen
   composition into the backbuffer are measured as `upload_encode_ms`.
2. Before the final backbuffer copy, the SDL Metal encoder interop boundary
   obtains the drawable. `drawable_wait_ms` includes that call's encoder/pass
   setup as well as `nextDrawable` blocking; it is **not a pure wait estimate**.
   Unsupported backends or failed timing probes report null, rather than
   guessing a wait from total presentation cost. A NULL encoder or failed
   timing-only flush never requests renderer recovery: the normal copy/present
   path continues and remains responsible for reporting genuine errors.
3. Pending backbuffer commands are flushed immediately before the existing
   present call, exposing upload/encoding work separately from
   `submit_present_ms`. That last call can still contain command submission,
   driver synchronization, and vsync blocking; SDL offers no separate pure
   vsync-wait clock. It is never also included in upload/encode.

`frontend_ms` is the remaining measured desktop paint pass (UI layout and
handling), excluding those three presentation phases. Source conversion can
precede the paint pass; its duration is added to upload/encode.
`frontend_sleep_ms` accumulates actual event-loop sleeps since the last
successful presentation. Other event processing and scheduling gaps are
visible in the interval but not attributed to an invented component.

The recording keeps both concurrent lanes as raw observations; summing core
and desktop durations does not reconstruct the frame interval. Profiling
scopes keep their existing sample rate; plain fields do not open Linux PMU
counters while recording. A bounded 4096-row channel uses nonblocking sends;
a separate worker creates directories, probes OS/CPU metadata and writes
through a 256 KiB buffer. No file write occurs on the emulation or presenter
thread. Shutdown waits for the writer after stopping the game.

The Metal boundary is documented by
[SDL_GetRenderMetalCommandEncoder](https://wiki.libsdl.org/SDL3/SDL_GetRenderMetalCommandEncoder);
queued work is exposed through
[SDL_FlushRenderer](https://wiki.libsdl.org/SDL3/SDL_FlushRenderer).
These CPU boundaries cannot diagnose GPU execution time by themselves.

Live stage wall times use sparse adjacent boundary pairs rather than reading a
clock at every CPU/bus/audio event. All deterministic work counters are retained.
Stage estimates are normalized to the whole measured core interval, including
accounting overhead, so the component bars still partition one field plus its
preceding wait. Short stages have sampling noise; individual bars are estimates.
The exhaustive path remains available through `top-bench --exhaustive`.

On macOS, the core, presenter and SDL audio callback threads request
`QOS_CLASS_USER_INTERACTIVE` once per thread. Failure is non-fatal and logged at
debug level. Other platforms keep their default scheduling. The request uses
[Apple’s pthread QoS API](https://developer.apple.com/library/archive/documentation/Performance/Conceptual/power_efficiency_guidelines_osx/PrioritizeWorkAtTheTaskLevel.html).
