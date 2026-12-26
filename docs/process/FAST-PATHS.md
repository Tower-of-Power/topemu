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

Play is the default. Fast is for computers that cannot hold full speed in Play.

## Where we are

- Exact and Play exist. The 32X and Mega CD Play profiles synchronise at the
  granularity of their reference emulators, which makes them accepted fast
  paths ([ADR-0012](../adr/0012-32x-composition-amendments.md) for the 32X).
- Fast is not built. Adding the third profile, and deciding what the integrity
  modes admit in each one, changes a shared contract and needs an
  [architecture decision record](../adr/README.md). Until it exists, a
  family's Play profile may carry an approximate fast path, with the difference
  stated in the profile's help text and in the module header.
- Fast paths written before this policy are brought under it when they are next
  touched: the header first, then the test.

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
