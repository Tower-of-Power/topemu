<!-- SPDX-License-Identifier: MPL-2.0 -->
# System cost census (`topemu --census`)

The census answers one question for every system in the same way: how much host
time does one field cost, and does that fit in the time the field lasts? For
the cost of a component in one family, use [`top-bench`](top-bench.md).

## Running

```sh
topemu --census MEDIA [--warmup N] [--fields N] [--system NAME] [--input FILE]
       [--stages] [--config PATH] [--bios-dir DIR]
```

It opens the media through the desktop's launch path, with an empty data
folder, and runs it from power-on: `--warmup` fields (600) that are not counted,
then `--fields` counted ones (1200). The same media runs with rewind off and
then with rewind on (10 seconds, the desktop default). Each run prints one line
of JSON. `--stages` adds a run with the runtime's sampled stage timer and
prints the share of each stage. `--input` is a JSON array of
`{"field", "port", "buttons"}`, with the buttons of a pad from that field on in
`RetroPad` bit order. Fields count from power-on.

No window, graphics surface or sound device opens. The sound goes to a null
device that pulls what the runtime resampled, so the time of a real device is
not included. Neither is the work of the presenter thread.

`tools/system-census.py` runs a folder of media, or a list, and prints the
table. It needs only Python 3.9:

```sh
python3 tools/system-census.py run --binary target/release/topemu \
    --bios FIRMWARE_DIR --out rows.jsonl MEDIA_DIR
python3 tools/system-census.py table rows.jsonl
```

The tool describes the format of a list. Look at the workload before you trust
its row: a disc that waits at a BIOS screen has a cost too. `topemu
--mcp-script` takes screenshots at the same fields, and `scene` in the list
puts what they show in the table. Rows name media by the SHA-1 of the file, and
a disc also by the SHA-1 of its raw data track (`data_sha1`). With `--copy` it
copies one workload at a time, for media on a network mount.

## What a field holds

The runtime is in timer-paced Play. Its clock never waits, so the core thread
runs flat out and the clock is asked to wait once per field. The census reads
its counters there.

| Part | Content |
|---|---|
| `field` | Everything the core thread does between two waits |
| `machine` | The session's run and the copy of the picture |
| `disc_ms` | Disc reads on the core thread, in milliseconds only |
| `rewind_capture` | Saving the state and the picture into the rewind history |
| `audio` | Resampling and submission |
| `other` | Status, commands, pacing and handing the picture over |

Each part has the median (`p50`), `p99` and `worst` of host milliseconds and of
user-mode instructions. They are the parts of the runtime's own account of a
field, which the performance panel and the diagnostic log show. The runtime
reads its clock at both ends of a part, and the census reads its counters
there. The time of `machine` leaves out the disc reads; its instructions hold
them. The runtime keeps the account only for the panel or the log, so the
census runs with a log that goes nowhere. A field that reads the clock at
another place, for example at a change of video mode, stays in `field` only;
`split_fields` counts the others.

`other_threads_instructions` is a mean per field over every other thread:
rewind compression, decoders, save writer. The runs go as fast as they can, so
a slow helper thread gets less work per field than it does in real time.

`profile` is the execution profile the launch chose, on a system that has more
than one. Jaguar starts in Exact; `"options": {"jag_execution_profile": "play"}`
in the list selects Play.

`budget_ms` is the emulated time per field. A row fits when `field` stays under
it. `audio_frames_per_field` comes from the declared rates. `state_bytes` is the
size of a user save at the last field, and `rewind_cut_bytes` the mean size of
a stored rewind cut. A session that refuses the save has no size and gives the
reason in `state_error`. With no `rewind_cut_bytes` in the row with rewind on,
the session made no capture, and the table leaves the capture empty.

## Reading the numbers

Instructions need Linux and a processor counter that the kernel grants; without
one they are `null`. They do not depend on the load of the host. Milliseconds
do: compare them only from an idle machine. The tool adds the host's one-minute
load average at the start and the end of each row (`load`) and marks the row
`busy` above 2; the census itself is a load of 1. Two builds compare when media,
warm-up, fields and firmware are the same.
