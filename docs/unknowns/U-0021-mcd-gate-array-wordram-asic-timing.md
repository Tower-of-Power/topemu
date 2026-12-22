---
system: mcd
component: "Gate array / Word RAM / ASIC"
question: "What are the gate-array (315-5548) register side effects, Word RAM arbitration timing (including access by the non-owner), graphics-ASIC cycle cost..."
impact: high
impact_note: "Mode 1 and ASIC homebrew hit exactly this"
---
# U-0021 — Mega CD gate-array internals: Word RAM arbitration, ASIC cycle cost, timers

- System: `mcd`
- Component: Gate array / Word RAM / ASIC
- Impact: **high** — Mode 1 and ASIC homebrew hit exactly this
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the gate-array (315-5548) register side effects, Word RAM arbitration timing (including access by the non-owner), graphics-ASIC cycle cost, and timer/IRQ timing?

## Why it matters

Word RAM handoff races already crash titles (Silpheed) and slow console rendering (stamp ownership probe). Mode 1 (cart+CD) homebrew, the project's priority workload, lives on this arbitration. The official manual documents registers, not cycle costs.

## What the references say

- **docs/research/docs-census.md, §12** — `partial`: official manual (register level only), SpritesMind t=3020 and t=908.
- **docs/research/known-bugs.md, rows CD-016 to CD-020 and CD-040** — Word RAM ownership fixes, ASIC halt on ownership loss with still-too-fast timing (`hw-measured` for CD-017), 1M/2M interleave dependence, Silpheed handoff race with an instruction-boundary deferral workaround (`single-source` except CD-017).
- **docs/research/reviews/stack-review-fable.md, §2.4** — 'What happens when a side touches Word RAM it does not own is a spec item' (`unknown`); resource table is state-dependent.
- **docs/research/test-rom-census.md, §6 gap 3** — no public suites for sub-CPU Word-RAM contention cycle-stealing, ASIC edge cases under load, or main/sub interrupt latency (`unknown`).
- **docs/adr/0002-timebase-and-scheduling.md §3.4 item 4 and §14** (added 2026-11-29) — Whether a bus latches its decode at the request, or follows a map bit that changes while the request waits, is the scheduler-shaped face of Word RAM ownership changing under a posted access. It is recorded here because the ADR names this entry as the home. No source states the latch-versus-follow rule (`unknown`). The cycle costs above are still the question this file was opened for.

## How it could be settled

Self-measuring dual-CPU ROM (E1.7): main and sub CPUs contend for Word RAM at swept phases in both 1M/2M modes, ASIC stamp operations timed against the gate-array timer, non-owner accesses probed for stall/corruption; results stored in backup RAM. Base the harness on the OrionNavattan Mode 1 template (test-rom-census §2.5).

## Current implementation choice

ADR interim for the decode-latch face only (`docs/adr/0002-timebase-and-scheduling.md` §4.3): a *Posted* request is redirected by a map change. A request already *Granted* keeps the target latched at grant. That split is a placeholder, not a Word RAM measurement.

Step 5b exposes the interleaved banks at grant. Its cartridge-boot profile
keeps the previous DMA source word across transfers (initial value selectable,
zero by default). A denied Main read returns zero in this profile. A Sub 2M
cycle retains its address, write strobes and grant until handoff. The gate
starts the access on the first available arbitration edge at or after release.
The holder samples DTACK on the first Sub edge strictly after that drive,
subject to the base bus duration. Strict execution reports this U-file on a
blocked read, release of a held cycle, an ambiguous pending mode transition,
a racing decode, a Word RAM DMA read or a PM=3 dot write. These are model
choices pending the captures above.

Step 5f schedules vector, map, art and packed destination beats using the
graphics spec's G8/G9 comparison budget (12 CD oscillator ticks per beat).
The gate keeps a granted beat through effect, withholds new ASIC beats while
Main owns 2M or during 1M mode, and rechecks access after handoff. The
existing holder wins over new requests and simultaneous new Sub and ASIC
selects use the composition rank. Refresh competes at select through the
5b profile. This is a deterministic comparison timetable. Strict mode
reports contention and live ownership or priority changes by this entry,
and refresh dispatch delays by U-0024. The CDC contention replay requires
the live 5c requester.

The same waiting state covers an idle 2M TVBA write before Main grants
Word RAM to Sub in non-strict execution. See [graphics G8 and G10](../../crates/top-core/src/mcd/graphics.rs).
To isolate the initial latch on hardware, start from PRG RAM while Main
holds 2M, sample GRON and V, change the vector in Word RAM on Main, then
assert DMNA and check the rendered dot and IRQ1 timing. Strict execution
still stops at the TVBA write.
