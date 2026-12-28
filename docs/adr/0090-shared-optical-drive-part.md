<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0090 — One shared optical drive part

- Status: Accepted, contingent on green draft checks and an independent
  cross-family review with zero blockers on the same commit
- Date: 2026-12-28
- Deciders: Architecture guardian under owner delegation
- Inputs: #3062, #3352, #3363, ADR-0003, ADR-0004 §11, ADR-0054 §4

## Context

A read has at least two deadlines. The pickup must arrive, then the sector
must pass under it. A controller can report completion between them. For
example, the CD-i board skips six edges on its existing 75 Hz grid and reads
on the seventh. Starting a new seven-period timer at the command would shift
its interrupt by as much as one sector. On HyperScan a command can cancel an
arrival on the same tick. A shared command scheduler would change one of them.

### Existing implementations

Paths below are relative to `crates/` at `ec563a414`. The table describes
code. Confidence in hardware timings is separate.

| Mechanism and source | Reusable behaviour | Policy that stays above the part |
| --- | --- | --- |
| CD-i, `top-machine-cdi/src/drive.rs:45`, `top-cdic/src/lib.rs:671`, `top-cdi/src/sector.rs:102` | Tray, delayed access, raw sector and Q | Reset-relative phase, lead-in replies, XA selection and audio map |
| PlayStation, `top-psx-cdc/src/drive.rs:385` | Motor, head, speed, distance | Header confirmation, retries, hover, seek preview and sound pipeline |
| Mega CD, `top-mcd/src/cdd.rs:616` | Head travel counted in reports, 1× | Nibble mailbox, report phase, CDC and fader |
| Neo Geo CD, `top-ngcd/src/profile.rs:10`, `top-core/src/ngcd/drive.rs:41,143` | Immediate seek, 1× or 2× data, 1× audio | Board selection, serial replies, decoder and protection evidence |
| Marty, `top-marty/src/cd/drive.rs:57,96` | Position, spin and sector spacing | Overlapping travel and spin, radius, rotation phase and command-specific settling |
| HyperScan, `top-hyperscan/src/cd.rs:32,146`, `top-spg290/src/cd.rs:114` | Lid abort, bounded seek, 1–8× | Servo registers, command priority, DMA, Q validity, IRQ and sample clock |
| Jaguar CD, `top-core/src/jag/drive.rs:2` | Acquisition, position, media change | Physical pregap availability, DSA, serial bits and FIFO |
| PC-FX, `top-core/src/pcfx/cd.rs:4,151` | 2× data, 1× audio | SCSI target, sense, mode pages, pitch and KING clock conversion |
| Dreamcast, `top-gdrom/src/drive.rs:331`, `top-machine-dc/src/schedule.rs:220` | Motion, spin and sector waits | Packet phases, drive status, idle timeout and bus pacing |

## Decision

1. **Composition.** A family or machine owns a `top-optical::Drive` beside
   its controller. Both are leaves with respect to other chips. The board
   translates commands into calls, schedules the next edge and routes each
   result to the controller. Neither chip imports the other. The new
   `no_std` chip uses `top-disc` for immutable media, lid operations and Q,
   and `top-state` for its scalar codec. The media library owns no clock.
2. **Time.** The board supplies elapsed integer ticks in a fixed grid. Choose
   a grid exactly divisible by all sector rates, or convert domain time with
   a saved board remainder. For example `top-time/src/lib.rs:529` gives
   225,792 and 112,896 drive edges at 1× and 2×. A step consumes at most
   the time to the next event. Subtract the returned count, handle the event
   and offer any surplus again. Zero-delay completions need a step even
   with zero budget. The board orders commands against a coincident edge.
3. **Motion.** Opening the lid cancels all work and homes the pickup. Only
   an open lid permits a swap. Closing does no work until commanded. Spin-up
   ends ready at frame zero. Seek replaces a pending seek or stream, retains
   the old position until arrival and ends ready. Read starts one period
   before its first delivery. Pause freezes that period and resume continues
   it. Stop and mechanical reset home the head, clear deadlines and retain
   the lid and selected disc. A controller reset need not reset the mechanism.
4. **Profiles.** Each board supplies its spin-up ticks, rates for single
   and high density, and a table of inclusive lower bounds on absolute
   frame distance with seek ticks. Start at zero, sort strictly, extend the
   last row indefinitely. Cite source and confidence for each board table.
   The controller selects 1× (including CD-DA playback), 2× or the area
   rate when starting a stream. No automatic changes based on track type.
   Re-evaluate the area for each frame. Stop at a density gap or lead-out
   with the last frame delivered once and the head resting there. Seek
   explicitly to another area. A fixed rate cannot express a radial curve.
5. **Handoff.** Addresses include the 150-frame bias. One successful
   arrival supplies the address, main-channel classification, all 2,352
   normalized bytes, 96 P–W symbols and their unmodified 12 Q bytes.
   Audio takes precedence over the data header. For data, the advisory
   classification uses sync, mode byte 15 and the XA subheader copies
   (`top-disc/src/mode2.rs:198`). A controller owns the final choice
   of XA form and subheader, correction, missing or invalid
   Q policy, synthesis outside program media, PCM pacing and any buffering.
   A host fault commits neither a step nor an output. Retry the same budget.
6. **State.** Reserve `ODRV` v1 as a typed `top_state::file::Schema`.
   Positional scalars are big-endian in field-ID order. File encoding uses
   the same fields with the standard Pod headers. The 21 positional bytes
   are lid open (1, bool), disc (2, presence byte and zero-based u8, absent
   padded with zero), phase (3, u8), position (4, u32), target (5, u32),
   remaining ticks (6, u64), speed (7, u8). Phase values 0–5 mean stopped,
   starting, ready, seeking, reading and paused. Speed values 0–2 mean
   single, double and area. Outside a seek the target equals position.
   Outside a stream speed is single. The board calls `Drive::validate`
   during `Stateful::validate_attachments` before committing any memory.
   Machine identity binds the ordered media and timing
   profile. Providers, fault text and sector buffers never enter this chunk.
   The board saves any already accepted sector and its own clock phase.
7. **Adoption.** Offer this part to new boards first (Saturn G9 and CD32).
   Dreamcast (`top-gdrom`) and Saturn (`top-cdblock`) adopt it in separate
   work. This change leaves both controllers untouched.
   No current machine registers this chunk. The first consumer registers
   its layout and updates identity under ADR-0003. An existing board moves
   only after comparing its old and new timelines at every visible edge,
   including split runs, simultaneous commands, media swaps and restores.
   Extend the model first if the table or phase rules cannot express them.

### Timing evidence for board profiles

These are candidate inputs in their original units, not universal defaults.
`d` is distance in frames. A table alone does not reproduce controller phase.

| Drive | Lower bound → seek duration | Spin-up and evidence |
| --- | --- | --- |
| CD-i | 0 → 6 sector edges | No separate delay in the count. Single-source, [U-4643](../unknowns/U-4643-cdi-cdic-seek-timing.md) |
| Mega CD | 2,250 × n → 12 + n reports for n ≥ 0 within the disc | Report latency only. Single-source, `top-mcd/src/cdd.rs:616,1662` |
| Neo Geo CD | 0 → 0 | Seek command only. Single-source, `top-core/src/ngcd/drive.rs:143` |
| HyperScan | 1,000 × n → 1 + n single-speed periods for n = 0…14 | 2 periods. Provisional project choice, `top-hyperscan/src/cd.rs:51,77,146` (Q5) |
| Dreamcast | 0 → 0, 1 → 100 ms | 1 s. Provisional project choice, `top-machine-dc/src/schedule.rs:240`. Official 4× low and 6–12× high range, [U-5261](../unknowns/U-5261-dc-gdrom-drive-timing.md) |

Keep the PlayStation distance and settle function and Marty's rotational
model intact. Neither reduces to these tables without loss. Jaguar's
provisional one-period acquisition and the PC-FX SCSI job timing likewise
remain with their current owners.

## Consequences

The part has constant scalar storage, one lookup per seek and one media
read per delivered frame. There is no polling per tick. No existing epoch,
layout, standalone identity or controller timeline changes. Boards must
schedule deadlines and retain their own post-delivery buffers.

## Alternatives considered

- Putting an active spindle in `top-disc` violates the library layer.
- Wiring a controller chip directly to a drive chip violates ADR-0004 §11.
- A single family-independent seek curve loses measured and provisional
  distinctions, including zero-distance seeks and rotation phase.

## Acceptance tests

`crates/top-optical/src/tests.rs` exercises lid interlocks, replacement,
spin and seek boundaries, split budgets, 1×/2× and area rates, raw data
and audio with Q, end of area, pause, abort, faults and both Pod codecs.
Compare restored events and bytes with uninterrupted runs. Reject malformed
states before mutation. Architecture lint checks the dependency direction.

## Unverified and open questions

**UNVERIFIED** on physical drives and in family compositions. Seek and
spin-up measurements remain open in [U-4540](../unknowns/U-4540-psx-cdrom-seek-time.md),
[U-4643](../unknowns/U-4643-cdi-cdic-seek-timing.md),
[U-4708](../unknowns/U-4708-marty-cd-seek-times.md) and
[U-5261](../unknowns/U-5261-dc-gdrom-drive-timing.md).
