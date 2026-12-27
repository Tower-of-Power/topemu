<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0076 — Execution profiles and when to suggest a lighter one

- Status: Accepted (see the [2026-12-27 amendment](#amendment-2026-12-27))
- Date: 2026-12-26
- Deciders: the owner, with acceptance delegated to the architecture guardian
- Inputs: [Vision](../VISION.md), [Fast paths](../process/FAST-PATHS.md),
  [ADR-0012](0012-32x-composition-amendments.md) and
  [ADR-0042 §2.4](0042-movie-container.md)
- Amends: the default and transition in Fast paths,
  [ADR-0064 §2.3](0064-family-declaration.md) (system declaration),
  [ADR-0026](0026-3do-family.md#opt-in-play-execution-profile) and
  [ADR-0035](0035-atari-jaguar-family.md#opt-in-play-execution-profile)
  (Opt-in Play execution profile), and
  [ADR-0059 §9](0059-nintendo-64-family.md#9-play-profile)
  (profile names, defaults and claim eligibility as set out below).

## Amendment 2026-12-27

The owner chose these English labels for Settings, suggestions and messages.
The names in the decision below remain the variants of both `ExecutionProfile`
and `DeclaredProfile`.

| Player label | Variant | Config and CLI key |
| --- | --- | --- |
| Accurate | `Exact` | `exact` |
| Balanced | `Play` | `play` |
| Fastest | `Fast` | `fast` |

Translate only the labels in `locales/<lang>/options.ftl`. The mapping in
`crates/top-ui/src/settings/execution.rs` preserves configuration, CLI and
wire keys, identity tags and saved states (§§2–3).

The older 32X CD, 3DO and Jaguar board enums call their approximate
schedule `Play`. Display that schedule as Fastest, including in slot and
board requirements. This leaves the generic preference `play` mapped to
Balanced and subject to the qualification and fallback rules in §§2 and 6.

The owner also approved publishing Fast independently of Play. The dated
notes in §§1 and 4–7 supersede the original prefix rule, its example and
the corresponding admission, suggestion and test requirements. The proof
required for Play and the default of Exact are unchanged.

## Context

The desktop resolves execution profiles separately for each family. At `5d041a182`,
`apps/top-app/src/launch/jag.rs` defaults to Exact and
`apps/top-app/src/launch/tdo.rs` to Play. Both consult game and global
options and give Play separate slots. A player who starts a 32X cartridge
on the serial board and falls behind might reasonably accept an offer to
switch to cooperative play. Restoring a snapshot after that switch would
hand the new scheduler the old one's unfinished bus transactions.

We need one rule for what the host may offer, what can change at a cut
and which recordings, states and claims survive. A host that misses a
deadline has learned something about its own speed. It has learned nothing
about the next event on the console.

## Decision

### 1. Declare the choices in order

Each family declares the supported profiles on its `SYSTEM` row in
`crates/top-families/src/family/<slug>.rs`. Extend ADR-0064 §2.3 in
`crates/top-families/src/lib.rs` with a local data enum
`DeclaredProfile { Exact, Play, Fast }` and a field on `SystemDecl`,
`pub execution_profiles: &'static [DeclaredProfile]`. Its `BASE` supplies
`&[Exact]`. A further system in `listed/` declares its own slice by the
same rule. This lets `sega.32x` and `sega.32xcd` qualify independently.

**Amendment 2026-12-27.** Declare an ordered, nonempty subset beginning
with Exact. The four valid lists are `[Exact]`, `[Exact, Play]`,
`[Exact, Fast]` and `[Exact, Play, Fast]`. Qualify each choice separately.
32X, 32X CD, 3DO, Jaguar and Jaguar CD may publish `[Exact, Fast]` for their
documented Approximate paths. This grants no qualification for Play.
Hardware restrictions can narrow the choices. Settings and suggestions
use the same resolved list, with no second availability table in the desktop.

<details>
<summary>Original prefix rule, superseded 2026-12-27</summary>

Only these three lists are valid.

| System | Declared choices | Settings |
| --- | --- | --- |
| Light, full speed on ordinary hardware in Exact | `&[Exact]` | No selector or suggestion |
| Medium | `&[Exact, Play]` | Two choices |
| Heavy | `&[Exact, Play, Fast]` | Three choices |

The targets for the third row include 32X, 32X CD, Saturn, Nintendo 64,
3DO, Jaguar, Dreamcast, Model 1 and CPS-3. Publish only the implemented,
qualified prefix. For a family with several boards, the runtime can shorten
that prefix for the selected hardware. Settings and suggestions read the
same result. No second list of families in the desktop.

</details>

`top-families` stays data-only with no workspace dependency.
`top-host-api` defines the session's `ExecutionProfile` and identity
report. `top-runtime` maps the declaration to the API
exhaustively and passes the resolved choice to the family's constructor.
The session reports what actually runs. The kernel's `Play` and `Inspect`
execution policies and its resource tables are separate from this choice.

### 2. What a profile promises

| Profile | Permitted fast paths | Promise |
| --- | --- | --- |
| Exact | None | Run the reference model. |
| Play | Proved and Accepted | No known difference observable by a game or player. |
| Fast | Proved, Accepted and Approximate | State every known difference in the module header and the profile help. |

Apply all eight [fast path rules](../process/FAST-PATHS.md#rules), including
to high-level emulation. Name the model and guard, provide an off switch
and compare both paths on the same inputs. Fall back to the model before
committing an effect outside the guard. Even Fast may never give the guest
a slower clock or less processor time than the console. No title selects a
result or a shortcut. A hint can only direct a guard check.

An Accepted path needs a recorded decision naming the reference emulator
and granularity. It owes a proof. A demonstrated observable difference
removes it from Play until fixed or qualified as Approximate in Fast.
For example, the interrupt delay of up to seven instructions in ADR-0059
§9 C is Approximate. Apply the same test to T and R, the 3DO service
intervals and Jaguar turns. The old name “Play” grants no exemption.
The family checks still apply. Passing them cannot change the default or
grant an integrity claim.

### 3. Bind behaviour once

Resolve the board before the first run. Record the **effective execution
profile** in machine identity. Use the same permanent tag for the
fingerprint, state slots, movie law and peer handshake. Bind the schedule
version and parameters and the version and content digest of every input
table or other data an Accepted or Approximate path can consult. Freeze
those inputs at launch. Absence is explicit. Check before running, even
if a guard has yet to fire. Taking a fallback leaves the identity intact.
Keep the existing epoch, schema, firmware, media, boot and configuration
checks of [ADR-0003](0003-state-model.md) and ADR-0042.

There is one way two choices can share an identity. If their **only**
difference is enabling Proved paths, both use the same underlying tag
(for example `exact` for Exact and a Proved-only Play). Report the selected
label separately for the player. Keep it and the switches out of binding
option rows and hashes. Require identical events, cuts, continuations,
state bytes and canonical audio and video with each switch on and off.
Demonstrate loads and movie replay both ways (§7) before sharing the tag.
Equal layouts or a few matching pictures do not suffice.

Keep published tags such as `jag-play` and `tdo-play` tied to their old
behaviour. Never reinterpret an old file as today's default. A changed
schedule takes a new identity and behaviour epoch, with append-only
layouts where needed. A legacy reader either reproduces the old identity
under its original restrictions or names the required build and refuses.
Do not silently migrate a saved Play preference to an approximation.

### 4. Admission

The table gives the most each **selected** profile allows where the family
implements the operation. Stricter family and service rules still apply.
“Match” requires the full identity of §3 plus the operation's usual evidence.

| Operation | Exact | Play | Fast |
| --- | --- | --- | --- |
| Save state, load or rewind outside a claim | Match on restore | Match on restore | Match on restore |
| Record a movie, replay with digest checks | Match | Match | Match |
| Private, unranked netplay | Match all peers | Match all peers | Match all peers |
| Softcore achievements | Eligible | Eligible | Eligible |
| Hardcore achievements | Eligible | Refuse | Refuse |
| Ranked netplay | Eligible | Refuse | Refuse |
| Verified movie replay | Eligible | Refuse | Refuse |

**Amendment 2026-12-27.** On 32X, 32X CD, 3DO, Jaguar and Jaguar CD,
require a live Exact session for Hardcore, Ranked, Verify, Movie (record
and playback), Netplay (including private games) and Debugger. These
restrictions take precedence over the general table and unchecked viewing
exception. A matching identity alone cannot admit Fast to these operations.

Check File, Slot and Positional restores before mutation. Keep incompatible
slots apart. Exchange identity and initial durable and state hashes before
peer input or rollback. Reject missing or mismatched evidence and name
the required profile or build. ADR-0042 §2.4's explicit, visibly unchecked
movie viewing remains outside claims, with no anchor comparison. It
confers no authority to load a foreign checkpoint.

`top-session` enforces [ADR-0005 §10](0005-presentation-enhancement-integrity.md#10-integrity)
at entry and dispatch. Require the live session to report Exact for all
three claims, in addition to checking `crates/top-host-api/src/entries.rs`.
Refuse a missing report. In `crates/top-runtime/src/movie/verify.rs`
check **both** the recorded law and each live seat before entering Verify.
The law must match exactly as in ADR-0042 §2.4, with tag `exact` and
sealed, untainted evidence. A recording made with Proved-only Play and
that law can therefore be verified **running Exact**. The identical law
on a live Play seat must fail. Verification attests to the replay.

Softcore follows [ADR-0022](0022-retroachievements.md) on confirmed play.
Never silently drop Hardcore to grant a switch.

During a claim, user saves carry no authority, user loads and rewind are
refused, and only the admitted driver can recover its own same-epoch slots.
Lock the choice during claims, movie recording or playback and netplay.
Require explicit exit first. No slowdown, settings edit or stale UI action
can end a claim or change the machine under a peer or recorder.

### 5. Cartridge 32X example

**Amendment 2026-12-27.** The cooperative board in the original example
below belongs in Fast while it approximates TAS/FRC arbitration and
autofill timing. Apply the same rule to the cooperative 32X CD board.
Strict video requires Exact on both systems. Settings and the slowdown
banner must disclose each system's documented differences before a switch.
For 3DO these include 64-tick device turns and averaged CEL wait slots.
For Jaguar and Jaguar CD they include bus contention approximated in
64-clock turns and inline blitter timing.

<details>
<summary>Original example, classification superseded 2026-12-27</summary>

| Choice | Board and paths |
| --- | --- |
| Exact | The serial two-island driver in `crates/top-core/src/x32/driver.rs`. The Mega Drive and SH pair meet at the model's bus edges. |
| Play | The unwired cooperative board in `crates/top-core/src/x32/cooperative.rs` is Accepted under ADR-0012's cartridge amendments (ares granularity, peer and MD checks at 10 and 50 SH clocks). Future SH-2 block decode, spin-wait advance to the first possible wake and line batching qualify as Proved only after differential tests. |
| Fast | Candidate Approximate paths include wider synchronisation windows that delay peer visibility, or simplified SDRAM contention that lets a transfer finish earlier. State the bounds before shipping. Fall back to model arbitration before a conflicting access outside the guard. |

Serial to cooperative requires a cold start. Changing the execution policy
cannot convert a live board. A Proved decoder on that same cooperative
board can switch at a cut. Wired SCI and strict hardware retain their
serial requirements. The example makes no timing decision for 32X CD.

</details>

Changing between serial and cooperative boards still requires a cold start.
Wired SCI and strict hardware still require the serial board.

### 6. Start in Exact and offer one step

**Exact is the default on every system.** This replaces “Play is the
default” in Fast paths, restores Exact on 3DO and removes the path to a
Play default in ADR-0059 §9. Using `crates/top-runtime/src/config.rs`,
resolve an explicit launch choice,
then `Config.game_options`, then `Config.options` for the system, then
Exact. Use the permanent system key for new options. Retain the existing
`jag_execution_profile` and `tdo_execution` as legacy inputs. Until a
family audit qualifies the same behaviour for Play, treat a legacy Play
value as unsupported. Preserve unsupported stored values, warn and use
Exact. Refuse an unsupported explicit launch request.

**Amendment 2026-12-27.** On `[Exact, Fast]`, keep a stored
`jag_execution_profile = play` or `tdo_execution = play` intact, warn the
player and run Exact. Never migrate that preference silently to Fast.

Only the interactive desktop samples speed. Use the host clock, field
cadence and audio underrun counter in `crates/top-runtime/src/driver.rs`
and focus, visibility and input mode from `apps/top-app`. No wall clock,
counter, prompt or decision enters `top-core`, a state or the input log.

1. Arm only at normal 1× play with a next choice and no mute. Exclude
   pause, fast-forward, slow motion, stepping, rewind, an open
   debugger, lost focus, a minimised window, headless or MCP control and
   every lock in §4. Discard partial samples on exclusion or a change of
   session, profile or cadence. Ignore the first five eligible seconds
   after launch or a switch.
2. Initially use seven consecutive one-second windows. A window is bad if
   more than 25% of completed fields cost more than their native budget
   (exclude intentional pacing waits), or active audio records at least
   one new underrun. A good window breaks the streak. Count deltas only,
   resetting the baseline on device changes. These are host tuning values.
3. Offer only the immediate successor in the resolved list. **Amendment
   2026-12-27.** The original transitions Exact → Play and Play → Fast
   still apply when adjacent. For `[Exact, Fast]` the immediate successor
   is Fast. Never skip an available Play. A non-modal banner explains
   the slowdown, the proposed saving and every stated Fast approximation
   when applicable. Never pause, steal focus or
   change a setting on timeout. Recheck session, eligibility and identity
   at dispatch. Dismiss stale offers.

The banner has three actions.

- **Switch to <next profile>**. For a Proved-only change with shared
  identity, switch at the next cut without a reset. Otherwise offer
  **Save battery & restart now** or **Apply on next launch**. Explain that
  only in-game saves survive a restart. Flush confirmed durable media
  under [ADR-0070](0070-save-media.md) and wait for success before cold
  boot. On flush failure stay in the current session and report the error.
  Never transfer a snapshot or rewind history. Remember the accepted
  choice for this game. Deferral writes only that preference and silences
  the offer for the session.
- **Not now**. Silence suggestions for the rest of this session.
- **Do not ask me again**. Persist the mute in `config.toml` by
  `SystemDecl::key`, across games. Settings can clear it independently
  of the selected profile.

### 7. Implementation and acceptance tests

Land each step separately. This record changes no executable behaviour.

1. **Declarations and identity.** Add the host API, declaration slices,
   runtime mapping and session gate. **Amendment 2026-12-27.** Replace the
   original rejection of gapped lists with acceptance of exactly the four
   lists in §1. Reject missing Exact, duplicates and reordering. Exercise
   every cell and the five systems' stricter rules in §4, including a
   changed data digest under an unchanged label and Verify on Exact and
   Play seats with the same `exact` law. Prove refusal leaves the session
   untouched.
2. **Config and Settings.** Test fresh and legacy files, game overrides,
   hidden single choices, separate 32X and 32X CD mutes, restart failure
   and next-launch selection. Audit old Play implementations before exposing
   them. Keep known approximations out of Play even during rollout.
3. **Detector and banner.** Inject host time, field costs and underruns.
   Test the threshold, an isolated stall, interrupted streaks, every
   exclusion, both mute lifetimes and a stale click after entry to Hardcore.
   Test the direct Exact → Fast offer, every disclosure in Settings and
   the banner, and suppression of the offer when an explanation is missing.
   Changing host timings alone must leave guest digests unchanged.
4. **First Fast implementation.** Publish the guard, fallback, measured
   gain and differences. Test both sides of each guard against the model.
   For each Proved switch, save at uneven cuts with work pending, load
   with the switch reversed and compare against uninterrupted execution.
   Record and replay in both directions, comparing every cut and output
   digest. Repeat with all Proved paths disabled and enabled together.
   Require these tests at the first use of any shared identity, even if
   it precedes Fast.

## Consequences

An ordinary host may initially fall behind. The player retains control of
the trade and can always return to Exact. Each distinct schedule costs
another set of slots and compatibility tests. Host speed alone cannot
choose a different guest result.

## Alternatives considered

Automatic switching could discard unsaved progress or split a peer session.
A universal three-way selector would advertise choices some machines lack.
Binding every optimisation toggle would strand states for changes proved
to have no effect.

## Unverified and open questions

**UNVERIFIED** — the new defaults, migration, detector thresholds, user
interface and Fast paths have not been built or measured as part of this
decision. The first Fast implementation must establish its own bounds
and speedup. No new hardware behaviour is assumed here.
