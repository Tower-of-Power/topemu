<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0013 — Debugger stops, replay and grant receipts at a cut (r2)

- Status: accepted (2026-12-01, revision 2), decided by the orchestrator under the owner's delegation after review by fable-5.2 (R1–R5, prior discussion comments). See the 2026-12-26 clarification in §3 on instruction edits.
- Date: 2026-12-01
- Deciders: orchestrator under owner delegation. Revision 2 records R1–R5 from the review of revision 1.
- Inputs: debugger stop and replay (reference 102), grant receipt at a cut (reference 138), project vision, serial driver (reference 221).

## Context

A homebrew author stops on a 68000 write and asks what the slave SH-2 could see. The answer must be the same if the MD island ran first, if the debugger was attached halfway through a raster line, or if the author saved at the stop and continued in another process. A callback can discover the write after a peer has already passed it. Only an **exclusive run target** is a point at which the whole machine may be inspected. [ADR-0002 §§3.5, 7–7.1][sched], [ADR-0003 §§3–4, 10][state], [ADR-0012, replacement for §8][islands].

On main at `4b33448`, `System<C>::run_until` already returns `RunOutcome<R>`, and `Inspect` already carries `stopping` and a resume set. Its stopping path allocates a slot at call entry, discovers, restores and runs again even on a miss. It extends an interior candidate's discovery bound by one tick, sorts stops by master rank and suppresses probes during replay. `System<Md>::run_with_sinks` lends spans and PCM for the call interval. These are implementation starting points. ADR-0004 assigns the load to the session, while ADR-0003 assigns it the slot and the output already drawn. [System and execution policy](../../crates/top-core/src/exec.rs), [MD sink entry](../../crates/top-core/src/md/machine.rs), [ADR-0004 §§8–9.1][cpu], [ADR-0003 §§4, 10][state].

## Decision

### 1. One owner for rollback storage, one call that returns a cut

**The session owns the reusable recovery storage. The core returns a canonical cut and replays only when the first pass cannot supply it.** The session owns the probe configuration, output and observer journals, and decides when a command can stop. It lends the slot and pass-local sinks for that command. The concrete composition alone knows which phases are due and whether discovery went past a cut. No callback can obtain the provisional machine. This replaces the assignment of the load to the session in ADR-0004 §9.1, step 3. ADR-0001, Decision 2, [ADR-0002 §7.1 rules 1–5][sched], [ADR-0003 §§4, 5.4][state], [ADR-0004 §§8–9][cpu].

**R3 (native results and recovery ownership)** — decided by the orchestrator under the owner's delegation.

Proposed Rust signatures for `System<C>`, shown as a trait so both entries and their bounds are explicit. The ordinary entry takes the same session-owned recovery slot used as the entry anchor by a stoppable call. The second slot is reusable workspace for the conditional one-instant check (§3). Keeping S intact until success allows an error in that check to roll back the entire call. `Observer` has only `event`, `apply`, `reserve` and `probe`, so the core cannot restore the observer's entry mark (§2) through it. Both entries therefore bound the observer by `Rewind`. The core takes a mark at S and another at T before the one-instant check, and rewinds with each slot load. A trace-only run needs it too, because a device fault restores S after records were delivered. [Observer trait](../../crates/top-bus/src/lib.rs).

```rust
pub trait Rewind {         // new, in top-core; `Silent` has `Mark = ()`
    type Mark;
    fn mark(&mut self) -> Self::Mark;
    fn rewind(&mut self, to: &Self::Mark);
}

pub trait RunAtCut<C: Composition> {
    fn run_until<X: Exec>(
        &mut self, exec: &mut X, target: Time, recovery: &mut Slot<C::Machine>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where X::Obs: Rewind;

    fn run_stoppable<O, R>(
        &mut self, exec: &mut Inspect<O>, target: Time,
        recovery: &mut Slot<C::Machine>, at_ceiling: &mut Slot<C::Machine>,
        video: &mut impl FrameSink, audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;
}

pub struct RuleMatch<R> {
    pub rule_id: u64,
    pub reason: R,
}
pub enum StopSite {
    Probe(ProbeEvent),
    BusGrant(Reservation),
    Application { resource: ResourceId, event: Apply },
    LineStart { raster: u8 },
    HandlerEntry { master: u8, pc: u32, accepted_at: Option<Time> },
    FieldEnd,
}
pub struct StopRequest<R> {
    pub site: StopSite,
    pub source: SourceId,  // top_bus::SourceId (master, device, stage, host), not av::SourceId
    pub at: Time,          // exact event edge, including its domain
    pub occurrence: u64,   // source-local ordinal at that edge
    pub rule_id: u64,
    pub reason: R,
    pub pending: bool,     // producing phase is still due at the returned cut
    pub activity: Option<MasterActivity>, // applied CPU activity at the strict successor (§3)
}
pub struct MasterActivity {
    pub access: Option<IssuedAccess>, // address, cycle kind, effect still pending
    pub address_registers: Vec<RegisterChange>, // register and values before and after the edge
    pub exception_vector: Option<u8>,
    pub interrupt_accepted: bool,
}
pub enum RunOutcome<R> {
    Reached(Time),
    Stopped { cut: Time, stops: Vec<StopRequest<R>> },
    DeviceStopped {
        cut: Time, errors: Vec<(SourceId, top_vdp::RenderError)>,
        stops: Vec<StopRequest<R>>,
    },
    InvalidTarget,
    InvalidPolicy,
    AuditError(AuditError),
    StateError(StateError),
}
```

The armed mux returns every matching rule for an occurrence. The core flattens those matches into the ordered stop list. Step commands supply session rule IDs too. A line transition is a timing reason. A blocking render error uses `DeviceStopped`: collect the device faults and **all** eligible rules tied at the earliest cut, including timing reasons. Earlier breakpoints still win over a later fault. Order simultaneous faults by configured source order. `PostedBusy` and `StepLimit` remain scheduler statistics.

The session creates the slots via `System::slot` for the live composition. Migrate ordinary callers and the sink adapter when changing the signature. Play and non-stopping Inspect save S in the lent recovery slot when a device stop or an execution error can require rollback. Both use a single ordinary pass on success. A device fault may require restoring S and running to the fault cut. Remove the per-call slot allocation in the ordinary entry. An armed call saves S once for both device and debugger recovery. Sinks receive only retained output. Validate target, policy and slot compatibility before dispatch. Passing an armed observer to the ordinary entry returns `InvalidPolicy`. For an empty target H=S return `Reached(S)`; a command with H>S can return a stop at S (§3).

Every successful outcome leaves `system.cut()` at its reported instant. Invalid requests change nothing. On an execution error discard staged publications, restore S and return the error. If recovery itself fails, invalidate the instance until validated reload or power-on. A File stores the canonical cut and machine identity. Validate compatibility before committing a load. Rule IDs, resume keys, writer history and the session's output prefix are separate from that image. A File load starts a new debug history unless the session restores matching metadata. [ADR-0002 §§3.6, 7.1, 10][sched], [ADR-0003 §§4–6, 10][state], [ADR-0006 §§1.2, 1.5–1.7][host].

### 2. Anchor each stoppable run at its entry cut

Let the accepted field start at F and this call start at S. Keep the session's output over **[F,S)** and its writer position immutable while this call runs. Save the machine at S. Stage spans (including each source raster and the select track), PCM by sample index, layer/tap data if enabled, and effects from S onward separately. Append **[S,T)** once from the retained pass, including when a provisional pass requires replay. This refines ADR-0003 §10 for forward debugging. Its frame-boundary anchor still regenerates the whole prefix when the session needs to reconstruct a field. [ADR-0003 §§4, 10][state], [ADR-0004 §9.1][cpu], [ADR-0005 §§2.1, 3–5.4, 7][av].

**A mid-line slot can regenerate future dots of the current line. It cannot regenerate dots already emitted.** For example, red pixels emitted before S can be absent from every palette entry at S. To join a split span, preserve its emitted codes, timestamps, raster number and period, including the write cursor inside that line. Never substitute a redraw from current VRAM. Apply the same rule to the audio batch crossing S. After a File load with no session prefix, mark the first field incomplete and omit its digest. At an ordinary attach, a session that already has the prefix keeps it. [ADR-0003 §§3, 10][state], [ADR-0005 §§2.1, 3.1, 4, 5.4, 6][av].

Discovery may become the retained pass only if it satisfies **all** of ADR-0002 §7.1 rule 3 and its staged output, counters and observer state are complete over [S,T). Otherwise load the anchor and run to exclusive T with stop answers ignored. Restore the observer's entry mark too. Deliver the retained probe, per-master, application and reservation streams once, including ordinary trace records on replay. A stop report can describe a pre-phase at T that has yet to enter any retained trace. Stage edge effects by `(time, source, ordinal)` until frame confirmation (§6), reassert levels from retained state and persist durable bytes on confirmation. Host events pending at S come from the slot. Accept new commands only between calls. [ADR-0002 §§3.6, 7.1, 10][sched], [ADR-0003 §§4, 10][state], [ADR-0005 §§5.1–5.4][av], [ADR-0006 §1.7][host], [ADR-0008 §6][look].

### 3. Which probes tie, and when they run

Define the candidate by the event's semantic time. Compare domain-tagged instants with the machine timebase. For MD and cartridge 32X the first reference tick strictly after e is e + 1 in the MD domain. Retain the event's own edge alongside the cut. For a future foreign-domain composition, use the strict reference successor of the exact instant for post-events. Adding one to a foreign edge or rounding it down can select a different cut. [ADR-0002 §§2.1–2.4, 7.1 rule 2][sched], [ADR-0004 §9.1][cpu], [ADR-0007 §§7.1, 10][amend].

| Probe | Requested cut | What the developer sees |
|---|---|---|
| `Insn`, `Before`, `AddressError` | Instruction edge, first request edge, or attempted request edge | The about-to-start instruction, unissued access, or faulting attempt. A retry or address error contributes no extra issued access. |
| `InsnEnd` | The next-phase edge carried by the last commit | The instruction and its synchronous exception entry have finished. The boundary's trace/interrupt decision is still due there. |
| `After`, `Accept` | First reference tick strictly after the effect or acceptance | A side-effecting read, write or acceptance occurred exactly once. Use the record's data/status. For reset distinguish the decision edge from the resume/free edge if these differ (§5). |

#### Clarification (2026-12-02) — shared 68000 retirement and fetch edge

Decided by the orchestrator under the owner's delegation. When the 68000's
final prefetch has effect = end = T, its result commits at T. The scalar
exclusive cut at T leaves that commit pending, so a retirement stop returns
the first representable cut containing it, T+1 in MD. The reported retirement
edge is still T. The next boundary decision and fetch start can share T.
If that fetch is already in flight at the returned cut, the retirement stop
carries its address and pending effect in `activity.access`.
The next instruction's own architectural results need not be: at T+1 a
following `MOVE.B -(A0),D1` or `ADDX -(A0),-(A1)` has already decremented
A0, and an interrupt accepted at that boundary has already changed SR,
with the register change or acceptance in `activity` in both cases (correction of 2026-12-03, Fable's
final review of prior discussion). Ordinary Play has the same state at T+1.

#### Clarification (2026-12-03) — every probe raised after its master's commit at T

Decided by the orchestrator under the owner's delegation, adopting the
recommendation of Fable's final review of prior discussion. The T+1 rule above is
not special to retirement stops. At a scalar cut T the same master's last
commit with effect = T is still pending, so a stop there shows a state no
instruction boundary has: after `CMP.W D0,D0` the Z flag is clear; after
`MOVE.L D0,-(SP)` the push is half written and SP unchanged; after a Z80
`LD ($1000),A` the byte is not in RAM; and the first step from such a stop
only retires the previous instruction. On MD this is the normal case,
because every 68000 bus cycle has effect = end.

1. **Cut.** Any probe of a master raised at edge T after that same
   master's commit at T (`Insn`, `Before`, `AddressError`, `InsnEnd`,
   `HandlerEntry`, and a PC breakpoint in particular) requests the first
   representable cut containing that commit: T+1 in MD, the strict
   reference successor in a foreign domain (§3). The reported event edge
   stays T. A probe of a master with no commit at T keeps the cut of the
   table in §3.
2. **What the master did at T.** `StopRequest::next_fetch` is replaced by
   a description of that master's activity at T, which is already applied
   at the returned cut: the fetch or access it issued (address, still
   pending or not), and any decrement, exception or interrupt acceptance
   it performed. A frontend shows the previous instruction completed and
   the next one started, and never infers either from `None`.
3. **Resume.** A probe moved to T+1 by rule 1 has a producing phase that
   already occurred, so it gets no one-use resume key (§3, rule 5); a
   continue from the stop does not see it again, and a later visit to the
   same PC is eligible as usual.
4. **Forward attachment.** Keep advance-announced boundaries and interrupt
   acceptance edges with the accepted execution prefix across Play, trace and
   armed calls. Match those receipts against the rules at the next command.
   In the reference 264 regression a step armed at 2185 sees retirement at 2226
   under either prefix. The receipts are not part of the state image: a
   slot or File load starts a new debug history (§1), so the first step
   after a load at a cut between a commit and its announced boundary
   reports the following retirement (cut 2395 in the same example).
   F4b runs forward from the live cut for every continue and step. The core
   alone loads private discovery slots. A user load or undo begins a new
   history, cancels the outstanding step and discards the field prefix.
   Breakpoint definitions survive. F4b has no rewind command and needs no
   cross-load receipts. A future rewind driver that promises the original
   debugger history must restore the matching receipts and prefix.
   The review of F4b accepted this and says what it leaves to F14
   (frontend plan 8.1, Q51).
   Implementation follow-up to prior discussion:
   reference 264.
   Both land before frontend step F4b (`DebugSession`) and before any
   debugger command is exposed to users or MCP. [ADR-0002 §§7–7.1][sched], [ADR-0007 §3 (commit at effect)][amend].

#### Clarification (2026-12-26) — editing the stopped instruction

The architecture owner approved the following rule for #2343. Keep the
cut, `pending`, the retained trace, issued cycles and committed effects.
A debugger RAM edit that changes the opcode at a stopped PC must take
effect on the first continue. Validate the CPU's queued bytes, decode and
any outstanding request before changing storage. If replacement would
require undoing an effect or changing an issued cycle, refuse the whole
edit with `Unavailable`. A cleared `pending` flag alone cannot decide
this. See [debug mutation §4.1.2](../debug-mutation.md#412-memory-pokes-that-alias-the-prefetch-window)
for the 68000, Z80 and V810. Timed bus events retain their usual semantics.

**Bound first for execution, inclusive at equality for discovery of ties.** For a nonempty armed command from S to H, find the least candidate T in [S,H]. Discovery must examine every eligible probe at T, even at H. It may inspect T on disposable state. Retained execution always checks the exclusive bound **before** announcing or executing a phase at T. In particular it cannot set `announced` or `before_probed` just to answer the debugger. Probes belong to real phases that would occur with the accepted inputs. Enumerating all masters whose saved PCs happen to match would also include a master reset or still blocked at T. [ADR-0002 §§3.2–3.6, 7.1][sched], [ADR-0004 §9.1][cpu], [ADR-0007 §§5, 7.1][amend], [ADR-0009 §§4.1, 8–9][start].

**R2 (conditional replay and instruction budget)** — decided by the orchestrator under the owner's delegation. The MD reference grid admits the following implementation.

1. Run **exclusive H** with a journal mark at S. Record streams, counters, effects and output in this first pass. Disable early effects and early starts while armed. Lower the exclusive ceiling to the earliest candidate seen, retain its matches, and drain work strictly before that ceiling. If an earlier candidate arrives, replace the later reasons. A commit can announce an `InsnEnd` for a future edge. Keep advance-announced events in journaled session history until their edge is eligible. A device fault participates in the same minimum.
2. **Retain or replay.** Let T be that minimum, or H on a miss. If the pass is clean at T under ADR-0002 §7.1 rule 3 and its journals are complete, **keep it**. In particular a miss at exclusive H needs no rerun of [S,H). Rule 3 is necessary here and not sufficient: a pass in which a core stored anything for a phase at T is provisional. On main the 68000 sets `announced` (a serialized scalar) at its `Insn` and `Before` sites before it rechecks the bound, so a pre-phase hit raised there forces the replay. An ordinary run to exclusive T leaves the loop before either site. [68000 engine](../../crates/top-m68000/src/engine.rs). Otherwise retain the candidate evidence privately, roll back machine and journals to S, and run once to exclusive T with stop answers ignored. This yields a canonical T with all earlier applications accounted for.
3. **Check equality.** The only missing ties can come from phases due **at T**. Check the scheduler frontiers, including device, host and island sources that can enable another phase at equality. Only if a source sits at T, save T in the ceiling slot, mark the journals, settle that single instant in normal sample/change/start order, collect eligible reasons for T, then restore T and discard all publications and state from that instant. Union and deduplicate the reasons. On the MD grid this check has exclusive bound T+1; the terminal sentinel has no phase or successor. At H this is the only extra execution on a miss. A source at H can turn the apparent miss into a stop at H. A blocking device can preclude phases that would require it to advance. Collect ties from all sources still eligible under the machine's ordering.
4. Group by event identity (source/master, probe kind, exact event edge, source-local occurrence at that edge). Sort at equal cut by configured master rank, then source-local semantic order, then stable breakpoint ID. Assign non-master timing and device sources fixed ranks after the masters, ordered by canonical source ID. Preserve the resource's actual application order separately for writer history. Callback arrival and hash-map iteration never assign occurrence IDs. Deduplicate repeated observation of one occurrence by one rule. Speculative records after T never escape. If a stop ties the field target, report it and finalize the completed field once.
5. Resume with one-use keys for reported rules whose producing phase is still pending at the cut. At the matching occurrence deliver the probe as resumed and suppress the already-reported rule once. Already committed post-events and retirements receive no waiver. A second rule, a later visit to the same PC, or another write on the same edge remains eligible. Scope keys to the cut and accepted history. Changing inputs, loading a file or replacing rules invalidates affected keys. Expire unused keys when the cut is left, even if a pending phase vanished. Stop predicates are pure functions of stable event data, configured rules and deterministic per-source/per-resource history, with replayable journal marks. A global count of callbacks from independent masters cannot choose a stop.

For example, A reached 90 when B reports `Insn(40)`. C also starts at 40, and an effect by D at 39 requests cut 40. Discard A's overrun, collect B, C and D regardless of dispatch order, restore and run to **40**, not 41. The effect is visible and both starts are pending. On continue, the starts execute once. At H=40 the same three reasons are visible. If a smaller candidate at 35 appears during the drain, only the reasons at 35 survive. [ADR-0002 §§7.1, 8][sched], [ADR-0004 §9.1][cpu].

### 4. Debugger commands and the cartridge 32X

**R4 (homebrew debugging and the MCP contract in §6)** — decided by the orchestrator under the owner's delegation.

| Command | Completion condition |
|---|---|
| Watch an address | Select the master's address space / access kind and byte lanes. A pre-access break matches first issue. A value watch matches the **applied** transfer, including private storage and DMA. Report initiator, logical address, resolved storage/offset and lanes, data, status, effect edge and originating instruction PC when applicable. Capture provenance at issue and join by master and transaction sequence across waits or abandonment. DMA has an engine/beat identity. A failed or ignored write is an attempted access, and cannot become the last writer of a byte. |
| “What wrote this byte?” | Search retained application records for the last write covering the resolved byte, using that resource's application order through the current cut. A second same-edge write may win. If recording began later, replay from an earlier available anchor and its accepted inputs with this storage filter on a private session, or return the history coverage limit. A current register peek cannot recover the writer's old PC. |
| Step one instruction | Select `M68000`, `Z80`, `MasterSh2` or `SlaveSh2`. Stop on that master's first eligible `InsnEnd` for the instruction in progress or next to execute. If it accepts an interrupt before starting that instruction, follow entry to the handler boundary as described below. The SH-2 branch and its delay-slot instruction each have their architectural retirement boundary. A bus retry, speculative fetch, micro-op, DMA beat or `steps=1` is never an instruction step. Other masters, DMACs and devices continue. A halt without retirement or a blocking device fault has its own reason. Use a finite emulated target and return reached-with-step-pending if the selected CPU sleeps indefinitely. A regular breakpoint can interrupt any step. |
| Step one frame | Run to the already fixed end of the current ADR-0005 field, or predict the next field target once if at its start. After an intervening breakpoint retain that target. Interlace, an unaligned field and a partial first field follow the normal frame contract. For Atari 2600, retain the running detector and step to its next boundary per [ADR-0020](0020-atari-2600-family.md#amendment-to-adr-0005-21). |
| Step one line | Finish the current MD VDP raster line, also on cartridge 32X. From its beginning advance one line. Observe the timing generator's next distinct line-start edge strictly after the command cut, before that edge's first dot. Use a line-start timing reason or an exactly known exclusive deadline, including blank lines and mode changes. A horizontal counter value or nominal ticks-per-line cannot stand in for the transition. Bound a pending step by the caller's emulated horizon and continue across a field cut if needed. |

For one-line stepping the device detects the transition while advancing under its normal schedule. The one-instant check may inspect the next line start on disposable state. The retained run ends before its first dot. [ADR-0002 §§3.5, 7.1][sched], [ADR-0005 §§2.1, 3.1][av].

The watch filter must reach the authority that applies the effect, even when it finishes while the CPU is blocked. Shadow provenance spans the transaction's lifetime. If attachment finds an already-issued cycle, report the known master/sequence and mark the PC unavailable unless earlier history supplied it. All this metadata belongs to the observer. Device timing and register reads use existing chip semantics. [ADR-0002 §§3.2, 4, 5.1, 7][sched], [ADR-0004 §§2, 6, 9][cpu], [ADR-0005 §§2.1, 3.1, 9][av], [ADR-0007 §§3–4, 7.1, 10][amend].

An interrupt `Accept` selects **interrupt entry** as the unit of this instruction step. Record its acceptance edge, finish the vector/stack sequence and stop at the pending first handler instruction (`HandlerEntry`, with handler PC). An ordinary breakpoint on `Accept` still requests its post-accept cut. The two edges can differ. Recognize an entry already in progress at S. If its acceptance predates the available history, mark the acceptance timestamp unavailable and still return the handler boundary. A higher-priority stop or horizon during entry preserves the pending step. A subsequent instruction step at handler entry executes its first instruction. On SH-2, the asynchronous sequence has no `InsnEnd`; instrument its handler boundary or match its first pending `Insn` after that acceptance. Check the exclusive bound before advancing the handler. [SH-2 execution and acceptance](../../crates/top-sh7604/src/master.rs), [ADR-0007 §7.1][amend].

**SH-2 access watches.** Add architectural `Before` at first issue and `After` when the logical access produces its data/status on both CPUs. The existing instruction, retirement and acceptance probes alone cannot report data accesses. Match the CPU's logical address (alias bits included), lanes and access kind. Expose the resolved target separately. At a cache hit report the bytes the CPU actually saw at the local completion edge, even if peer SDRAM now differs. A write-through gives one logical store, linked to its cache update and external writes. A cache-through access reports its own alias and uncached value. A purge reports the cache operation and its result, never a fictitious store to the backing RAM. On-chip register reads and writes report the register's own value, side effects and status once. **Bus watches are a separate rule kind** on physical grants/beats and applications, including fills, write-through and DMA. A cache hit contributes zero external beats. Link split transfers to the same logical occurrence. Writer history is per resolved storage byte, so a purge cannot displace an SDRAM writer. [SH7604 cache and aliases, official, H §§8.2–8.5](../../crates/top-sh7604/src/lib.rs), [SH-2 probe sites](../../crates/top-sh7604/src/master.rs).

**R5 (S32x receipt crossings and state)** — decided by the orchestrator under the owner's delegation.

`System<S32x>` uses **one cut, one anchor and one serial composition driver** for discovery and replay. M owns MD, X owns both SH CPUs and their two independently schedulable DMACs. Post outward requests by value. At equality settle due samples/changes and returns, reread both frontiers, collect eligible starts from both outboxes, then arbitrate. The same driver collects probe ties across M and X. Reporting order cannot choose a cartridge grant. Save the two owners, outstanding transfers, arbitration/occupancy and blocked retry tokens together.

The reference 221 endpoint saves a blocked sequence and receives a completed cycle at end. It cannot witness delivery at g+1. In 4d expose the blocked X slot's next eligible grant/retry frontier and its serializable CPU or DMAC continuation. At g the driver hands the winning slot a by-value grant view keyed by master and sequence and runs that slot to reissue its own cycle. The return installs open or closed timing, charge and sample progress. Expose a distinct keyed ready crossing and its due frontier for an open wait. Make the result available to the real master from effect, even when occupancy lasts through a later end (ADR-0007 §3). By g+1 (next phase p>g) a load or hash must see the actual post-start position, next edge and receipt matched to the driver's still-live record. Stage 4e exercises this through M and X with actual outward cycles. The integrated pair owns this gate. The reference 221 fixture checks ordering and end delivery. [ADR-0012][islands], 32X composition, landing sequence, [reference 221 driver](../../crates/top-core/src/x32/driver.rs).

### 5. Amendment to ADR-0002 §§3.5 and 7 — deliver the grant at the grant edge

**R1 (reference 138, canonical grant and ready state)** — decided by the orchestrator under the owner's delegation.

**ADR-0002 §§3.5, 5 and 7 (grant, unit and cut)**

> Schedule the blocked master at its winning grant edge g. After due abandonments and arbitration, run it against the winning record. Its ordinary reissued `Bus::cycle(&req)` (the request identifies master and sequence) returns the grant and the master installs its own continuation. Keep the same request, grant charge, next phase, known timing and in-cycle sample state. A retry of a still-Posted request spends zero units. The successful start spends **one unit at g** (`Granted` or inline `Done`). A later sample and a separate successful `finish` each spend their normal unit. Delivery neither spends another unit nor repeats the request probe. An arbiter or island port never writes into a chip core.
>
> At exclusive T=g arbitration and start are pending. Once g<T, every master has executed its phases before T, including the start at g. For g<T≤p, where p is the first subsequent phase, the core holds the receipt and its transaction record describes the outstanding bus obligation. If p=g there is no intervening cut. Stop, save, load and hash all use the same live image.

**ADR-0007 §5 / ADR-0004 §2.3 (receipt before reset decision and open wait)**

> A capture due before a still-Posted grant is decided before arbitration. A `granted(master, seq)` query may see true during in-run handoff while the winning master is re-entered. A live Granted record paired with its master awaiting the initial receipt at `Start` is invalid at a cut. Keep the existing reissue before a reset decision in an open wait. On target readiness, the composition resolves the record and occupancy at r, preserving any consumed sample. For a waiting master it records `open_ready = Some(r)` until the scheduled synchronization at max(master now, r). At intervening cuts the resolved record, ready marker and open-wait continuation together are canonical. At synchronization the master takes the timing via reissue. A ready update alone never applies the result or consumes an owed sample.

Plain MD already schedules a Posted master at its earliest grant edge and grants inside that master's `cycle`. It serializes `open_ready` as board field 24. This choice preserves every existing valid MD image, its schema and hash. MD cannot produce the undelivered initial grant. Reject that combination during load validation (check master, sequence, phase and abandonment), with no migration or hash masking. At the reviewed main revision `09e5b0b` MD has no released File encoding. Future File loads follow the same validation contract. R1 changes composition scheduling only. The existing `Master` interface, chip behaviour digests and `continuations.lock` suffice. [MD scheduler](../../crates/top-core/src/md/scheduler.rs), [MD board scalars](../../crates/top-core/src/md/board.rs), [ADR-0003 §§3, 5–8][state], [ADR-0007 §§5–6][amend].

**ADR-0012, replacement for §8 (serial crossings)**

> After collecting the eligible requests on both islands, re-enter the winning island at g to run the blocked master. Deliver later ready changes and results to that same identified continuation at their due frontiers. Preserve the initiator's occupancy across an open wait. Charge Play **one additional grant-edge island entry per granted outward cycle**, since every outward issue first returns Posted under ADR-0012. A wait that becomes ready also needs a ready crossing and a due synchronization. The existing end crossing serves a different phase. Count grant, ready and end entries separately in the 32X cost campaign.

Scheduling a granted record as a source at g reverses the hot-path cost choice in ADR-0007 r5 that left reference 138 open. For a timed grant at g=2, effect=8, end=10, a cut at 2 has the start pending. Cuts at 3 and 8 have the delivered continuation, occupied bus and unchanged target. At 9 the effect has applied once. Ending a host call at any of these cuts cannot defer delivery until 8. [ADR-0002 §§4.1–4.4, 7][sched], [ADR-0007 §§5–6 and r5 disposition][amend], [ADR-0012][islands].

**ADR-0002 §7.1 rule 2 (reset acceptance exception)**

> For reset `Accept`, record the decision edge A and use the first reference tick strictly after the returned free edge for the stop. This deliberately departs from rule 2's successor of the decision when an irrevocable occupancy extends beyond A. Keep the cancelled pin's origin separately. A cancelled prospective phase can lower the CPU's reported next edge while the global cut stays monotonic.

Hand trace in synthetic MD ticks: the first 68000 `RESET` pin requests and grants at 42, its prospective effect is 63. An external reset decided at A=49 cancels that unapplied pin. With no remaining occupancy, free=49, the pin origin is 42, its change never appears, and the debugger returns T=50. For an irrevocable bus cycle decided at A=35 with occupancy through 40, free=40 and T=41; the record still applies its scheduled effect once. Preserve the distinct abandonment rules for Posted, open, irrevocable and pin transactions. [ADR-0007 §§5, 7.3(b)][amend], reference 138 clarification.

### 6. Native MCP and the ADR-0006 Probe facet

`top-mcp`, the CLI and the GUI submit commands to the same `top-session` owner between core calls. The following are proposed native tools. Times carry a domain and edge. A finite exclusive horizon bounds emulated work. The session splits a long continue or step into bounded targets, polling for pause between chunks and retaining the original step/field target. The chunk length bounds replay distance and admission latency in emulated time. [ADR-0006 §§1.2–1.6][host].

| Tool and arguments | Outcome at the session |
|---|---|
| `set_rule(kind, source, selector, predicate)`, `clear_rule(id)` | An instruction selector identifies a CPU/PC. An architectural or bus selector identifies its address space or resource, range, access kind, lanes, pre/post phase and optional value/status filter. Return a stable session ID, or acknowledge removal of that ID. A new rule gets a fresh ID. Reject unknown IDs and unsupported selectors. |
| `continue(horizon)`, `step(unit, master?, horizon)` | Resume with §3 keys. Units are instruction (master required), MD line and field. Return reached, completed step, or a stop at the earliest eligible cut. At horizon with an unfinished step, return reached with step pending. A regular breakpoint or device fault can interrupt any command. |
| `pause()` | Acknowledge the first canonical cut at which the session admits the command. An already paused session returns its present cut. No host-time interrupt into a core. |
| `peek(space, address, length)`, `registers(master)` | Read a side-effect-free view at the returned cut. Report unavailable for an unmapped or destructive-only view. |
| `last_writer(storage, offset)` | Return the latest covering applied write before the cut with PC or DMA beat, source, lanes, value and time (§4). Give the covered interval and an explicit unknown-before-coverage result if earlier history cannot be reconstructed. |
| `write(space, address, lanes, value, at)` | Submit a timestamped host event. Return admitted or a queue/target error. A write stamped at the current cut is pending there and invalidates affected resume keys. |

The §1 native result supplies the cut, exact event times, source/occurrence/rule IDs, pending flags, ordered reasons and any device errors. The host resolves these to public IDs and includes step status and field progress. ADR-0006 §1.2 keeps the stopping arm `Stopped(StopReason)`. In this host payload, `DebugStop` is the facet projection of a §1 stop record, including its access or step details. `DeviceFault` carries a public source ID and a stable error code with the typed diagnostic fields.

```rust
pub struct StopReason {
    pub cut: Time,
    pub stops: Vec<DebugStop>,
    pub device_errors: Vec<DeviceFault>,
    pub step_pending: bool,
    pub field_target: Time,
    pub field_finalized: bool,
}
```

Project these values into host-owned wire types at the facet boundary, keeping `top-host-api` independent of chip crates. `run_frame` returns `FrameDone` on ordinary field completion. A tie at its target returns `Stopped` with that target and `field_finalized=true`; emit field metadata once and start the next field on continue. A mid-field stop keeps its existing field target. The command reply can show retained history through T immediately. A retained mid-field stop **does not confirm [F,T)**. Stage MCP edge notifications and durable writes until their field confirms under ADR-0006 §1.7, drop them on rollback, and reassert level effects from retained state. Field finalization and driver confirmation can occur at different times.

Discovery uses `CoreSession::probe()`; a hosted core without this facet reports unsupported. Check capability and integrity at the point of every attachment, rule change, debug continue, step, pause, poke or user load. Refusal leaves the cut and rules untouched. Read-only peeks and covered writer queries require a permitted read view; history reconstruction uses private recovery with no external effects. Stable libretro remains frame-granular. Sub-frame C clients require ADR-0006 §1.4's separately versioned stop/resume protocol. [ADR-0006 §§1.2–1.7, 2.6][host].

## Consequences and known risks

### Cost when off and when armed

In Play, compile out probe construction, provenance, predicate checks, tie collection and observer dispatch at their call sites. Session dispatch selects the armed entry once per run. Plain Play takes zero debugger anchors and allocates zero debugger journals. Count the ordinary recovery save separately. On the reviewed implementation each Play call's recovery setup costs about 32,600 retired instructions (16.7% at line-length calls on `full`). R3 removes per-call allocation. The remaining save cost must be measured. On S32x also count §5's unconditional grant crossings. The one-pass trace-only path serves the tracer, code/data log and linter; `device_can_stop()` alone must never trigger a debugger pass. Check Play's generated hot loops and keep the shipped Play and Inspect/Mux specializations. [ADR-0002 §10][sched], [ADR-0004 §§8–9, 12][cpu], [ADR-0011][perf], review measurements.

**Acceptance budget.** An armed miss on `full` with 896,040-tick calls must cost **≤ 2.2× Play** in retired user-mode instructions. Measure the complete retained path, including journaling, the conditional H check and publication. Use the same candidate binary and matched Play cuts for the denominator. The one-pass column below is Fable's estimate from a scratch fast path that omitted stream journaling; it is not a measurement of r2. Counts are billions of instructions per emulated second on full `System<Md>`. Review and measurement method.

*Clarification (2026-12-03), decided by the orchestrator under the owner's delegation.* The ratio moves with Play as well as with the armed path. On the merge of this ADR's part 1 (prior discussion, `4acfcf9`) the armed miss got cheaper (17.954 → 17.615 G per emulated second), while Play fell 8.3% (8.493 → 7.788 G) from optimizations that by construction apply only to an unobserved bus (2b, 3e). The ratio rose to 2.262×. The budget is therefore applied in two parts: (1) a PR that changes the armed path must not make it more expensive in absolute instructions on the same protocol, and must keep it ≤ 2.2× the Play it is measured with; (2) a Play-only optimization that cannot run on an observed bus does not fail the armed budget retroactively, but the gap it opens is recorded in [U-0325](../unknowns/U-0325-debugger-armed-cost.md) and must be closed, by making the armed path faster, before the debugger is exposed to users (frontend step F4b). At `4acfcf9` the gap is 0.062× Play, about 0.48 G per emulated second.

*Update (2026-12-03, review of prior discussion).* On `814b19e` the shipping `top-probe` PC rule costs 17.136 G per emulated second against 7.832 G for Play, **2.188×**, and the benchmark matcher 16.765 G, 2.141×. Both are cheaper in absolute instructions than before the PR (17.864 G and 17.601 G on `6643718`), so both parts of the budget hold and the gap recorded at `4acfcf9` is closed. The headroom is 0.012× Play. Play itself rose 0.56%: each retirement compares its edge with the call horizon so that a boundary receipt survives the call (§3, forward attachment). The measurement, the attribution of the saving and what remains open are in [U-0325](../unknowns/U-0325-debugger-armed-cost.md).

*Update (2026-12-03, review of prior discussion, frontend step F4b).* On `adeb392` the shipping rule costs 16.995 G against 7.831 G for Play, **2.170×**, and 17.122 G on its base. Both parts of the budget hold. The gain comes from the layout of a binary that now links the session's debugger, and not from the armed path, which gained one mask per instruction start; the dependable headroom is still the 0.012× of prior discussion. The hit protocol ran for the first time on the strict-successor path: 354 µs p50 and under 400 µs p99 for a hit 42,500 ticks into an 85,000-tick call, against 74 µs for Play to the same cut, with an activity report on every hit. Through the session a single instruction step takes 10 to 15 µs. [U-0325](../unknowns/U-0325-debugger-armed-cost.md) has the table.

| Workload / call length in MD ticks | Play | Trace only, baseline | Armed miss, baseline | One-pass estimate |
|---|---:|---:|---:|---:|
| 68000 loop / 85,000 | 3.919 G | 19.434 G (4.96×) | 22.754 G (5.81×) | 11.411 G (2.91×) |
| `full` / 896,040 | 9.180 G | 32.303 G (3.52×) | 36.670 G (3.99×) | 18.334 G (2.00×) |
| `full` / 3,420 | 10.712 G | unmeasured | 38.504 G (3.59×) | 19.782 G (1.85×) |

The r2 re-check measured one delivered pass on main at `3b67fad`: probes answered, streams and counters delivered to an ignoring consumer, lookahead off, no replay. It cost 18.605 G (2.03×) at 896,040-tick calls and 20.065 G (1.87×) at 3,420-tick calls. With output staged and lent once per field it cost 18.924 G against 9.574 G for Play (1.98×). The budget therefore leaves about 0.17× Play, 26 million instructions per field, for journal marks, the conditional H check and publication. r2 re-check on prior discussion.

Fable measured the code at `b3d3031` with release `md-bench`, fat LTO and one codegen unit. Pin to logical CPU 5 on the bench host. Use the counter window of `tools/md-profile.py count()`: warm up one emulated second, then count the main thread for one emulated second.

Reproduce the fixed-length run loop using the authored `full-machine.bin` and the synthetic `MOVEQ #1,D0` / `BRA.S` loop at 0x100. Hold the board, input, build and cut schedule fixed across Play, trace-only and armed runs. Use an ignoring stream consumer and a 68000 `Insn` predicate with an unreachable threshold for misses. Collect the median of nine warmed independent counts per mode for the r2 gate, record the workload identity and compare retained state/output to Play outside the measured interval. Additionally run a hit near +42,500 each loop call, with Play ending at the identical cut (review: 22.981 G against 3.982 G, 5.77×). Allocation/save/load was about 39,000 instructions per armed call on the baseline. Track the remaining work, including loss of SH-2 folding in observed runs, in [U-0325](../unknowns/U-0325-debugger-armed-cost.md). [Counter implementation](../../tools/md-profile.py), review measurements.

### Proof obligation and acceptance tests

For a fixed identity, initial cut and accepted host-event sequence, erasing read-only debugger commands must leave the **same canonical machine at every common cut and the same confirmed output through it**. This requires that (1) checks observe values only, (2) discovery finds the minimum and complete tie set because all frontiers and eligible sites through it were examined, (3) loading S restores every future-relevant scalar/record and byte, (4) exclusive rerun gives exactly the ordinary phases before T, (5) joining [F,S) to [S,T) preserves every publication exactly once. Induction on successive reported cuts then covers arbitrary stop/resume splits. Deterministic execution counters sensitive to split schedules compare only for matching manifests. [ADR-0002 §§5, 7–7.1, 10][sched], [ADR-0003 §§3–4, 7, 10, 13][state], [ADR-0005 §§5–6][av], [ADR-0006 §1.4, removing extension calls][host], [ADR-0009 §§8–9][start].

| Gate | Independent expectation and comparisons |
|---|---|
| Multi-master stop and resume | Hand-script the 39/40/90 example, two rules on one PC, and an earlier candidate discovered late. Test H below, at and above 40. Reverse legal dispatch and flip rank (compare each policy to its own oracle). Check exact ordered reasons, pre-state, one continue, and the next hit on a loop. Run for MD and M/X ties. A same-edge reset suppressing a start catches naïve PC enumeration. |
| Receipt cuts | Force a Posted winner to reissue at g and compare with the equivalent immediate grant. Cut at g, g+1, p and p+1. Compare decoded continuation fields, complete record, occupancy and canonical scalar/page hashes, then load into a fresh matching instance and continue. Include open grant, readying, consumed sample, Z80 M1 T2 reset, cancelled first 68000 pin and S32x wait with main held. A mutant delaying receipt delivery until p must fail **at g+1** even if final memory agrees. |
| Debug commands | Exercise each CPU's instruction step, synchronous fault, SH delay slot, Z80 BUSREQ mid-instruction, sleeping CPU with active DMA, and frame/line steps interrupted by a write watch. Include posted retries, read-to-clear, masked lanes and two writers of the same byte at one instant. Assert writer PC/engine and winning byte from the hand trace. |
| Split/replay differential | From the same boot/movie, run uninterrupted Play and an observed Fast reference, one-step Global Exact, Audit and armed Fast with fixed-seed irregular cuts. At each reported T also run the reference directly to T. Compare state hash and first differing scalar/page, per-master cycles, per-resource applications, reservations, and the complete tie report across armed schedules. Restore a same-instance slot. Independently load validated MD File bytes in a fresh process once that encoding exists. Continue past T to catch hidden double consumption. |
| Output and publication | Split **within** a span with different palette values before and after the cut, within PCM delivery, at an unaligned field boundary and across a queued host event. Compare timestamped pixels on all installed tracks, indexed stereo samples, ordered effect keys and confirmed durable bytes to the uninterrupted run. Compare completed field digests. Check incomplete mid-field File recovery separately. A duplicated MCP notification, replay-only trace gap, lost line prefix or provisional SRAM write fails even when the final state hash agrees. |
| Zero-length stop at S | At a canonical S, add a new rule matching the pending phase. Continue to H>S. Expect a stop at S, no executed phase, identical hash and empty output suffix. Continue again and execute that occurrence once. An explicit empty run to H=S still returns reached. |
| Write at T removes a pending start | Report a pre-start at T, then admit a write stamped T that changes the mapping or reset state and removes that start. Continue with the same rule. Expect no waived substitute occurrence. Revisit the original PC later and require a new hit. Compare with Play given the identical timestamped write. |
| Shipping Play with lookahead | Assert ADR-0008 lookahead is enabled on the unobserved Play reference and arm a workload with an eligible early effect. Verify path coverage separately from hot-loop timing. Armed execution disables lookahead. Compare the canonical hash and joined output at each common cut. |
| Conditional passes and ties | Count full passes and one-instant checks. A trace-only success takes one pass. An armed miss retains its first pass, checking one instant only when the frontier equals H. Make a line transition, two breakpoint IDs and a device fault tie at T. Require every eligible reason and the fault, with a matching exclusive state. Tie a stop to field end and check one finalization. |
| SH-2 watches and interrupt step | For each SH, compare cache-hit data after a peer write with a cache-through read, and check one architectural reason per selected access, plus independent bus events for fill and write-through. Purge and on-chip register accesses identify their actual target. For every CPU, inject an accepted IRQ before an instruction step: require handler PC, the first handler instruction's destination still holding its old value, and exactly one update on the next step. |

Use the reference 221 fixture for post/end ordering. Run g+1 receipt comparisons on the 4d integrated pair and the 4e M/X crossings, including a cut between ready publication and synchronization. Reject a malformed Granted/Start image and compare valid pre-r2 MD images after load and continue. The tests above are acceptance gates for implementation. [ADR-0002 §§7, 11][sched], [ADR-0003 §§10–13][state], [ADR-0004 §§11–13][cpu], [ADR-0005 §12][av], [ADR-0008 §10][look], [ADR-0009 §12][start], [ADR-0012, Consequences and acceptance][islands].

## Alternatives considered

- **Session drives a second public run on a provisional System.** This would expose a machine on which even peeking, hashing and saving are undefined. Lending a session slot keeps the entire restore inside the call that detected the stop. [ADR-0002 §7.1][sched], [ADR-0003 §4][state], [ADR-0004 §§8–9.1][cpu].
- **Always replay from the field boundary.** This naturally rebuilds a whole field, but each instruction step near its end replays the same prefix and needs every intervening host-event admission. The per-call slot plus retained prefix covers immediate stops. Field anchors still serve reverse history. [ADR-0003 §§10–11][state], [ADR-0005 §§2.1, 5.4][av].
- **First callback wins, or freeze the other island.** The selected reason and the state shown to the user would depend on dispatch order. Running the retained machine one tick past the bound to find ties would also execute the instruction under a breakpoint. [ADR-0002 §§3.5, 7.1–8][sched], [ADR-0012, replacement for §8][islands].
- **Allow either receipt image and ignore the difference in the hash.** State trees, portable encodings and a fresh instance would then disagree about which continuation to resume. Mandatory receipt delivery solves this at the grant, including for runs without a debugger. [ADR-0003 §§3, 5.1, 6.2, 7][state], [ADR-0007 §5 and revision 5 disposition][amend].

## Supersession

On acceptance the following amendments apply. Earlier ADRs keep their historical text. ADR process.

| Earlier contract | Change in r2 |
|---|---|
| [ADR-0002 §§3.5, 5, 7 and 7.1][sched] | §5 places the start and its one unit at grant. §3 closes the equality case at the exclusive bound. Reset acceptance uses the free-edge exception to §7.1 rule 2. |
| [ADR-0003 §10][state] and [ADR-0004 §9.1][cpu] | §§1–3 lend the session's slot to the core, retain the available field prefix, keep a clean first pass and replay a provisional pass inside the call. |
| [ADR-0007 §5 and r5 disposition of reference 138][amend], amending [ADR-0004 §2.3][cpu] | §5 replaces optional late delivery at Start with a required grant-edge reissue. The granted query remains available within a run. Open-ready timing follows the serialized MD form. |
| [ADR-0012, replacement for §8][islands] | §§4–5 specify when the driver resumes the identified continuation: at grant, at a due ready synchronization and for its result. |
| [ADR-0006 §1.2][host] | §6 defines the stop payload at a completed field, preserving §1.4 extension erasure and §1.7 frame confirmation. |

[sched]: 0002-timebase-and-scheduling.md
[state]: 0003-state-model.md
[cpu]: 0004-cpu-core-form.md
[av]: 0005-presentation-enhancement-integrity.md
[host]: 0006-frontend-core-contract-and-video-backends.md
[amend]: 0007-amendments-from-first-implementation.md
[look]: 0008-effect-lookahead.md
[start]: 0009-start-rule.md
[perf]: 0011-sh2-performance-baseline.md
[islands]: 0012-32x-composition-amendments.md

