<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0068 — Rendering inside a machine: numbers, threads and a GPU engine

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's
  delegation. Read whole by the guardian at `a55864694` and accepted with six
  edits (F3, W2, A5 with §6.4, G3, the origin of the two GPU stages, this line),
  which were made after that read.
  Amended by [ADR-0071](0071-large-states.md) (accepted) — §6.4 A5 and A6: what
  an anchor is and who pays for it.
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3134 (worker threads), #3167 (exact GPU renderer), #3175 (draw-list
  triangles); [ADR-0004](0004-cpu-core-form.md) §8 and §10,
  [ADR-0005](0005-presentation-enhancement-integrity.md) §8 and §10,
  [ADR-0010](0010-island-threads.md) §3 (still proposed),
  [ADR-0040](0040-multi-machine-bench.md) §2.12,
  [ADR-0044](0044-draw-list-enhancement-contract.md),
  [ADR-0053](0053-playstation-family.md), [ADR-0056](0056-saturn-family.md),
  [ADR-0059](0059-nintendo-64-family.md), [ADR-0060](0060-dreamcast-family.md),
  [ADR-0062](0062-zeebo-family.md),
  [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md); answers of
  the five family threads, 2026-12-24 (§1.2)
- Amends: ADR-0004 §10 (one library crate may use host floating point) and §8
  (one more executor argument); ADR-0044 §6, last row (who feeds a GPU
  renderer); ADR-0062 §6 item 5 (where a family may use host floating point)
  and §9, last item (worker threads)

Code was read at `afb32249b`. Nothing here was compiled, run or measured. A
signature, size or cost is **UNVERIFIED** until its step lands.

## 0. Decision in brief

1. **Numbers.** A renderer uses integers where the chip does: five of the seven
   families. The other two may use the host's binary32 and binary64 through one
   library crate of closed types. The lint keeps `f32` and `f64` out of every
   other core crate. `top-softfloat` is the oracle.
2. **Threads.** The core never creates a thread. The caller hands in an
   executor; without one, the work runs in place. A job reads frozen input and
   writes only its own output. The core merges in a fixed order, before anything
   can see the difference.
3. **Match** means every guest byte and every saved byte, at every point where
   somebody can look. A picture that looks the same is not a match.
4. **GPU.** A GPU engine takes the same frozen jobs and computes in integers. It
   first runs as a shadow of the software engine, which stays the authority.
   Later, as an option that is off by default, its bytes may become guest memory.
   These two stages are the guardian's decision of 2026-12-24, taken under the
   owner's delegation on a question of this ADR's author.
5. The core sees bytes. It never learns that a GPU exists.
6. 3DO and Jaguar get no render jobs. They stay with ADR-0044.

## 1. Context

### 1.1 The seven families today

| Family | Crate | Arithmetic | Unit of work | Draws into |
| --- | --- | --- | --- | --- |
| PlayStation | `top-psx-gpu` | integers, 12 fraction bits | one packet, `Gpu::draw` | the video memory that also holds its textures |
| Nintendo 64 | `top-rdp` | integers | one line, `Rasterizer::step` | main memory with hidden bits |
| Saturn | `top-vdp1`, `top-vdp2` | integers | one part, `step_list`; one line | its own frame buffers; the raster |
| Dreamcast | `top-pvr2` | binary32 through `top-softfloat` for planes, depth and texture positions; integers for colour | a tile of 32 × 32 from a `Snapshot` | the frame stage is on a branch |
| 3DO | `top-madam` | integers | one bus beat | main memory |
| Jaguar | `top-tom` | integers | one bus slot, or `play_burst` | main memory |
| Zeebo | `top-gles1` | `i128` for coverage; binary64 rounded to binary32 through `top-softfloat` for the rest | the draw command is on a branch | its own colour, depth and stencil |

*Failing scenarios.*

- **Numbers.** `top_pvr2::setup::Plane::at` is two multiplications and two
  additions, for each plane and each pixel. Each one is a call that unpacks,
  widens to 128 bits, rounds and packs. The host has one instruction for it that
  gives the same bits.
- **Threads.** The Nintendo 64 rasteriser keeps `combined`, `memory`, `noise` and
  a write buffer from one pixel to the next. A family that cuts its frame into
  bands without a contract gets another picture for each number of workers.
- **GPU.** A game draws a shadow, reads it back with the processor, blurs it and
  uses it as a texture. An asynchronous GPU renderer shows a broken shadow there;
  the author of one describes this case \[7]. Comparing pictures of other scenes
  would not have found it.

### 1.2 What the family threads answered

| Family | Answer | Confidence |
| --- | --- | --- |
| PlayStation | Pixel order inside a primitive can be seen when it samples what it draws. In the reference, drawing time needs geometry, mode and a walk over texel addresses for the cache, never a pixel result. A palette is loaded whole. Texture entries stay stale after the memory changes. | single source, an emulator read as source |
| Nintendo 64 | Lines are independent under six conditions (§5.2). Noise is most likely a function of the chip's clock, so a line can jump to its own start. | a wiki, a console capture and a reference emulator; the parts are marked in §5.2 |
| Saturn | VDP1 time depends on texels through end codes only. It never depends on the frame buffer. | single source for the times; the manual for end codes |
| Dreamcast | The chip does not freeze texture memory during a render. The snapshot is our contract. With strip buffers the output must arrive in step with the display. | inferred from the official document |
| Zeebo | A title can read back colour only. Depth and stencil show through later drawing. Coverage fits 64 bits with a viewport limit. Interpolation needs a new rule, not a restatement. | the OpenGL ES 1.1.12 specification and the crate |

### 1.3 What the tools promise

| Claim | Source | Status |
| --- | --- | --- |
| `+ - * /` and `sqrt` round to nearest, ties to even. Subnormals are kept. | Rust 1.98.1, documentation of `f32` \[1]; RFC 3514 \[2] | read |
| A result that is not a NaN has the same bits on all machines and at all optimisation levels. | LLVM 22.1.8 LangRef, "Floating-Point Semantics" \[3] | read |
| `a * b + c` is not fused unless the program asks. | follows from the row above; stated in \[2] | read |
| The sign and payload of a NaN are **not** determined. | \[1]\[2]\[3] | read |
| 32-bit x86 without SSE2 breaks these rules. Vector code on 32-bit ARM may. | \[2]\[3] | read; `tools/check-targets.txt` has neither |
| Code that runs under another rounding or flush mode has no defined result. | \[3], "Floating-Point Environment" | read |
| `sqrt` without `std` is unstable (`core_float_math`). | Rust 1.98.1, `core/src/num/f32.rs` \[1] | read |
| Metal may flush subnormals, may round toward zero, and has no `double`. | Metal Shading Language 4.1 §2.1, §8.1, §8.2 \[4] | read |
| Metal has 64-bit integers. Unsigned arithmetic wraps. Signed overflow is undefined, and a division by zero gives an unspecified value. | \[4] §2.1 and the section on operators | read |
| A compute rasteriser for the Nintendo 64 can equal its software reference on several vendors' GPUs. | parallel-rdp README \[6], which also lists one driver whose small integers fail | read; not reproduced |
| The two hosts really give equal bits for our code. | the tests of `top-hostfloat`, run on x86-64 and arm64 in debug and release (#3964) | tested 2026-12-24 |

## 2. Numbers

### 2.1 Rules

- **N1. Integers first.** A family whose chip works in fixed point uses integers
  in the whole renderer: PlayStation, Nintendo 64, Saturn, 3DO and Jaguar.
- **N2. One crate holds host floating point.** `top-hostfloat`, layer `library`,
  has two types with private fields: `H32` over `f32` and `H64` over `f64`. No
  public item of the crate names `f32` or `f64`.
- **N3. Closed operations.** `+`, `-`, `*`, `/`, negation, absolute value,
  comparison, conversion between the two types, from `i32` and `i64`, and to
  `i32` and `i64`. Each rounds once. Conversion to an integer cuts toward zero,
  saturates, and gives 0 for a NaN.
- **N4. NaN has one encoding.** `from_bits` and `bits` turn every NaN into
  `0x7FC0_0000`, or `0x7FF8_0000_0000_0000`. No operation shows the sign or the
  payload of one. State and pictures hold only what `bits` returns.
- **N5. Minimum and maximum** are written as comparisons with a stated result for
  NaN and for the two zeros. The library functions do not fix the sign of zero.
- **N6. Square root** goes to `top-softfloat` inside the crate. Its result is
  already tested against exact rational vectors. The only users are the fog
  distance, the normal and the rotation axis of `top-gles1`: at most a few for
  each vertex and light, none for a pixel. A new integer algorithm would need a
  proof to save little. When `core` has a stable `sqrt`, the crate can switch with
  no change of any bit.
- **N7. Hosts.** The host path is compiled for `x86_64` with SSE2 and for
  `aarch64`. On any other target, `wasm32-unknown-unknown` included, the same
  types compile over `top-softfloat`. A target joins the first list when it
  passes §2.4 itself.
- **N8. Users are listed.** `top-pvr2` and `top-gles1` may depend on the crate,
  and `top-session` for the check of §2.3 only (added 2026-12-24 with step 2).
  Processors are outside this ADR. A faster processor engine may use the types
  later under ADR-0004 §8. Exception flags still come from the soft path.
- **N9. A hardware rule can overrule this.** If a measurement shows that a chip
  cuts instead of rounding, or keeps fewer bits
  ([U-5223](../unknowns/U-5223-dc-isp-tsp-internal-precision.md)), the family
  writes that rule in integers. It does not bend `H32`.

The arithmetic path is not an engine. Host and soft give the same bits, so no
option, identity or saved state names it.

### 2.2 What the lint checks

`tools/arch_lint.py` gets one data table, `host_float`, with the crate and its
users. The rules on the text are:

1. `f32` and `f64` stay forbidden in every other core crate, as today.
2. Another crate that names `top-hostfloat` as a dependency must be in the table.
3. In the crate, no `pub` signature and no trait implementation names `f32` or
   `f64`.
4. In the crate, the only associated names of the two types are `from_bits`,
   `to_bits`, `is_nan` and `partial_cmp`. Every other method or path on them is an
   error. So that the message is clear, these are refused by name: `mul_add`,
   `sqrt`, `powi`, `powf`, `exp`, `exp2`, `exp_m1`, `ln`, `ln_1p`, `log`, `log2`,
   `log10`, `cbrt`, `hypot`, all trigonometric and hyperbolic functions, `min`,
   `max`, `minimum`, `maximum`, `clamp`, `floor`, `ceil`, `trunc`, `fract`,
   `round`, `round_ties_even`, `rem_euclid`, `div_euclid`, `recip`, `midpoint`,
   `copysign`, `signum`, `is_sign_positive`, `is_sign_negative`, `total_cmp`,
   `to_int_unchecked`, and every name that starts with `algebraic_`.
5. In the crate, no `%` on a float, no `core::arch`, `core::intrinsics`, `asm!`,
   `extern` or `std`.
6. No manifest and no Cargo configuration passes `llvm-args`.

### 2.3 The canary

Other code in the process can change the mode of a thread: an audio callback, a
GPU driver, a libretro host. Rust gives no defined result then \[2], so this must
be found, not tolerated.

- **F1. The check.** `top_hostfloat::environment_holds()` computes these through
  `core::hint::black_box` and compares bits:

  | Computation | Result | Finds |
  | --- | --- | --- |
  | `0x0000_0001 * 2^24` | `0x0100_0000` | subnormal operands read as zero |
  | `0x0080_0000 * 0.5` | `0x0040_0000` | subnormal results flushed |
  | `1 + 2^-24` | `0x3F80_0000` | rounding up |
  | `1 + 3 * 2^-24` | `0x3F80_0002` | rounding down or toward zero |
  | the first two, in binary64 (`2^-1074 * 2^53`, `2^-1022 * 0.5`) | `0x0020_0000_0000_0000`, `0x0008_0000_0000_0000` | the same for `H64` |

- **F2. When.** At session start; at the entry and the exit of every run call, on
  the thread that runs the core; and before every batch, on each thread that
  takes a job. Only families in the table of §2.2 pay for it. The cost is a few
  operations for a field and for a batch.
- **F3. When it fails.** At session start or at the entry of a run, the session
  refuses to run, with a message that names the cause. At the exit of a run or in
  a batch, the results of that run are not published, and the session stops with
  the message. It never goes on with a warning.
  - *What the player can go back to.* The newest rewind capture of this session
    that was taken before that run, or the newest anchor of §6.4 if the session
    keeps anchors and that one is newer. The session takes no extra copy for this.
  - *When there is neither*, the session ends with the message and offers nothing.
    States that the player saved before that run stay as they are.
  - *Where it is* (added 2026-12-24 with step 2). `FloatMode` in `top-session`
    wraps the run of a family that uses the crate. The stop carries
    `Diagnostic::FloatMode`. After it the runtime takes no rewind capture.
  - *A movie that is being recorded* keeps everything up to the last cut before
    that run, and is closed there as a valid, shorter movie. Input of the failed
    run is not in it. If the player stops it before going back, it has no state
    hash at its last cut, because the machine may be damaged. Its playback then
    ends as unchecked (ADR-0042), not as reproduced. If the machine
    runs on without going back, which only a refusal at entry allows, the
    recording is marked as tainted: the machine already has the input that the
    movie dropped.
- **F4. Who may restore the mode.** A crate that calls foreign code on a thread
  of the core puts the mode back before it returns to Rust: `top-libretro-host`,
  the video backends and `top-platform-sdl`. `top-libretro`, whose thread belongs
  to the host, may set the mode at entry and give the old one back at exit.
  `top-runtime` may set it once on a thread that it creates. Each is one audited
  function in a crate that is already on the unsafe allowlist. The core, the
  session and the check itself never restore. Nobody repairs the mode after a
  failed check, because the damage is already done.
- **Limit.** A change that is made and undone inside one run is not found. The
  compiler also gives no guarantee for the check itself under a wrong mode.
  Whether any driver or host really does this is **UNVERIFIED**.

### 2.4 The proof

One test runs each case through `top-softfloat` (nearest, propagation of NaN off)
and through the types, and compares bits. It runs in debug and in release on
both hosts of N7, as part of the general check.

| Class | Cases for each format |
| --- | --- |
| Edge pairs: 64 patterns (zeros, smallest and largest subnormal, smallest and largest normal, 1 and its neighbours, powers of two at the limits, infinities, quiet and signalling NaNs), every pair | 4,096 for each of `+ - * /` and comparison |
| Exact ties, built from the operands | 4,096 for each of `+`, `-` and `*` |
| Overflow and underflow boundary, one step to each side | 1,024 for each of `+ - * /` |
| Conversions: around ±2^31, ±2^63, 2^24 and 2^53, halves, subnormals, infinities, NaN | 256 for each direction |
| Random, fixed seed; half uniform in the bits, half with close exponents | 1,000,000 for each operation and conversion |
| The exact rational vectors of `top-softfloat` that round to nearest | all |

Division has no ties at the precision of its operands, so it has no row there.

The test also pins one digest over all results in the source. Both hosts must
reach that constant, so the comparison across hosts is a test and not a sentence.
The canary has a test too: with a wrong constant it must fail.

### 2.5 Compared

| Option | Exact on every host | Cost | Verdict |
| --- | --- | --- | --- |
| Soft floats everywhere | yes | one call for each operation; unmeasured | stays as the oracle, and on other hosts |
| Fixed point everywhere | yes | cheap | right for five chips. For the Dreamcast it would invent a precision, because its parameters are binary32 |
| Host floats, free use | no: NaN, `mul_add`, library functions | cheap | refused |
| **Host floats behind closed types** | yes, by the sources of §1.3 and the test of §2.4 | one instruction for each operation, expected | **chosen** for Dreamcast and Zeebo |

## 3. Threads

### 3.1 The executor

It lives in `top-bus`, module `work`, because the kernel, the chips and the
runtime can all name that crate. It has no host type in it.

```rust
/// Runs jobs. Every job runs once, and all have ended when `run` returns.
pub trait Workers: Sync {
    /// A hint for how many jobs are worth making. Never part of a result.
    fn width(&self) -> usize;
    fn run(&self, jobs: &mut [&mut Job<'_>]);
}

/// One piece of a batch.
pub type Job<'a> = dyn FnMut() + Send + 'a;

/// In place, in order. The default everywhere.
pub struct Serial;
```

- **W1. The core creates no thread** and names no thread, atomic, lock or clock.
  The lint already refuses those. `Workers` and the job type get one row each in
  the `dyn` allowlist: they are called for a batch, not for a pixel.
- **W2. Who hands it in.** The caller of a run call. `Exec` gains `workers()`,
  whose default is `Serial`. A family with render jobs runs under
  `WithWorkers<'_, Play>` in place of `Play`, so the count of two shipped copies
  (ADR-0004 §8) does not grow. The machine never stores the executor.
  *Exit.* That the count stays at two is **UNVERIFIED**. If step 3 shows a third
  shipped copy, or any change of code size in an existing family, `Exec` and
  `Play` stay as they are. The executor then becomes an explicit argument,
  `&dyn Workers`, of the run call of the families that have jobs, with one
  dynamic call for a batch. This ADR gets a dated line that says so. No other
  rule changes in either case.
  *Settled for existing families, 2026-12-25.* Step 3 changed no code size
  (§7.1, "The sizes of step 3"), so the executor stays in `Exec`.
  That a family with jobs ships two copies and not three stays **UNVERIFIED**.
  The Dreamcast was the first with jobs and merged without the sizes; §7.1 says
  how to measure them. The first pull request with a job in the Nintendo 64
  carries the symbol sizes that prove it, as a condition of the merge.
- **W3. What a job may capture.** Shared references to frozen input, and one
  exclusive reference to its own output and scratch. No observer, no sink, no
  machine, no executor, nothing from the host. A job starts no other job.
- **W4. Where jobs write.** Either into a private copy of its band, which the
  core loads before the batch and writes back after it in band order, or straight
  into its own part of a memory that is only a drawing target. The first form is
  for shared memories: in the PlayStation, picture and textures share rows, so
  rows cannot be handed out. Both forms pass through `MemBlock`, whose page marks
  the state layer needs.
- **W5. The number of jobs may follow `width`. No byte may.** Job numbers, job
  counts and arrival order reach no result, counter, saved byte or log.
- **W6. A panic** in a job ends the batch after the other jobs have ended, and
  goes to the caller. Nothing of that batch is merged.
- **W7. Scratch** is allocated when the session starts and is dropped with it. It
  is not state. Nothing allocates during a run.

### 3.2 Stage 1: queue, then fork and join

The core queues decoded work and runs it later, in one batch, while it waits. The
processor of the machine does not run meanwhile.

- **Q1. Time first.** The chip charges the time of a command, and raises its
  events, without the pixels. The time may need a walk over geometry and texel
  addresses, or a read of texels. That walk stays on the core's thread. A command
  whose time needs a pixel *result* is drawn at once, in place.
- **Q2. Frozen input.** A queued item keeps by value what later commands can
  change: registers, palette, texture memory of the chip (4 KiB on the
  Nintendo 64, one copy for each version in use). Large guest memory is not
  copied; Q3 keeps it unchanged.
- **Q3. Settle points.** The queue is drawn and merged **before**:
  1. a guest read, by any master, of memory that the queue writes
  2. a guest write to memory that the queue reads or writes
  3. a read of a chip register whose value comes from pixels
  4. a scan-out read of a queued line
  5. an item that would read what a queued item writes, or the reverse, unless
     the family keeps both in one band
  6. the end of every run call, whatever ended it. So saves, hashes, rewind
     captures, debugger views and movies always see settled memory
  7. a full queue
- **Q4. The queue is never saved.** By Q3.6 it is empty at every cut. A load drops
  whatever the replaced machine held.
- **Q5. Tests are conservative.** A range test may settle too early. That costs
  time and changes nothing. It may never settle too late.
- **Q6. In order when in doubt.** What a family cannot split is drawn in order, by
  one job.

`Exact` and every observed run use `Serial` and may draw at once. Results are the
same, so this is a choice for the debugger's order of events and not a rule about
bytes.

### 3.3 Stage 2: overlap

Later, a job may run while the processor of the machine goes on. It is allowed
only where the input is an **owned** copy and the machine knows the tick at which
the output becomes visible. The settle points of §3.2 then become wait points.
The Dreamcast is the first candidate, with its snapshot. Copying 8 MiB for each
render is 480 MiB/s at 60 renders a second; whether copying only changed pages is
enough is **UNVERIFIED**. This needs an executor call that starts work and one
that waits, and ownership instead of borrowing. It is a step of its own (§7) and
no first machine depends on it.

### 3.4 Who owns the threads

`top-runtime` owns one pool for the process.

- **P1.** The calling thread always takes jobs of its own batch. A batch
  therefore ends even if every worker is busy or the pool has none. No two seats
  can block each other.
- **P2.** The bench (ADR-0040 §2.12) hands the same pool to every seat. Seats may
  call it from their resident threads at the same time.
- **P3.** Run-ahead calls the same code. A hidden frame settles at its end like
  any other. No drawing is skipped because nobody looks at it: the guest may read
  it later. Its cost is therefore paid in full.
- **P4.** The libretro core, the command line and MCP use `Serial`, as ADR-0010
  §3 proposes for island threads.
- **P5.** The pool uses no unsafe code of ours. `std::thread::scope` for each
  batch and the `rayon` crate are the two candidates; `rayon` 1.12.0 is already
  in the lock file through librashader. Step 6 measured both: `rayon`, with permits (§7.1).

### 3.5 The proof every family owes

One frame, or one captured list, with 1, 2 and 16 jobs in a batch, and with an
executor that runs the jobs in a shuffled order from a fixed seed. Guest memory
and saved state must be equal to the run with `Serial`, byte for byte. The
shuffling executor needs no threads, so this test finds a wrong split on any
host. With the real pool, a second test delays jobs at random.

## 4. The reference and its fast siblings

- **M1. Vocabulary.** The **reference engine** is the renderer that the family
  writes first, in its chip crate. A **fast engine** is another implementation of
  the same function from job to bytes, in the same crate. `Exact` always uses the
  reference. `Play` may use any engine that has passed M4.
- **M2. Schedule and pixels are separate.** *When* a command runs and how long it
  takes belongs to the profile, as today: a family's `Play` may have another
  quantum, and that is part of its identity. *What* a job writes is one function.
  An engine never changes it. An engine is therefore not in the savestate
  identity, and a state loads under any of them.
- **M3. Match.** At every observation point, the following are equal to the
  reference under the same profile:
  1. every byte of guest memory, with hidden bits, depth and stencil
  2. every saved byte of the chip, with what its pipeline carries over
  3. every value that a register shows
  4. the tick of each event the chip raises, and the bus time it takes from others

  The observation points are the settle points of §3.2. Between them nobody can
  look, so nobody can tell.
- **M4. How it is shown.** Each family has a **capture** format: jobs with all
  their input. `top_rdp::capture` is the pattern. One tool runs a capture through
  two engines and names the first byte that differs, its pixel and the job. An
  engine passes with the family's synthetic suite, one capture for each mode and
  each pair of modes that interact, and with recorded captures. Captures of games
  stay out of the repository.
- **M5. No exception by tolerance.** An engine that differs has a defect. An
  accepted difference is an entry in [HACKS.md](../process/HACKS.md), is
  machine-altering, and is refused where HACKS.md refuses those.
- **M6. An engine that works per bus beat** is checked against the same list. If a
  faster 3DO CEL engine joins several beats into one, then items 1 to 3 must hold
  at each point where another master can look, and item 4 must hold for every
  access of another master that falls inside the joined beats. In practice it
  stops joining at the first beat that somebody else could observe or delay.
  `CelTimingPolicy::Fast` changes item 4. It is machine-altering today and is not
  a fast engine in this sense.

**Read-back makes a result machine state.** Everything in guest memory is, at
once. Depth and stencil on the Zeebo are too: no call reads them, but later
drawing shows them. An engine may keep a surface in another form only between two
settle points.

## 5. What each family does

### 5.1 The table

| Family | Has today | Changes | Step |
| --- | --- | --- | --- |
| Dreamcast | `number::Real` as the one number type; `Snapshot`; tiles without shared state | `Real` points at `H32`. Tiles become jobs. A render is a **series** of jobs that the machine may cut at tile boundaries: for strip buffers, whose output must arrive in step with the display, and for a later exact mode that sees a write during the render | 4, 5, 11 |
| Zeebo | binary64 for each fragment, `i128` coverage, no saved state yet | a viewport limit, so that coverage fits `i64`; a new integer rule for the fragment stage in place of rules 22, 24, 25 and part of 26, **before** #3876 saves the first state; the vertex stage uses `H64` and stays on the processor | 5z |
| PlayStation | draws a packet at once; `Gpu::draw` has no state between pixels; no texture cache (U-4524) | a queue; bands with private copies; in-order drawing where a primitive or a cached entry overlaps the target | 7 |
| Nintendo 64 | draws a line at a time; carried values in `Rasterizer`; a capture format | defined values at the start of a line; noise by clock; geometry walked ahead; bands | 8 |
| Saturn | VDP1 draws a part at once into its own buffer; VDP2 makes lines | bands over the draw buffer, through `MemBlock::update`; the time walk reads end codes; VDP2 lines as jobs | 9 |
| 3DO | tap for ADR-0044; one beat at a time | nothing. A faster CEL engine must meet M6 | — |
| Jaguar | `play_burst` runs a blit in place | nothing. True-colour shading stays with #809 | — |

### 5.2 Nintendo 64: when lines are independent

| Carried value | Rule |
| --- | --- |
| Level of detail | Dead: each pixel that uses it computes it again. |
| Combiner result | At the start of a line it is a constant. The wiki calls it garbage there, so the value is ours to define. |
| Memory colour and depth delta | From the previous pixel that was read. The first pixel of a line takes the last one of the line above, read before that line is drawn (**UNVERIFIED** on hardware). |
| Memory colour with "image read" off | Resolved before the batch if the blender uses it, else in order. |
| Write buffer | Matters on 8-bit colour images only. Those stay in order. |
| Noise | `f(RCP clock of the pixel)`, with a jump to any clock. The family thread solved the console captures of \[8]: the two shift registers it could recover stand at the same step count, and four captures lie exactly 1,787 steps apart. So the generator most likely runs freely from power-on, also between primitives (**derived**, not documented). The time walk of Q1 gives each line its start clock, and the job carries it as input. The family replaces its generator and updates [U-5140](../unknowns/U-5140-n64-rdp-noise.md). Which bits feed dither and alpha compare is unknown. |

The start clock is the machine's own tick, the same for every engine under one
profile. A profile with another schedule may show other noise; M2 already makes
that part of the profile and not of the engine.

A line that runs past the width of its image, colour and depth images that
overlap, and a texture load that reads a queued line settle or stay in order.

### 5.3 PlayStation: order that can be seen

Two primitives that blend must keep their order, and a band keeps it. A
primitive that samples its own target is drawn in order. If the family adds the
texture cache, its tags and contents are chip state. The time walk knows which
entries are stale. A primitive that hits an entry whose memory has changed since
the load is drawn in order, with the cached texels.

## 6. The GPU engine

### 6.1 How it is fed

- **G1. The job.** The engine gets the family's own frozen job, in the bytes of
  its capture format. It does not get ADR-0044 records: a `Dot` there is a
  *result*, so software would already have drawn it. It does not get a common
  triangle list either: five chips have five rules for edges, texels and
  blending, and equal bytes need all of them.
- **G2. One hook.** `top-bus::work` has the neutral carrier:

  ```rust
  /// A frozen job as bytes. Only the family's codec reads `parts`.
  pub struct RenderJob<'a> { pub source: SourceId, pub revision: u16, pub number: u64, pub parts: &'a [&'a [u8]] }
  ```

  In shadow mode the kernel observer hands it out, with the constant
  `Observer::RENDER_JOBS` as guard, in the way of ADR-0044 §2. It hands out the
  bytes that software wrote after the merge as well. `Play` has no such code. The
  observer copies what it wants to keep.
- **G3. Who translates.** A crate for each family, `top-render-<slug>`, in a new
  host layer `render`, above the core and outside `CORE_LAYER`.
  - *It may name* the chip crates of its own family (for the codec), `top-bus`
    (for `RenderJob`) and `top-gpu`.
  - *It never names* `top-core`, `top-systems`, a family, machine or `os` crate,
    `top-session`, `top-runtime`, a front-end, a device backend such as
    `top-gpu-metal`, or another `render` crate.
  - *Who may name it:* `top-runtime`, which picks the crate for the family that
    runs and joins it to a device, and the comparison tool of M4, which is a host
    tool. Nobody else. The session's family module sees job bytes and the traits
    of `top-bus` only, so the session, libretro, the command line and MCP stay
    free of any GPU code. A video backend gets finished pictures and never a job.
- **G4. The device.** `top-gpu` has the traits for buffers, compute kernels,
  submission and waiting, and no unsafe code. `top-gpu-metal` implements them
  first, on Apple systems, over `objc2-metal`, and joins the unsafe allowlist.
  Other backends follow as crates beside it.
- **G5. What the core never knows:** that a GPU exists, its name, its speed, its
  memory, whether a job ran there, or whether it failed.

### 6.2 How it computes

- **G6. Compute kernels in integers.** No fixed-function rasteriser, blender,
  depth test or sampler: their rules are not ours. No shader float reaches a
  guest byte, because Metal allows two roundings and flushed subnormals.
- **G7.** Kernels use unsigned arithmetic where a value can wrap, guard every
  division and shift, and fix the order of pixels where §3.2 would. Tiles take
  the place of bands.
- **G8.** For the Dreamcast, binary32 has to be computed in integer code in the
  shader. The Zeebo needs its integer fragment rule first. Both costs are
  unmeasured. The Nintendo 64 goes first: it is all integers, has a capture
  format, and has a public precedent.
- **G9.** While a kernel is still being compiled, software draws the job. That is
  allowed because the bytes are the same.

### 6.3 Stage 1: shadow

- **S1.** Software is the authority. The GPU draws the same jobs and its bytes are
  compared, all of them or a stated share. This stage ships alone.
- **S2. Above-native resolution lives here.** The same job, drawn at *n* samples
  for each dot into a surface outside the machine. It is informed presentation
  (ADR-0005 §8.1, ADR-0044 §5): off by default, refused under a claim. ADR-0044
  rule 13 applies unchanged: a dot is shown only if its native sample equals the
  code the display reads; otherwise the native dot is shown, enlarged.
- **S3.** A family with jobs does not extend the draw list. ADR-0044 stays for
  the 3DO, the Jaguar and any producer that has only dots. This answers #3175: no
  triangle record is added.
- **S4. Cost.** The software drawing is still paid, and the copy of the job too.
  Shadow mode saves nothing. It buys the enhanced picture and the evidence.
- **S5.** A difference in shadow mode never touches the machine. It drops the
  enhanced picture of that job and writes a report with the capture.

### 6.4 Stage 2: authority

> **Amended 2026-12-24 by [ADR-0071](0071-large-states.md) §6.** In A5 item 1 an
> anchor is a kept cut of the session's one rewind history, with its state hash
> and the host events that follow it, and not a slot of its own. In A6 anchors are
> paid from the history's budget, before visible rewind; 78 MiB is the upper bound
> for a Dreamcast. If the mirror and three anchors do not fit, the session does
> not offer the engine. The spacing, the count and the replay limit do not change.

The switch is a **host option**, off by default, for sessions that run `Play`. It
is not a machine option: it is in no identity, no state and no movie, and it is
off whenever A7 applies. The engine is handed in beside the executor.
At a settle point the core waits for the bytes of the jobs it needs and merges
them as in §3.2.

- **A1. Our gate** for a set of kernels: every capture of M4 on each of our
  devices, with no differing byte. A change of a kernel repeats it.
- **A2. The player's gate:** at session start, a self-test of fixed synthetic
  jobs, one for each kernel variant, against bytes stored with the test. It takes
  seconds at most. The result is remembered in a **host cache file**, keyed by
  device, driver version and kernel set. It is not a setting: it is not exported
  or synchronised, and deleting it only repeats the self-test.
- **A3. Sampling while playing.** Software also draws the first job of each kernel
  variant in the session and every 64th job after that, by job number, never by
  time. The core compares before it merges. The number 64 is provisional.
- **A4. A lost device or a time-out** is not a mismatch. The core still has the
  job, draws it in software and goes on. The bytes are the same.
- **A5. A mismatch** ends the use of the engine for the session, says so, and marks
  the device, driver and kernel set as failed, in the cache file of A2, until one
  of them changes. The
  sampled job itself is drawn right. Earlier jobs, which nobody checked, may be
  wrong, so the machine is repaired:
  1. An **anchor** is a slot (ADR-0003 §5) taken by the session at a cut, with its
     state hash and the host events that follow it.
  2. The session loads the oldest anchor it still has and replays the events in
     software, compares the hash at each later anchor, and reports the first one
     that differs.
  3. Play goes on from the end of the replay. The oldest anchor itself cannot be
     proven. The message says that a state saved earlier in this session with the
     GPU engine may be wrong.

  To find such a state later, the host writes which engine drew into the **slot
  metadata**: a host note in the slot file, beside the label and the thumbnail. It
  is outside the machine's state bytes and outside every hash and identity. A
  loader that does not know it ignores it, and none reads it to decide anything. So V3 holds: a state made with one engine loads with any other.
- **A6. What anchors cost.** Provisional: one every 600 fields, three kept. For a
  Dreamcast of about 26 MiB that is about 78 MiB and one copy each ten seconds.
  The replay is up to 30 seconds of play, at the speed of the software engine,
  which may be slower than real time. A session that cannot afford this does not
  offer the engine.
- **A7. Where software always draws:** while a movie is recorded or checked, in
  netplay, in a bench that compares two machines, and under every claim of
  ADR-0005 §10. **This is a rule and not only the first version.** Sampling makes
  an error unlikely to last. It does not prove that none happened. In these four
  cases the bytes are evidence for somebody else, or must equal another
  machine's. Only an ADR that replaces sampling by a full check may lift it. An
  ordinary bench with no comparison may use the engine.
- **A8. The claim includes the read-back.** Guest memory is true at every settle
  point, so a game that reads its frame buffer pays for the wait. No gain is
  promised before it is measured, first on unified memory. If the measurement
  shows no gain for a family, that family stays in shadow mode.

### 6.5 The picture, states, movies and rewind

- **V1.** The canonical field always comes from guest memory, through the family's
  video output and ADR-0063, in both stages. Digests, screenshots for evidence and
  aspect do not change.
- **V2.** The enhanced picture is an additional host picture. It goes out as a
  software frame first, as in ADR-0005 §8.3. When `top-gfx-metal` exists, it can go
  out as `VideoOut::Hardware` without a copy through the processor.
- **V3.** Whatever is on the GPU is a cache. A state, a movie, a rewind buffer and
  a hash never contain it. After a load or a rewind the cache is dropped and built
  again from guest memory. A savestate made with one engine loads with any other.

## 7. Steps

Each step is one or more small pull requests and leaves main green.

| # | Content | What it proves |
| --- | --- | --- |
| 1 | `top-hostfloat` with the soft fallback, the lint table, the vectors and the pinned digest | §2.4 on both hosts. If it fails, N2 falls and step 4 does not start |
| 2 | The canary and the refusal in the session, tested with an injected failure | F2 and F3 |
| 3 | `top-bus::work`: `Workers`, `Serial`, the shuffling test executor, `WithWorkers`, the `dyn` rows | nothing changes for any family, shown from the source (W2, 2026-12-24). The sizes are measured with step 6, and the copies of a family with jobs with step 8 |
| 4 | `Real` points at `H32` | the tests of `top-pvr2` pass; the ones that look at NaN payloads, if any, say so |
| 5 | Dreamcast tiles as jobs over a snapshot, at crate level | §3.5 without a machine. It is the easiest split, so it tests the trait |
| 5z | The integer fragment rule of the Zeebo, before #3876 | equal coverage before and after; the new values are numbered rules. Independent of steps 1 to 5 |
| 6 | The pool in `top-runtime`, the two candidates measured, the bench and run-ahead on it | P1 to P3, and what a batch costs. Also the release sizes owed by step 3: equal for every existing family (W2) |
| 7 | PlayStation: queue, settle points, bands. After `fix/psx-drawing-time` has merged, not beside it (§7.3) | §3.5 with a machine, a test for each settle point of Q3 |
| 8 | Nintendo 64: line rules, queue, bands | the same, and the captures of `top-rdp`. **Merge condition** of the first pull request with a job: symbol sizes that show two shipped copies of the family and not three (W2) |
| 9 | Saturn: VDP1 bands, VDP2 lines | the same |
| 10 | `RenderJob`, the observer hook and the comparison tool of M4, with two software engines | the tool finds a planted difference of one bit |
| 11 | Dreamcast: overlap (§3.3) | equal bytes with delays in the job and in the processor; the cost of the snapshot |
| 12 | First pull request: the lint learns the layer `render` with the rules of G3, before any crate of that layer exists. Then `top-gpu`, `top-gpu-metal`, `top-render-n64` in shadow mode | the lint refuses each forbidden edge of G3 in a fixture tree; A1 for one family, on an Apple device |
| 13 | Above-native resolution for the Nintendo 64 | ADR-0044 acceptance 1, 2 and 4 for this producer |
| 14 | Authority for one family, off by default. With step 9b of ADR-0071, the anchors, in its first pull request | A2 to A8, and a measurement with the read-back |

Steps 5z, 7, 8 and 9 do not depend on each other. Steps 7 to 9 need step 3. Steps
12 to 14 need step 10. Step 14 does not start before 12 has run for a stated time
without a difference; the guardian states it then.

### 7.1 Step 6: the plan and what came of it

*Plan of 2026-12-24, agreed by the guardian. The pool is written since
2026-12-25; the results are below the plan.*

1. **Files.** New in `top-runtime`: `render_pool.rs`, its tests, and an example
   for the measurement. Edited: `lib.rs`, `Cargo.toml` and the lint rows of the
   crate. The driver, the session trait, the family table and the bench do not
   change.
2. **Interface.** `render_pool() -> &'static dyn Workers`: one pool for the
   process, created at first use. Its width is the number of host threads less
   one, and at least 1.
   **Condition:** only launch code calls `render_pool()`. Sessions, machine
   crates and everything under `top-core` receive a `&'static dyn Workers` as a
   parameter. A lint row or a test pins this, so an application can pass another
   pool to a bench later.
3. **What a family writes.** Its session takes the executor when it is built and
   runs `WithWorkers { exec: Play, workers }`. Its launch file passes
   `render_pool()`. The command line, MCP and libretro pass `Serial` (P4).
4. **Bench and run-ahead.** Nothing more is handed over. Every seat and every
   hidden frame reaches the pool through its session (P2, P3).
5. **Determinism.** `run` returns when every job has ended, so the join is inside
   the call. The core sees no order, time or thread. The caller merges in band
   order (W4). Only `width` differs between hosts, and no byte follows it (W5).
6. **Candidates.** `std::thread::scope` for each batch, and `rayon` (P5). In both
   the caller takes jobs from the same list as the helpers (P1).
7. **The risk.** The end of a `rayon` scope also waits for helpers that have not
   started. If the workers are busy with another seat, this seat waits for them,
   against P1. The fourth test below decides whether `rayon` is allowed at all.
   The cost decides only between candidates that pass.
8. **Tests.**
   - every job runs once, with 1, 2 and 16 jobs
   - two callers use the pool at the same time
   - jobs with delays from a fixed seed give the bytes of `Serial`
   - a batch ends while the batch of another seat holds every worker
   - a panic reaches the caller after the other jobs have ended, and the pool
     still works
9. **Measurement.** The cost of an empty batch and the smallest job worth
   splitting (O4), for the candidates that pass, in a release build on a quiet
   machine.
10. **The owed sizes** (W2) are built in the same release slot: `top-run` and
    `top-bench` at 7db6b345d and at 46135a408, compared by section and by function
    symbol. Neither program calls the pool in step 6. The report starts with the
    families whose run functions are present in each binary.

**The pool is `rayon` with permits** (O4). A batch calls a helper only if a thread
of the pool is free, and holds a permit for it until the helper returns. A batch
that finds no free thread is drawn by its caller alone.

| Another seat holds every worker; this seat's batch ends after | 3 helpers | 7 helpers |
| --- | --- | --- |
| `std::thread::scope` | 9 us | 4 us |
| `rayon`, helpers called without looking | 140 ms, when the other seat lets go | 140 ms |
| `rayon` with permits | 4 us | 12 us |

Time of a whole batch in microseconds, half of the runs under it (one in ten under
it), 7 helpers. x86-64 with 12 threads, release build, 2026-12-25. The machine
was **not quiet**: other builds kept its load near 28.

| Jobs | One job | In place | `thread::scope` | `rayon` with permits |
| --- | --- | --- | --- | --- |
| 2 | nothing | 1 (1) | 61 (39) | 21 (16) |
| 8 | nothing | 2 (1) | 207 (147) | 27 (16) |
| 2 | 20 | 40 (40) | 60 (56) | 40 (36) |
| 4 | 20 | 82 (79) | 87 (75) | 55 (43) |
| 8 | 20 | 168 (161) | 211 (168) | 64 (50) |
| 2 | 100 | 210 (197) | 181 (140) | 129 (118) |
| 8 | 100 | 850 (798) | 391 (278) | 256 (217) |
| 8 | 1000 | 7972 (7915) | 1462 (1237) | 1420 (1097) |

A split pays from about 40 us of work in a batch: two jobs of 20 us only break
even, four gain. A batch of less is better drawn in place by the family. A quiet
machine and arm64 are not measured. `examples/render_pool.rs` of `top-runtime`
measures the columns "In place" and "`rayon` with permits" again. The program for
`thread::scope` and for the first table is not kept; the fourth test holds what
the first table shows.

**The sizes of step 3** (W2). Release builds of 7db6b345d and 46135a408 with fat
LTO, x86-64, symbols kept, 2026-12-25. These families have run functions in the
programs:

- `top-run`: Mega Drive, 32X, 32X CD, Neo Geo, Neo Geo CD, Game Boy, PC Engine,
  Atari 2600, 5200 and 7800, XEGS, Lynx, Jaguar.
- `top-bench`: Mega Drive, Game Boy, Game Boy Advance, NES, SNES, Neo Geo Pocket,
  PC Engine, Atari 5200 and 7800, XEGS, Lynx, Jaguar, 3DO.

The Master System family and PC-FX are in neither, so nothing is measured for
them.

| | `top-run` | `top-bench` |
| --- | --- | --- |
| Functions, before and after | 11,534 | 9,374 |
| Functions with another size or address | 0 | 0 |
| `.text`, before and after | 20,292,334 bytes | 12,304,442 bytes |
| `.rodata`, before and after | 4,585,772 bytes | 2,727,680 bytes |
| Bytes of `.text` that differ | 0 | 8 |

Every other section has the same size too. The 8 bytes are addresses of two debug
names that the linker stored in the other order. Beside them only the line numbers
of panics in `exec.rs` differ, by the 106 lines that step 3 added, and the build id
and mangled names.

**The shipped copies of the Dreamcast are not measured** (W2). No program contains
its session yet. The measurement needs a small example in `top-session` that
builds a `DcSession` and calls `run_frame` through `dyn CoreSession`. Build it at
the parent of 1de76fe88, where the session runs `Play`, and at 1de76fe88, where it
runs `WithWorkers<Play>` and `boot` takes `&Serial`:

```sh
CARGO_PROFILE_RELEASE_STRIP=none cargo build --locked --release -p top-session --example dc_size
nm -SC --size-sort target/release/examples/dc_size | grep top_machine_dc
```

The count of each run function must be the same in both. A function that exists for
`Play` and for `WithWorkers<Play>` in the second build is the third copy that W2
forbids. Once a program ships the session, that program is enough.

**The floating-point mode of a helper** (F2, F3). A helper checks it before it
takes jobs. If it is wrong, the helper takes none and the others draw the batch, so
nothing wrong is computed and nothing has to stop. The thread of the caller is
under `FloatMode` of the session.

### 7.2 Would jobs help the 3DO and the Jaguar?

*Note of 2026-12-25, from reading the source at 46f670139 and the measurements in
the issues. Nothing was built or measured for it.*

**No, not usefully.** Their drawing spends most of its time deciding *when* each
pixel happens, and that part has to stay on the thread of the machine. The best
case is about a tenth of a field for the 3DO, before any cost. For the Jaguar it is
less than that for the parts that are measured. Neither gets a step in this
document. The serial work already listed for each machine gives more.

| | 3DO | Jaguar |
| --- | --- | --- |
| Fits W1 to W3 and Q1 | The pixel arithmetic does. The walk that gives the time does not | A plain blit and one line of the Object Processor do. Blits that compare do not |
| Natural job | One CEL, or the lines of a picture at scan-out | One blitter command, or one Object Processor line |
| Best case, of a field in `Play` | CEL 10 to 19 M and scan-out 13 to 18 M, of 327 M host instructions: 7 to 11 % | Object Processor pixels 16 M and scan-out 11 M, of 322 M: 8 %. Blitter not measured |
| Lost to settles | Not measured. Every load and store of the ARM60 needs a range test | Not measured. The same for four masters, and each line must be ready for the next one |
| Savestate identity, `Exact` | No change | No change |

The best case assumes that helpers cost nothing and that no settle ever happens.

#### 3DO

**Where the time goes.** A field of a driving game in `Play` takes 327 M host
instructions: 89 M in the CEL engine, 83 M in the ARM60, 67 M in the DSPP, 43 M in
scan-out, the rest in other devices. In an earlier profile of the heaviest fields,
126.3 M went to the CEL engine:

| Part of the CEL engine | M | Can it leave the thread? |
| --- | --- | --- |
| Beat loop, bus grants, the step after each pixel | 42.8 | no, it is the time |
| Scan of the quad and its spans | 28.5 | no, a clipped or empty position costs time |
| Decoding and handling of the source samples | 23.6 | no, a transparent sample costs another time than a drawn one |
| Pixel processor (PIXC) | 14.1 | yes |
| Staging and commit of the pixel | 13.4 | in part, the address and the grant stay |

The rest, 3.9 M, is in smaller functions. So 11 to 22 % of the engine can move: 10 to 19 M of the 89 M.

**Why it does not split better.** Q1 can be met: no time depends on the *result* of
a pixel. Whether a pixel first reads the frame buffer follows from the source
sample and the registers, not from the frame buffer. But each beat holds the ARM60
and competes with the other DMA, and a burst ends after four beats. The walk
therefore has to visit every sample and position in order. It would then write a
list of pixels for the job, which costs about what the job saves.

A walk that charges a whole row at once would change this. It is also the
serial improvement already planned for that engine, and it needs no thread to pay.
If it charges each beat as today, it changes no byte. If it merges beats, it is a
new `Play` epoch, which this document does not propose.

**Unit and order.** The job would be one CEL, in list order. A band of rows does
not work in general: a CEL is a quad that may be turned or folded, so its source
rows are not rows of the picture and may cover each other. A CEL may take its source
or its colour table from the picture memory, and most blend with what is there
(Q3.5).

**What reads the picture memory back.** DRAM and VRAM are one address space for the
ARM60, the CEL engine, the SPORT copies, the display controller and the other DMA.
It holds the CEL list, sources, colour tables and frame buffers. The ARM60 runs
while a CEL is drawn, in turns of 64 ticks of the 25 MHz bus (`TURN_TICKS`). Each of
its loads and stores would need a test against the queue (Q3.1, Q3.2), and so would
each SPORT copy and each display line. **How often a program really reads the target back is
unverified.** A counter of reads inside the target of the current CEL would show it.
The ceiling is too low to make that counter urgent.

**Scan-out** fits better. `Play` already captures the pixels and the palette of a
line and draws it at its end, so a group of lines is a job with frozen input and
its own output. Two things limit it:

- The block version now in work is expected to remove 25 to 30 M of the 43 M. That
  leaves 13 to 18 M, about 5 % of a field.
- One line is then 0.05 to 0.08 M instructions. By estimate this is below the 40 us
  of §7.1, so several lines have to wait and go out together, in order, before the
  run call ends (Q3.6).

If the 3DO is still short after its serial work, this is the one piece to look at
again. It touches no guest memory and needs no range test.

#### Jaguar

**First, what a player sees today is `Exact`.** It is the default, and a field
takes 841 to 874 M host instructions. `Exact` draws in place with `Serial`, so jobs
give **nothing** there. `Play` exists, has to be chosen, and took 305 M a field on
an M4: 12.7 ms against 43.2 ms. Making it the default, once it is measured in the
application, is a product decision worth far more than any split.

**Where the time of `Play` goes.** One scene takes 322 M a field, by samples: about
5 % in the pixel loop of the Object Processor and 3 % in scan-out. About half of the
samples are not attributed. By estimate the largest cost is some 150,000 device
events a field, where the bus and both processors are stepped. That is time, not
pixels, and no helper can take it.

**Blitter.** `Play` runs a whole command at its launch and applies its writes
there. The unit would be one command.

- The time of a plain copy, fill or shade follows from its addresses. The time of a
  command with bit, colour or depth compare follows from the data: a masked pixel
  costs one clock and an unmasked one a memory transfer. Q1 sends those commands to
  drawing in place. They include text and depth-buffered polygons.
- The cost of a transfer depends on which DRAM row is open. The walk still has to
  visit every slot. What is left for a job is a merge and a store of at most eight
  bytes for each, the cheap part.
- Order: a command may read what the last one wrote, and all share one memory.

**Object Processor.** The unit would be one line. The list walk and the fetches
take bus time and may stop inside the line: at an interrupt object, or at the end
of the line's budget. It writes objects back to memory. These parts stay. Only the
plotting of fetched phrases could move, and the next line shows it. That is one
batch for each line, far below 40 us, and joining after every line forbids larger
ones.

**What reads the picture memory back.** The 68000, the GPU, the DSP, the blitter and
the Object Processor share DRAM, and there is no separate picture memory. Many
programs draw with the GPU itself, which reads and writes pixels as ordinary data.
Every access of every master would need the range test, in the loops where `Play` is
trying to spend less. The status bit and the interrupt at the end of a blit need no
settle, because time comes first (Q1). **How often a queued target is read is
unverified, and so is the blitter's share of a field.** The stage split of #2344
gives the share when somebody runs it on a quiet machine.

#### What it would cost, for both

- **Savestate identity: nothing**, if the rules hold. The queue and the executor are
  in no state (Q4). Pixels, times and registers are those of today, so no epoch and
  no schema row moves.
- **`Exact`: nothing.** It keeps `Serial` and draws at each beat (§3.2).
- Larger turns or merged beats would make larger batches and **would** change bytes.
  A trial with 256 instead of 64 clocks in a turn changed the picture or sound of
  five of six Jaguar scenes.
- In code: a queue, a range test for each master, and a test for each settle point,
  for each machine. A third compiled copy is avoided as in W2.

**What helps instead.** 3DO: charge CEL work by row, scan-out in blocks, then the
DSPP and the ARM60, which together are larger than the CEL engine. Jaguar: decide on
`Play` as the default, then fewer clocks stepped for the Object Processor and a
cheaper device event.

Sources: `crates/top-madam/src/cel.rs`, `crates/top-machine-tdo/src/machine/play.rs`,
`crates/top-tom/src/blitter/{schedule,play}.rs`, `crates/top-tom/src/op/play.rs`,
`crates/top-core/src/jag/play/`; ADR-0035; the notes of #422, #710, #2148 and #2344.

### 7.3 State on 2026-12-30

**Done and on main:** steps 1 to 6, and step 8 (#4553). The launch files of the
Dreamcast and the Nintendo 64 pass the pool, so these two draw on helpers.

The second test of §3.5 is `late_threads_give_every_field_of_a_run_in_place` in
`crates/top-runtime/src/render_pool/tests/parity.rs`. A Dreamcast draws a moving
scene on the real pool with late jobs, also in reverse order. Its pictures,
digests and state hashes are those of `Serial` after every field. This completes
the shared contract of #3134. Steps 7 and 9 stay with their families.

**Waiting:**

| Step | Waits for |
| --- | --- |
| 5z | the Zeebo to resume |
| 7 | the PlayStation to resume, paused on 2026-12-25. Then **after** the branch `fix/psx-drawing-time` has merged, not beside it. It changes how long drawing takes, which Q1 builds on. It is not reviewed, its tests were never run, and it owes a row in `schemas/psx.lock` |
| 9 | the Saturn to resume |
| 10 | a family with jobs that is in use, to give the tool two software engines |
| 11, and the sizes owed in §7.1 | the Dreamcast to resume, paused on 2026-12-25 |
| 12, 13 | step 10 |
| 14 | step 12 without a difference for the stated time; it brings step 9b of ADR-0071 |

Also owed: the times of §7.1 on a quiet machine and on arm64.

**To start again:** read §3.2 and §3.5, then `crates/top-pvr2` for a family with
jobs and `top_runtime::render_pool` for the pool. The first launch file to pass the
pool should be measured against `Serial`.

## Consequences

- The Dreamcast stops paying for soft floats with one changed file. Zeebo has to
  write its fragment rule again, now, while no state or digest depends on it.
- A new 3D family gets its threads from one trait and one list of settle points.
- **Savestate identity:** none. No engine, executor, queue or arithmetic path is in
  a state. The Nintendo 64 noise and line rules change its behaviour before its
  first state exists.
- **Determinism:** rests on N4, W3 to W5 and Q3. Each has a test that needs no
  luck with timing.
- **Speed:** unmeasured. A split adds a copy of each band for shared memories.
  Games that read their frame buffer often will settle often and gain little.
- **Limit.** A host with a wrong floating-point mode is refused, not repaired. A
  player may see that message because of a driver that we do not control.
- **Work.** A GPU engine is a second renderer for each family, with its own
  kernels for each backend. That is the price of equal bytes.

## Alternatives considered

| Alternative | Why not |
| --- | --- |
| Host floats anywhere in the core, with a review rule | Nobody can check a hundred files for one `mul_add`. |
| Soft floats in the core, and a faster approximate renderer for Play | Two pictures, and read-back would make them two machines. |
| A pool inside the core or the chip crate | The core would need `std`, locks and atomics, and each bench seat its own pool. |
| `Fn(usize)` jobs over shared memory | Writing from a shared closure needs locks, atomics or unsafe code. |
| Handing out rows of the PlayStation memory | Picture and textures share rows, so the borrow is refused, rightly. |
| Saving the queue in the state | It would be a second form of the same machine, with its own identity. |
| Settling only when a state is saved, not at every cut | Every reader at a cut would need write access to the machine. |
| ADR-0044 records as input of the exact GPU engine | They carry results. |
| One triangle list for all families | It would be the union of five chips, or wrong for four. |
| The GPU's own rasteriser and blender, with a tolerance | A tolerance on a depth buffer or a read-back changes what the game does next. |
| GPU for presentation only, for ever | Software would draw everything twice over and the GPU would save nothing. |
| A corpus run on the player's device before the first use | It needs media the player does not have and takes too long. |
| On a mismatch, go on in software without a replay | The errors that nobody sampled would stay in the machine. |

## Acceptance tests

1. The table of §2.4 passes on x86-64 and arm64, in debug and release, with the
   same digest.
2. The lint refuses, in a fixture tree, each of: `f32` in a chip crate, `mul_add`
   in `top-hostfloat`, a public `f64`, a user that is not listed.
3. An injected canary failure at entry stops the session before it runs. One at
   exit publishes nothing of that run.
4. For each family with jobs: §3.5, and one test for each settle point that fails
   when that settle point is removed.
5. A state saved after each run call of a frame that is being drawn loads and
   continues to the same hash, with any executor on either side.
6. Two bench seats that draw at the same time give the logs and hashes of the
   one-thread bench, also with a pool of no workers.
7. The comparison tool reports a planted one-bit difference with the right job,
   byte and pixel.
8. Shadow mode on and off give the same machine hashes.
9. With authority on, each of these gives the hash of a software run: a device
   lost in the middle of a batch, a wrong byte planted in a sampled job, and one
   planted in a job that is not sampled followed by one that is.
10. Recording a movie, joining netplay, comparing on the bench and entering a claim
    each switch to software before the next job.

## Unverified and open questions

| # | Question | Who settles it |
| --- | --- | --- |
| O1 | Do both hosts give equal bits for the whole table of §2.4? **Yes**, 2026-12-24: x86-64 and arm64 reach the digest `0x4caebe48bbed60b2` (#3964) | settled by step 1 |
| O2 | How much faster is the Dreamcast renderer over `H32`? | the Dreamcast family, in a measurement turn after step 4 |
| O3 | Does a driver, audio callback or libretro host really change the mode of our threads? | step 2, by the canary in use |
| O4 | `std::thread::scope` or `rayon`, and the smallest batch worth splitting? **`rayon` with permits**, from about 40 us of work (§7.1) | settled by step 6, on one loaded x86-64 host |
| O5 | Does a program rely on a write to texture memory during a Dreamcast render? | the Dreamcast family; it files the unknown |
| O6 | The value that the first pixel of a Nintendo 64 line sees, whether the noise runs on the RCP clock from power-on, and which of its bits feed dither and alpha compare | the Nintendo 64 family, U-5140 and a new unknown |
| O7 | Do transparent or masked pixels cost less time on a real PlayStation or Saturn? If so, Q1 sends those commands to in-order drawing, or the time walk needs their texels | U-4521 and U-4812 |
| O8 | The width of the Zeebo's integer interpolation, and its viewport limit | the Zeebo family, step 5z |
| O9 | Can a BREW title reach the pixels of a surface directly? Then Q3 needs that access too | the Zeebo family |
| O10 | One shader source for several backends, or one for each | the pull request of the second backend |
| O11 | Is authority faster than software threads, with the read-back? | step 14 |

## References

1. Rust 1.98.1, `library/core/src/primitive_docs.rs` (primitive type `f32`) and
   `library/core/src/num/f32.rs` (module `math`).
2. Rust RFC 3514, *Float semantics*,
   <https://rust-lang.github.io/rfcs/3514-float-semantics.html>.
3. LLVM 22.1.8 Language Reference, "Floating-Point Environment", "Behavior of
   Floating-Point NaN values" and "Floating-Point Semantics".
4. Apple, *Metal Shading Language Specification*, version 4.1, 2026-06-04, §2.1,
   §8.1, §8.2.
5. The answers of the family threads. Their own sources are in the headers of
   the crates of §1.1.
6. Themaister, *parallel-rdp*, README, read 2026-12-24,
   <https://github.com/Themaister/parallel-rdp>. Read for what is possible; no
   code was taken.
7. Libretro, *Reviving and rewriting paraLLEl-RDP*, "Synchronous vs Asynchronous
   RDP", <https://www.libretro.com/?p=48552>, read 2026-12-24.
8. Thar0, *RDP-Noise*, commit `e7f6c7f`,
   <https://github.com/Thar0/RDP-Noise>, as read and analysed by the
   Nintendo 64 thread; not read for this document.
