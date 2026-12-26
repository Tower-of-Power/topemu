# Cartridge compatibility sweep

Build and run the headless driver from the workspace.

```sh
cargo build --locked --release -p compat-sweep
target/release/compat-sweep run --output "$HOME/.cache/top-compat/local" -- /path/to/cartridges
target/release/compat-sweep summary --hashes "$HOME/.cache/top-compat/local/results.jsonl"
```

Pass individual cartridge files or directories. Directories are scanned one
level deep for `.bin`, `.md`, `.gen`, `.smd`, `.mdx`, `.sms`, `.gg`,
`.32x`, `.sg`, `.sg1000`, `.sc`, `.sc3000`, and `.sf` files. The shared content identifier uses extensions and headers
to select a family. A typed conflict produces an `ambiguous` record with
the candidate families. Use `--family md|32x|sms|gg|sg|sc` to select a family.
The output must be outside a Git working tree.

Mega Drive defaults to early NTSC. Pass `--pal` for PAL. Its journal
resumes by SHA-1 of the original file bytes, including historical records.
Use a fresh output directory for a different MD build or configuration.

The DSP of an SVP cartridge starts from a ROM inside the chip that
no cartridge image contains. By default the sweep starts it from the cartridge
instead, and the record lists `U-0197` under `strict.hypotheses`. Pass
`--svp-irom FILE` (2,048 bytes) to run with the ROM. The record of an SVP
cartridge then has the ROM's `svp_irom_sha256` and its own `run_key`, so it
does not replace or skip the run without the ROM. Images that select another board
ignore the option. PNGs are named by cartridge hash only, so use a separate
output directory to keep the pictures of both runs.

SMS and GG identify the full raw cartridge payload by SHA-256. A separate
`run_key` covers the payload, executable SHA-256, native profile, boot
mode, mapper wiring and SRAM geometry, input script, field budget, and
other report settings. Matching completed attempts resume across aliases.

By default the sweep runs 3,600 fields. On port one it presses Start for six
fields beginning at inputs 600, 1200, 1800, and 2400. It presses A for one
field at inputs 900 and 2100. A custom `--script FILE` replaces that schedule.
The file is a JSON array, for example
`[{"field":600,"port":0,"buttons":128},{"field":606,"port":0,"buttons":0}]`.
Use ascending zero-based field indices, zero-based ports, and the MD button
masks in `top-io`. Each change replaces the held mask for that port.

For an SG-1000 pad retry, pass
`--script tools/compat-sweep/sg-pad-probe.json`.
The script sends separate button and direction pulses on pad one with
released fields between presses. It leaves the console Pause contact
released. Use it to compare a silent run with a pad-driven run on the same
cartridge board and field budget.
Count a title that passes only with the pad script as **needs input**.

Each MD record includes the normal and strict pass outcomes, the first device
stop and associated unknown IDs when applicable, the last complete VID2 and
AUD1 digests, and parallel SRAM writes (including same-value writes). The
sweep writes full-aperture `measured/1` PNGs after completed fields 600,
1800, and 3600. The private index holds original basenames. Share only the
report by hash and class. PNGs and the private index stay local.

### Reading Mega Drive boot coverage

For each SHA-1, `idle` records a normal power-on run without input, including
status, completed fields, first and last picture, longest backdrop run, signal
flags and class. It uses the same board, thresholds and budget. If no press
falls within the budget (including an empty script), the sweep reuses the
normal pass. Otherwise this costs one additional pass. Only the requested
run produces captures, performance measurements and a strict replay.

The top-level `class`, flags and field numbers still describe the requested run.
`scripted` indicates a scheduled press in the budget of a loaded image.
`summary --hashes` lists the same hash under both `md idle` and `md scripted`
(or `md normal` without a press). Count only the idle group for boot coverage.
An idle pass with no picture before the black threshold is `no_picture_yet`.
The Markdown renderer uses the idle class for new rows and keeps the requested
class in Notes. Historic rows retain their original class and resume key.
Use a fresh output directory to collect controls for those hashes.

`input_sensitive` marks a scripted black or stuck flag when both passes
completed the same budget and idle showed a picture without either flag or
an inconclusive stuck probe. This evidence calls for manual reproduction.
It cannot distinguish a legitimate menu or transition from an emulation bug.
`recent_inputs` holds up to six changes through the last picture and the next
six changes within completed fields. With no picture it retains the last six.
Input index N immediately follows completed field N. Keep the original custom
script to replay longer sequences.

The four full hashes identified in issue #225 carry an `environment` label
(`exercise_peripheral` or `receiver_service`). They run normally and appear
in separate groups outside ordinary MD boot counts.

The requested run's primary class uses this precedence:

1. Panic, needs board profile, load error, runner error, or device stop.
   The board profile result means the cartridge loader needs more mapper or
   save hardware information before the emulator can run the image. It is
   a loader refusal, not an emulation failure: no field ran.
2. Stuck, no picture, black, then silent. These flags are independent.
   A stuck candidate has, at the end of each of the last 600 completed
   fields, interrupt mask 7, a 68000 PC within one 16-byte window, and work
   RAM unchanged since the previous field. A change to RAM, a lower mask or
   a PC outside the loop during the probe makes `stuck_probe` `responsive`.
   Only an `unresponsive` probe confirms the flag. Black means every
   unblanked code matched the live
   backdrop for the last 600 completed fields, including the backdrop's
   shadow gain where enabled. No picture is black where no field ever showed
   a non-backdrop dot. `first_picture_field`, `last_picture_field` and
   `longest_black_run` describe the whole pass, so a mid-run transition
   (a black thumbnail) can be told apart from a black ending. Silent means
   the absolute stereo PCM peak stayed below 32 throughout the normal pass.
3. Strict stop, hypotheses, then ok. The strict replay starts with
   `strict_video`, which disables every registered hack. When it stops only
   because the game needs registry-default hypotheses (those the normal
   pass runs with), it records them under `strict.hypotheses` with field
   and tick, enables exactly those through the registry selection, and
   replays from power-on. Strict stop means the replay then stopped on
   something no registry default covers. Hypotheses means it completed
   with at least one default hypothesis. Ok means it completed in strict
   video. Only the first round is `strict_video`, so strict-only checks such
   as U-0300 cover the fields before the first recorded hypothesis.

A stuck candidate or a black tail after a picture triggers up to 120 extra
fields outside the measured budget. The probe releases port one, then pulses
Start, A, B and C for six fields each with one released field between pulses.
`black_probe` records `picture` or `no_picture` without revising the measured
black flag or last picture. Interrupted probes report `incomplete` for any
unresolved observation. Progress during a probe can be automatic.

`--stuck-fields`, `--black-fields`, `--silent-below`, and `--fields`
override the defaults. The Linux PMU records retired user-mode instructions
on the sweep's thread during the normal pass, with counting paused for PNGs.
The pass compares dots with the backdrop until it sees a picture in each
field, which keeps aligned dot groups off for those spans. Compare rates
within one sweep build, not with md-bench.
The rate uses emulated reference ticks. The strict replay, ROM loading, and
report writing are outside the measured interval. Unavailable or multiplexed
measurements are null. The summary ranks up to ten measured ROMs by rate and counts the titles
needing each registry-default hypothesis.
Pass `--wall-time` to include a separate `wall_seconds` observation. It has
no effect on classification or ranking.

## 32X cartridges

```sh
compat-sweep run --output "$HOME/.cache/top-compat/32x" --family 32x \
  --fields 1800 --32x-bios /private/68000.bin /private/master.bin /private/slave.bin \
  -- /private/cartridge.32x
```

The three BIOS arguments are the M68000 overlay (256 bytes), SH-2 master
(2,048 bytes) and SH-2 slave (1,024 bytes), in that order. No firmware is
bundled. Omitted firmware reports `unavailable_bios`. Use `--pal` for overseas
PAL and `--japan` for domestic NTSC; the default is overseas NTSC.

The adapter uses the native session's headless composite path. Its default
script presses port-one Start for six fields at inputs 300 and 900. A custom
`--script` replaces this schedule using the same MD button masks as above.
For each scheduled port-one Start press at 300 or 900, a RAM-only savestate
is taken at the preceding cut. A control branch omits that press and runs
60 fields, retaining all other input. The saved cut is restored, and the
main branch presses Start and continues; native picture SHA-256 digests
are compared at matching fields. No whole-game control replay is needed.
A picture difference establishes input response; automatic animation shared
by both runs does not. No control claims to identify a specific menu or scene.

Reports include per-field VID2 and native picture digests, the last AUD1,
emulated fields, PCM peak, first/last picture fields, `boot` (at least one
completed field), image/audio signal flags, first strict stop and device
faults. A `FrameDone` without a canonical A/V digest is retained as a null per-field
digest and listed in `incomplete_fields`; execution continues. Such a field
cannot establish an input response. The final `incomplete_output` class
flags these observations without treating them as a device or host stop.
The strict probe disables all hypotheses and records its first device stop
within a 60-field budget, without enabling or replaying past it. Device fault
codes and diagnostic entries are native host-API reports;
they are not translated into unsupported hardware diagnoses.

Image signal means spatial colour variation in the active native composite;
a uniform background does not suffice. Audio signal uses `--silent-below`
(default 32). `nothing` means no image signal; `loads` means an image signal;
`intro` also requires the input response above. These labels describe evidence
only. The sweep never establishes `ingame`, playable or higher. Uniform images,
late input responses and scene correctness require follow-up inspection.
Failure class is independent: load error, device stop, incomplete output,
no picture, silent, or `ok` (budget with picture and audio). A later failure
does not erase earlier intro evidence. A failed savestate save/restore is
`state_error`: the run stops at its last verified main-path cut and never
continues from the no-press control branch.

One `<SHA1>-native.png` capture file is retained per executed cartridge, at
the last canonical complete field (`capture_field`), using native pixels and `measured/1`. It is refreshed
at each 60-field checkpoint and the final cut. A private progress JSON allows
a supervising process to retain checkpoint evidence on a host deadline.
Captures and detailed journals stay private.

Normal execution stops at 1,200 fields if neither Start check shows an input
response; responsive runs continue to `--fields` (1,800 in this corpus).
Per-pass `host_seconds` measures main-path field work, including software
video delivery, native rendering and digest work, and excludes branches and
capture writes. The private corpus supervisor additionally records total
process wall seconds and main-path fields per host second, including all
probe/capture overhead. Rates depend on host load and concurrency. The census
used up to three cartridge processes, serialized ZIP fetches, and a 900-second
process deadline. A deadline is `timeout (host)`, never an
emulation failure; only the last committed checkpoint is retained.
32X records use full-payload SHA-1 plus a run key covering the executable,
BIOS SHA-256 hashes, settings and input. Use a fresh output directory for each
sweep; matching completed attempts resume. MD's historical SHA-1 resume
records remain compatible.

To publish a hash-only table from the local journals:

```sh
python3 -I tools/compat-sweep/render-compat.py --system 32x --build BUILD \
  --set Retail /private/results.jsonl /private/private-index.jsonl \
  --output docs/compatibility/32x.md
```

The 32X renderer describes the 1,200/1,800-field retail schedule above. Its title,
region and full hash columns identify exact editions. It rejects higher states
and intro rows without a recorded Start response. Update the documented
budget and corpus scope before adapting this renderer for another sweep.

## Master System and Game Gear

The SMS2 export NTSC and native twin-ASIC GG profiles start from direct
boot. On these families, `--boot bios` reports `unavailable_bios` and
`--pal` reports `needs_board_profile`. Records include the completed
fields, VID2 and AUD1, PCM peak, and observed changes to battery SRAM.
SMS and GG report `strict.status` as `not_applicable`.

The same input format drives both profiles. Port one Start maps to SMS
Pause or native GG Start. B and C map to buttons 1 and 2, and A aliases
button 1. Port two drives the second SMS pad. Game Gear uses the local pad.

A stuck candidate has a Z80 PC sampled within a 16-byte window and stable
WRAM, memory-control latch and native field output throughout the final
`--stuck-fields` samples. For up to 120 additional fields, the sweep
releases the console button and then holds it for six fields. A change to
one of those signals or a PC outside the loop window marks the candidate
`responsive`. On SMS, the press field establishes a new WRAM baseline so
stack writes from the Pause handler do not count as progress. The probe
looks for progress in the fields that follow, then tries each button on
the first pad. An unresponsive candidate
is `stuck`. The probe is outside the measured field and PCM budget.

Black means the presentation aperture had no nonzero colour during the
trailing `--black-fields` window. `no_picture` means the pass never showed
colour. SMS/GG reports include `cartridge_board` and
`cartridge_board_inferred`. A pictureless run on inferred Sega wiring
with a full-payload SHA-256 match to an unsupported-board control from
reference 469
reports `needs_board_profile`. GG uses the native LCD window.
`video_changes` counts changes
between consecutive native field digests across the measured pass, so a
static scene can still be active. `silent` uses the same PCM peak threshold
as MD.

`--timeout-seconds N` runs each SMS/GG image in a worker with that host
deadline. Zero uses the in-process runner. An expired deadline is
`host_timeout`. A failed worker, input admission or capture is
`host_failure`. Both classes can be retried with the same run key. An
unreadable file is reported by input number on stderr. Other inputs in the
batch still run.

Ordinary tests run with `cargo test --locked -p compat-sweep`.
`tools/frontend-mf1.sh` also assembles and runs the M-F1 sweep variant.
