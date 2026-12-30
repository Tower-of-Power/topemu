# SSP1601 and SVP cartridge board

`Svp` takes separate, big-endian cartridge ROM and 2,048-byte IROM images.
The caller has already selected the SVP board. Reset reads the supplied IROM
vector at word address `$FFFC`. The DSP executes that image to install
interrupt handlers, check the cartridge header and start cartridge code.

The caller can explicitly select [HACK-0010](../../docs/hacks/HACK-0010-svp-cartridge-boot.md)
when no IROM is available. Reset then applies the documented bootstrap
result: it checks the cartridge header, installs the default interrupt stubs
and enters at the header's entry word, or spins at `$FC00` if a check fails.
Outside the few boot words the chip serves itself, `clock` reports a missing
IROM access before the effect. A caller in Play
can allow the external cartridge overlay through `clock_with_irom_overlay`.

The crate owns the two data RAM banks, IRAM, shared DRAM and control latches.
Record the supplied media identities and selected `Config` in the
composition's machine identity.

The DSP is instruction-stepped with resumable opcode, extension,
speculative fetch, program-data, operand and write phases. ADR-0004 leaves
the SVP's execution form to its chip specification. The SVP spec supplies
instruction forms and fetch sequences for this model. Its PM timing and
shared-bus arbitration still need measurement. The engine services one
nominal DSP edge per `clock` call. ROM program fetches take five DSP clocks
per slot and IRAM/IROM take one. External program and PM requests reach the
grant callback at the proposed effect edge. A denial retries on the next
DSP edge with the same address, direction and write data. The composition
can order those requests against CPU and VDP beats without blocking
unrelated internal DSP progress. It owns arbitration, refresh waits and
same-tick ordering.

### Execution form (ADR-0004 §7, §16 Q8)

ADR-0004 leaves the DSP's form to the SVP spec. The spec's pipeline
evidence (HT: opcode fetch, a discarded speculative fetch and a
program-data read, each charged to its own region) is per instruction
phase, not per bus micro-op, so the DSP is instruction-stepped with one
resumable phase per program-port or PM transfer. Every phase boundary is
a legal savestate point, and no phase repeats an effect after a denial.
The engine has no recursion.

`run(before, …)` services every edge below the bound in one call. It makes
the same requests on the same edges as repeated `clock` calls and leaves the
same state at the bound, so a composition can use either.
`run_equals_single_edges_at_every_bound` checks this.

When a reservation guarantees denial through a known tick, the composition
can use `run_reserved` and return the first available tick for each request.
On the hardware clock, this skips repeated denials of the same access up to
the exclusive bound. It checks the arbiter again on resume. Use `run` for
callbacks that must see every attempt. The `svp-reference` feature forces
both entry points through the single-edge model.

The DSP does not implement `top_bus::Master`. Its ROM and DRAM requests
go to the cartridge's own arbiter, never to the 68000 bus, so the grant
callback stands in for `Bus::cycle`. The composition adapts the
interface: `next_edge` is `now`, `clock(before, …)` is one edge of `run`
with an exclusive limit, `Event::Waiting` is `Stop::Blocked` and
`Event::Halted` is the only dormant state. `skip_to` for a halted DSP
(closed form, whole DSP edges) is still to do. The existing test
`random_programs_and_state_roundtrip_at_arbitrary_dsp_edges` checks
split invariance.

Call `host_peek` for inspection and `host_effect` once per completed CPU
beat. The response mask describes the driven read bits. Call `dma_source`
once per qualified VDP source word to sample and advance the delay latch.
VDP transfer length, source advancement and VRAM timing belong to the VDP
and the board composition. Interrupt inputs passed to `interrupt` are
already-qualified requests. Status input levels are supplied by the caller.

## Model choices

| Spec section | Baseline and open cases |
| --- | --- |
| Programmer's model and ISA | Advanced PC reads, circular stack edges, ST reads with IE masked, direct short pointers read zero, RPL applies to stores. Unknown instruction encodings, unsupported MOD and condition actions, and nonzero-RB short indirection report an unresolved opcode. U-0190 tracks the missing behavior. |
| Flags and conditions | ADD uses carry, SUB/CMP use borrow, and signed ADD/SUB/CMP update OV. Logical and MOD operations preserve L/OV. MAC clears L/OV. Protected ADD/SUB suppresses the accumulator update, with a saturation option. Condition 0 with F=1 is always taken (HF's tentative reading and F), with never/unresolved options. These are model choices under U-0191. |
| EXT and PM | Split ST pin selection, EXT1 read access with both pins clear, blind assignment, selectable PMC read permutation and wrap. PMC retains the other half on the mixed read/write sequences. Raster applies to DRAM writes and takes precedence over ordinary step. EXT5 gets a write-side descriptor. Raw EXT0 writes replace the status latch. U-0192 and U-0196 cover alternate interpretations and pin effects. |
| Host | Big-endian byte lane merge, either status byte read clears bit 0, zero commands set bit 1, cell windows are read aliases. The hole responses delegate to the main bus and unused control words drive no data. Halt uses exact-word `$000A` unless configured otherwise. U-0193 and U-0016 track the unresolved wiring and readback. |
| DMA and clock | Zero-initialized persistent delay for qualified ROM and linear DRAM source words, with selectable cell inclusion. The seven-tick DSP clock and five-clock ROM slot are the nominal PAL-derived model. U-0194 and U-0195 track arbitration, pipeline timing and DMA qualification. |
| Reset and IRQ | Warm reset retains RAM and most latches by default, clears pending IRQs and the halt latch, then reads the user image vector. IRQ entry takes one clock and chooses the lowest numbered pending request. The hardware's input qualification and `$A15008` behavior remain open (U-0196). |

See the [SVP specification](src/lib.rs) for evidence and
confidence levels. Synthetic tests include single-source timing and model
choices. They exercise each documented instruction form, architectural
and board state, every first opcode word, and snapshot replay.
`src/spec_rows.rs` (review R3h) adds one test per spec row. Tests named
`u0NNN_…` pin a model choice, and the matching unknown names the test.
