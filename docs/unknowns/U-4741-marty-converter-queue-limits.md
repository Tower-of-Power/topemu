---
system: marty
component: "Sound"
question: "What do ports 04E7h and 04E8h give when the converter's queue is full, and when it is empty?"
impact: low
impact_note: "software that records sound could get old samples first, or read a value that is not a sample"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4741 — Limits of the converter's queue

**Question** — What do ports `04E7h` and `04E8h` give when the converter's queue is full, and when it is empty?

**Why it matters** — The converter runs all the time, so the queue is full whenever software starts to read. Software that does not empty it first gets either the first eight samples since the last read or the newest eight.

**What the references say** — The *FM TOWNS Technical Databook* (3rd ed.) gives the rate, 19.2 kHz, and eight stages. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/audio/audio.cpp:283-286`) has no queue: the data port always gives the newest sample and the status always says ready; its port list calls a write to `04E8h` a clear (`src/system/io.cpp:1212-1215`) and ignores it. The public hardware test 3.13 (`fmtowns-tests`, commit `248c37a0`, `disc3-sound-cd/t313_irq.c:158-183`) reads both ports 256 times at intervals of about 100 µs, slower than the converter, and always finds a sample.

**How it could be settled** — On a console, play a slow ramp from the PCM chip, wait, then read the status and data twelve times without a pause: the order and size of the first eight values tell which samples the queue kept, and the rest tell what an empty queue gives.

**Current implementation choice** — A full queue loses its oldest sample, so that software gets recent sound as in Geartowns. An empty queue says that it has none and gives the last sample again. A write to `04E8h` empties it. See `crates/top-marty/src/mixer.rs`.
