# Fast paths are derived from the model

We are accurate and playable at the same time ([why](../VISION.md)). The exact
model of the hardware comes first and stays the reference. A **fast path**
replaces part of that model with something cheaper:

- a formula in place of a counter stepped every cycle;
- a whole line drawn at once when nothing changed inside it;
- a wait loop advanced in one step to the event that ends it;
- a block of guest code translated ahead of time;
- a wider window between two processors that are not talking to each other;
- a firmware call or a chip command served natively (high-level emulation).

The older kind of high-level emulation was written instead of understanding the
hardware, and it breaks on software its author never saw. Ours is written after
the model, from the model, and is checked against it.

## Rules

1. **Model first.** A fast path exists only for a mechanism the exact model
   already implements. A shortcut that stands in for missing knowledge is a
   hack, and follows [the hack policy](HACKS.md).
2. **Derived.** The module header of a fast path names the model code it
   replaces and the condition under which both give the same result: its
   guard.
3. **Guarded.** When the guard does not hold, execution falls back to the
   model. A fast path never answers with a guess.
4. **Checked.** A test runs the fast path and the model on the same inputs and
   compares them. Every fast path can be switched off, so that any report can
   be reproduced on the model.
5. **Never keyed by title.** A profile or a cache of what was learned about a
   game may say where a fast path is allowed. It may not supply a result. A
   missing or wrong profile costs speed and nothing else.
6. **Classed by what it promises.**
   - **Proved**: a test shows the same result as the model.
   - **Accepted**: no known difference that a game or a player can observe, at
     the granularity of a named reference emulator, adopted by a recorded
     decision. Each one is owed a proof, or the difference that makes it
     approximate.
   - **Approximate**: a difference exists and is stated.
7. **Never slower than the console.** No fast path gives the game a slower
   clock or less processor time than the hardware does.
8. **Deterministic.** Whatever can change a result is part of the machine's
   identity: the execution profile, and any data an accepted or approximate
   fast path reads. A proved fast path changes no result, so states and movies
   are valid with it on or off.

## Execution profiles

The classes map to what the player selects:

| Profile | Promise | Fast paths |
| --- | --- | --- |
| **Exact** | It is the model. A result is a claim about the hardware. | none |
| **Play** | No known difference that a game or a player can observe. | proved, accepted |
| **Fast** | The differences are stated. | proved, accepted, approximate |

Exact is the default. Each system declares which lighter profiles it offers.
[ADR-0076](../adr/0076-execution-profiles-and-downgrade.md) defines identity,
integrity claims and when the host may suggest a change.

## Launch audit (ADR-0076 §7.2)

The desktop starts in Exact (Accurate). The 32X cartridge, 32X CD, 3DO,
Jaguar and Jaguar CD also offer Fast (Fastest). Their selectors and
slowdown offers disclose the approximations below. Each can offer Fast
directly from Exact while Play (Balanced) remains unqualified.

An arcade board offers Play (Balanced) only when it has Proved paths, and
declares this in `BoardId::offers_balanced`. Its Play keeps the tag `exact`,
so states and movies are valid in both profiles and a running game can change
at the next cut. Five boards do. The paths of CPS-3 and of the Psikyo SH-2
board are those of the SH-2 (`crates/top-arcade-cps3/src/lib.rs` and
`crates/top-arcade-psikyo-sh2/src/lib.rs`, "Fast path"). On Sega System 32
whole turns of a waiting loop of the V60 or of the Z80 pass at once
(`crates/top-arcade-system32/src/play.rs`, guards 5 and 6). `Board::set_balanced`
turns that off, as in Exact. The other guards of that file hold in both
profiles. By guard 7 the V60 works ahead of the sound side in memory that only
it uses, and is taken back if the sound side interrupts that work. Its off
switch is the model, `Board::advance`. Atomiswave and NAOMI run the SH-4 in
cached blocks between two events of the board
(`crates/top-holly-board/src/board/blocks.rs`). The other arcade boards run
Exact alone and show no choice.

A proved path inside a chip can hold in every profile. The ports of the DSP16A
count down to their next event on every board that has the chip
(`crates/top-dsp16/src/lib.rs`, "Fast path"). Its off switch is the model,
`Dsp16::cycle_by_clock`.

The existing schedules keep their published tags and parameters. The
cartridge uses `32x-play`, the CD tower uses `32xcd-play`, 3DO uses
`tdo-play`, and both Jaguar boards use `jag-play`. The old name in a
fingerprint identifies a schedule. A stored `play` preference is preserved
with a warning and falls back to Exact. Only an explicit `fast` preference
selects these approximations. A change requires a cold boot with separate
slots. Strict video and wired SCI require the serial board.

| System | Evidence and remaining work before Play |
| --- | --- |
| 32X and 32X CD | Cooperative SH turns omit direct SDRAM waits, changing FRC readings and TAS winners (U-0599). One turn lasts up to 200 SH clocks, so two SHs that race for an SDRAM or frame buffer word can see each other that late. Turns end at the registers that both share and at each device event. The end of a run is part of the schedule: the same input gives the same result only with the same run ends. Every host runs to the end of the field; an armed debugger on a cartridge also ends a run on every line and at each stop. Measured against turns of 10 clocks (#5429): on one of three cartridges the game runs one field later from a scene change on; its sound shows that Accurate does too. The field of a later scene change there depends on the field of the button press with both lengths (1304 to 1310 with 10 clocks, 1307 to 1309 with 200 clocks, three presses each), so it came 5 fields later or 3 fields earlier. On a disc the pictures stay equal and the sound comes closer to Accurate (residual -31.7 dB instead of -26.9 dB over 150 fields). During autofill the cooperative path drops MD draw-page writes outside the filled range that serial accepts (#4611, U-0050 and U-0055). `crates/top-core/tests/support/x32_qualification.rs` compares the same inputs on cartridge and both CD boot modes. Resolve the differences and qualify each board independently. |
| Stretches of the SH-2 on the 32X and the 32X CD | **Proved** against the turn loop of the same schedule, so they change no result of the row above. Guard: a stretch starts only when no channel of the DMAC can run, no on-chip source above the interrupt mask can rise and no sampled level can be accepted, and it ends before the next device event, the turn of the other CPU and every access outside the cache, SDRAM and ROM. SLEEP repeats inside one only while no level is sampled. Tests: `crates/top-sh7604/src/play_tests.rs` and `crates/top-core/tests/support/x32_stretch.rs`. The board tests run a cartridge. The coverage of the 32X CD rests on the shared code and on a comparison with the schedule before these stretches: scenes A to D of one disc, 1,850 fields, with equal picture, sound and state in each (#5461). |
| Jaguar and Jaguar CD | `crates/top-core/src/jag/play/mod.rs` documents approximate ordering and inline timing at 64-clock turns. Establish the missing contention and mid-pass timing bounds. |
| 3DO | `crates/top-machine-tdo/src/machine/play.rs` uses 64-tick device turns and synthesizes CEL wait slots from averages (U-1023). Check DMA and CPU service against the model. |
| Nintendo 64 | ADR-0059 §9 C delays interrupts by up to seven instructions. This belongs in Fast. Qualify T and R independently before exposing them. |
| Mega CD | Nothing to choose: one profile, Accurate, with the tag `exact`. The desktop runs it on the line slices of `crates/top-core/src/mcd/play.rs`, a fast path that gives an equal picture, sound and stored state in the scenes listed below. The serial path runs in strict mode and while a debugger tool needs each step (breakpoint, step, trace, logs), and it is the reference of the tests. See below for the proof. |

Proof of the Mega CD line slices against the serial path, from the same start
state and inputs. Each row compares the picture of each field, the whole sound
and the stored state of every tenth field. All are equal.

| Disc, SHA-1 | Scene | Fields | Build |
| --- | --- | --- | --- |
| `fea85b63f06678b842d0872e63d6f9d5dbf1d593` | A level being played | 2 x 80 | `1c266cc74`, `27af89a91` |
| The same | Title with stamp jobs, Sub on Word RAM during a job | 60 | `27af89a91` |
| `8c7b09729fd6f91851c354d2cf121dd9c4445117` | Streamed video with PCM, Word RAM in 2M mode | 60 and 30 | `27af89a91` |
| `a8411fff814d9702931ff85c2339c41c34f2b455` | Play with CD audio and PCM, Word RAM in 1M mode | 90 | `27af89a91` |

On main `bfa8fb8819` the first disc also gave equal pictures in 509 fields of
boot and intro, and equal sound in the first 20 of them. Values that depend on
the schedule and that no device reads again are stored in one form
(`CdScalars::settle`). The test `slices_and_serial_steps_save_equal_states`
compares the states between lines. `slices_share_cd_memory_like_the_serial_path`
compares them while the Sub CPU, the stamp job and a CDC DMA use the same
memory, and goes on from Files written inside an access.

The slices let Sub run through the steps of a stamp job up to the earliest edge
at which the job can end. Each Sub cycle in Word RAM and each access of a stamp
register first brings the job up to date, so Sub sees the same steps. Build
`be68c2237` has this and gives the same results in the four scenes of the table.

The selector reuses these schedules unchanged. For new optimisations,
follow ADR-0076 §7.4 and compare the same inputs against the model.

## What is not a fast path

[The hack policy](HACKS.md#what-is-not-a-hack) already names two things that
look like one:

- **Replacement firmware** offered to a user who has no original image.
  Serving a firmware call natively is a fast path only when the real firmware
  runs on the model and stays the reference.
- **An optional enhancement**, which makes the machine differ from the hardware
  because the user asked for it: a faster coprocessor clock, a skipped idle
  loop that changes timing.

Both are machine-altering options and keep the rules they have there.
