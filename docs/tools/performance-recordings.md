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

A new game picture carries the publication its field sampled. Each SDL pump
publishes a snapshot, even when the controls did not change. The sequence
and timestamp travel with the controls under the same lock. A redraw,
preview, repeated picture or rewind contributes no latency samples. The
desktop enables input timing for a recording or a session diagnostic log.
The latter prints a summary every five seconds when controls change.

All `_ns` points below use the runtime monotonic clock. Older v1 files can
omit them. `top-perf` computes intervals from the points when available and
accepts older files that have only the intervals or no input data. Unknown
values are null. A backwards interval is unavailable. The CLI gives the
sample count with each distribution and prints dropped rows separately.

| Field | Meaning |
|---|---|
| `input_publication`, `input_published_ns` | Sequence and publication time of the snapshot the displayed field consumed |
| `field_latched_ns` | When that field sampled the controls under the SDL provider lock |
| `mailbox_posted_ns`, `mailbox_taken_ns` | Handoff to the mailbox and selection by the desktop, before conversion |
| `present_submitted_ns`, `host_ns` | Immediately before and after the backend's final present call |
| `publish_to_return_ms` | Age of the consumed snapshot at swap return, including idle pumps |
| `input_change` | Sequence of the newest change, once on the first picture that can show it |
| `change_dequeued_ns`, `change_published_ns` | Application dequeue of that change and the first publication that offered it |
| `change_latched_ns` | First field that consumed the change, even if its picture was overwritten |
| `dequeue_to_publish_ms`, `dequeue_to_latch_ms`, `dequeue_to_return_ms` | Age of the change at first publication, first latch and swap return |
| `missed_latch`, `missed_latches` | Whether a poll missed the change and how many eligible polls fell between dequeue and publication |
| `latch_to_post_ms`, `post_to_take_ms`, `latch_to_submit_ms` | Intervals for the displayed field, using its own latch |

For example, a change dequeued at 10 ms and first latched at 16 ms can
survive an overwritten picture. Suppose the next field samples a 30 ms
publication at 32 ms. Its present call starts at 35 ms and returns at 48 ms.
The change took 6 ms to latch and 38 ms to return. The displayed field
took 3 ms to submit and its snapshot was 18 ms old at return.

Only game key and button transitions are numbered. Analog sticks, pointer
events, captured typing and keys directed to a separate tool window are
excluded. Turning timing on or off discards in-flight timestamps. A tap
across that boundary still reaches the game. If a partial cancellation
leaves the newest change ambiguous, its timing is omitted.

Start and Select retain their original dequeue times through chord detection.
A short buffered tap can deliver its press and release on successive polls.
A pause, load or other timeline jump discards old changes. The driver keeps
the last 64 eligible polls. If that history is too short to count all
misses, the count is unavailable.
The CLI sums known counts across recorded changes and reports missing ones.

SDL dequeue measures when the application read the event. Device latency,
OS arrival and time spent in SDL's queue are unknown. In particular a
dequeue just after a swap cannot establish that the event waited during
the swap. The CLI reports that count as unavailable. Swap return is a CPU
boundary and says nothing about when the panel scanned out the picture.

### Checking the measurement

The headless runtime test
`latency_press_to_color_agrees_with_and_without_recording_in_both_pacing_modes`
alternates a synthetic pad, checks the resulting pixel and exact virtual
intervals, and compares audio/video digests. It prints host elapsed time
with the recording sink off and on. This includes test synchronization and
excludes disk writes. Use the same release build, game, scene and display
for a desktop overhead comparison. Compare the session log frame times
with recording off and on. Record 120 seconds of taps at 60 Hz with VSync
on, repeat with VSync off, and keep each file's latency counts, percentiles
and drop count. For a comparison with the earlier pump order, use a build
with the same trace and the pump order from before #2191.

### Optional external button-to-screen test

Film the button contact indicator and a fixed patch of the display in one
high-speed shot, or timestamp the electrical contact and a light sensor on
the same clock. Use a scene that changes that patch on a press. Repeat
across refresh phases and report the camera period or sensor resolution,
display mode and contact-to-light distribution separately from the trace.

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
