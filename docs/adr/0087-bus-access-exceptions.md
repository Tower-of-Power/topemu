<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0087 — Bus accesses that end in a processor exception

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture Guardian under the owner's delegation, after
  independent cross-family review
- Inputs: [#3071](https://github.com/Tower-of-Power/topemu/issues/3071),
  [#3062](https://github.com/Tower-of-Power/topemu/issues/3062),
  [ADR-0002 §4](0002-timebase-and-scheduling.md),
  [ADR-0004 §3](0004-cpu-core-form.md),
  [ADR-0013 §§1–4](0013-debugger-stop-and-replay.md) and
  [ADR-0084 §§3–7](0084-physical-debug-evidence.md)

## Context

Consider an eight-byte store issued as two four-byte writes. The first
reaches a port. The second crosses a page boundary. Translation may fail
before the bus sees it, or a timer may expire after grant. Returning dummy
data loses the exception. Retrying the whole instruction in the bus writes
the port twice. Treating both failures as completed cycles invents bus
occupancy and a physical watchpoint in the first case.

These are constraints from the current implementations, not new hardware
claims. Paths and lines refer to `ec563a414`.

| Component | Existing boundary |
| --- | --- |
| Shared bus | `crates/top-bus/src/lib.rs:365–399` and `crates/top-bus/src/sync.rs:46–80` separate completed bus errors from suspension. |
| 68000 and SCC68070 | `crates/top-m68000/src/engine.rs:1423–1442,1617–1633` separates odd addresses, bus errors and interrupt acknowledge. `crates/top-machine-cdi/src/board.rs:1286–1293` distinguishes MMU refusal and bus timer through error data. |
| 68020 | `crates/top-m68020/src/bus.rs:59–78` retains bytes left across port widths. `crates/top-m68020/src/cpu/frames.rs:11–14` scopes restart support. |
| ARM | `crates/top-arm/src/armv3/bus.rs:304–317` distinguishes prefetch and data abort. `crates/top-arm/src/bus.rs:105–110` defaults to an infallible cycle. |
| PowerPC | `crates/top-ppc/src/bus.rs:4–24` accepts physical transfers up to eight bytes. `crates/top-ppc/src/exec.rs:600–641,697–718` separates translation from transfer error. |
| R3000 | `crates/top-r3000/src/cpu.rs:491–526` checks alignment and privilege before a load or store and maps a refused load separately. |
| SH-4 | `crates/top-sh7750/src/bus.rs:4–23,60–74` keeps a logical fault address and can split a wide write. `crates/top-sh7750/src/mmu.rs:373–386` distinguishes miss, multiple hit, protection and initial write. |

## Decision

1. **Report one terminal outcome per independently accepted unit.**
   `top_bus::fault::Outcome<T>` carries a successful value or a `Fault`.
   Use the original logical byte address of the attempted unit, before
   masking, alignment or translation. Supply fetch, data read or data write,
   a nonzero byte width and the required alignment independently. A four-byte
   access may require only even alignment. The CPU chooses alignment, fault
   priority, privilege, vector, syndrome and exception entry. Keep bus pins,
   lane masks, function codes and physical addresses with the actual request.
   Interrupt acknowledge, pin changes and host device stops have their own
   protocols. An error on acknowledge can select a spurious vector.

2. **Check before issue.** The CPU or translating port decides address
   validity, alignment, translation and access rights in architecture order.
   Pass the check result to `Attempt::preflight` and issue only on success
   (use `?` or `and_then`). A `Before` fault has no target call, bus request,
   token consumption, grant, effect or occupancy for that unit. Charge its
   supplied nominal CPU clocks once through the master's internal timing
   path, skipping a zero charge. Account for actual page-table walks and
   exception entry separately. Never manufacture a bus cycle for the fault.
   The translating port retains any finer syndrome (such as the offending
   domain and page-table level) alongside the attempt until the CPU takes
   or discards it. `CheckFault` alone cannot reconstruct those details.

3. **Decide acceptance before touching the target.** At the scheduled
   effect, the board selects a `Response` from decode, permissions and
   termination signals. Put every target mutation, including a FIFO pop,
   read-to-clear or lane write, inside the lazy `apply` callback. Only
   acceptance invokes it. Open bus supplies the board value and succeeds.
   Refusal supplies opaque status data and `CycleStatus::BusError`. Timer
   expiry and fault-controller latches can themselves have effects. The
   refused target has none. An unanswered wait stays open until a modelled
   termination, never a host deadline.

   Record the returned pair once with `Transaction::apply_effect` when using
   that protocol. Keep grant, samples, waits, effect, end and arbitration
   costs. Reissue a posted request unchanged and finish a grant by token.
   Neither suspension nor an open wait is a fault. At `Done` (including
   `finish` or the cycle in `SyncError::BusFault`) use `Attempt::retire`.
   The board classifies a bus error using retained facts as bus error,
   timeout or MMU refusal. Without finer evidence use bus error. Never
   re-decode mutable state or assign a global meaning to error data.
   Advance to the returned end and retire the token once even on refusal.
   No second charge, read latch, successful fetch or destination writeback
   follows from error data.

4. **Restart belongs to the processor.** A refused unit commits no bytes.
   Prior accepted units remain committed, including destructive reads.
   For an indivisible store, validate all lanes before committing any.
   For independent lanes split at changes of outcome.
   Never undo a device by writing old bytes back. Finish or release any
   read-modify-write ownership according to the board's fault protocol.

   The CPU decides whether to stop at the fault or issue later units,
   which registers can still change and when to enter the exception.
   Each later beat has its own outcome and timing. For example, ARM60
   `LDM` and `STM` complete the remaining beats after a data abort.
   `LDM` suppresses destination loads from the fault onward and restores
   the modified base when writeback applies before taking the abort
   (official, ARM60 §§3.4.3 and 4.8.7, cited in
   `crates/top-arm/src/armv3/mod.rs:375–381,434–442`, implemented in
   `crates/top-arm/src/armv3/execute.rs:480–505`).

   At the architectural commit boundary retain the faulting PC and pipeline
   or delay-slot context, logical access, syndrome, pending destination and
   base updates, buffered operands, completed byte or register mask and
   next phase as required by that CPU. Apply only the register updates
   defined through that phase. A speculative fetch can carry a deferred
   fault until consumption or be discarded. On exception return the CPU
   interprets its frame and chooses continuation, fresh execution or no
   restart. A continuation skips committed units. A genuine re-execution
   issues fresh requests and can repeat effects only as the ISA specifies.
   No implicit bus retry survives a terminal fault.

5. **Observe attempts separately from successful data.** An armed adapter
   projects a value-only `FaultEvent` with the originating PC when known
   and an ADR-0084 occurrence and byte position. For local checks and
   inline completion this can use `Result::inspect_err`. Keep the logical
   base and lane provenance of a split operation in the issuing observer.
   Match producer, access kind, logical bytes and cause. For a pre-issue
   fault the attempt edge is a pre-phase candidate
   like `ProbeEvent::AddressError`. There is no issued `Before`, physical
   cycle or `After`. For an issued refusal keep first-issue `Before` once.
   For a split-phase cycle the effect authority captures the refusal
   directly from the resolved timing and response, before later retirement.
   A status watch requests the first reference tick strictly after that
   effect. Join by master and sequence across waits. Never publish again at
   retirement or on a retry.

   A failure cannot satisfy a successful value watch, become a last writer
   or confer physical coverage. Split accepted evidence from failed lanes.
   An issued failed fragment carries bus-error status and nonphysical
   backing. Never credit execution for an aborted fetch. Use the existing
   armed multiplexer, assign ordinals before filtering and journal events
   and joins with the machine. Preserve all earliest ties, restore on
   rollback and publish the retained exclusive prefix once. Continue
   suppresses only that pending occurrence. Instruction step includes
   synchronous entry. Observation alone grants no stop authority, especially
   inside a batch (ADR-0084 §7).

## Consequences

The module adds no dependency, allocation, clock source, observer dispatch
or change to existing callers. Infallible paths keep their exact code and
layouts. Opt-in ports branch on their necessary checks and status. Build
fault details only on failure and guard debug work at the existing opt-in
site. No success-side journal, shadow copy or extra scheduler specialization
is required. There is no claim of a cost-free fallible ABI.

All values are transient. No schema, epoch, action, continuation or standalone
identity changes. If a later adapter can be saved between detection and
handling it must persist every future-relevant fact in its own versioned
state. Observer receipts never enter that state. Guest timing and restart
are independent of observation.

## Alternatives considered

- Adding fault variants to `CycleStatus` would change the wire contract and
  require a fictitious completed cycle for an unissued access.
- A sentinel value or a single abort bit loses cause, timing or valid data.
- A universal undo log cannot reverse a consumed port value. A universal
  instruction retry also loses late writeback and split-transfer progress.
- A host device error stops execution outside the guest exception mechanism.

## Acceptance tests

- In `crates/top-bus/src/fault.rs`, cover every check and refusal, logical
  address, intent, independent widths and alignments, opaque detail, timing,
  open bus, side-effect suppression and both stopping and continuing after
  a fault with a committed prefix.
- Each adopting port must test restart through a handler, cuts across waits
  and fault entry, and identical state and output with observation erased.
  Check a pre-issue watch, a late refusal, same-edge ties, split coverage,
  rollback and exactly-once continue against an uninterrupted trace.

## Unverified and open questions

**UNVERIFIED** — CPU and debugger migrations, family restart traces and
generated-code measurements are outside this shared contract. It does not
resolve [U-1462](../unknowns/U-1462-arm7-fault-behaviour.md) or
[U-4600](../unknowns/U-4600-cdi-scc68070-long-frame-internals.md).
