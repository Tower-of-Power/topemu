//! Atari Jaguar 64-bit main bus — Tom memory controller and arbiter.
//!
//! # Used in
//!
//! Retail Atari Jaguar (NTSC and PAL), with the same base bus when Jaguar CD
//! is attached. The board supplies fitted memory and peripheral selects
//! (official \[1] pp. 7–11, 120–122). The CD boot ROM and Butch
//! registers occupy subwindows of ROM1 (consensus \[3]\[4]).
//!
//! # Overview
//!
//! Tom arbitrates a byte-addressed, 24-bit address space with a 64-bit data
//! path. It selects DRAM, ROM or memory-mapped peripherals, steers byte lanes,
//! and adapts narrower devices and masters. The controller runs on Tom's
//! processor clock (XPCLK). Jerry supplies the 68000 clock at half the system
//! rate (official \[1] pp. 7–8, 29, 120–121, 126). All controller latencies
//! below are in system ticks. Virtual Jaguar's nominal NTSC and PAL system
//! rates are 26,590,906 Hz and 26,593,900 Hz (single-source \[3]).
//!
//! The Object Processor (OP), GPU, blitter, Jerry DSP and 68000 share the
//! controller for external accesses. A RISC access to its own local space
//! uses its local bus. An access by another master to that same space needs
//! a main-bus grant and the device's host interface (official \[1] pp. 29,
//! 36, 98, 124–125).
//!
//! # Register / port map
//!
//! Tom's memory-controller registers with ROMHI set (official \[1]
//! pp. 9–11, 16–17, 58–61, 75, 108–111).
//!
//! ```text
//! Address   Register       R/W   Fields relevant to the bus
//! F00000    MEMCON1        R/W   [0] ROMHI, [2:1] ROMWIDTH, [4:3] ROMSPEED
//!                                [6:5] DRAMSPEED, [7] FASTROM (test)
//!                                [12:11] IOSPEED, [14] CPU32
//! F00002    MEMCON2        R/W   [1:0] COLS0, [3:2] DWIDTH0
//!                                [5:4] COLS1, [7:6] DWIDTH1
//!                                [11:8] REFRATE, [12] BIGEND
//! F000E0    INT1           R/W   Read pending [4:0], write enables [4:0]
//!                                and clear pending [12:8]
//! F000E2    INT2            W    Any write resumes normal CPU bus priority
//! F02100    GPU_FLAGS      R/W   [15] DMAEN (external data accesses)
//! F02114    GPU_CTRL       R/W   [11] BUS_HOG (external instruction fetch)
//! F02238    Blit command    W    [29] BUSHI
//! F1A100    DSP_FLAGS      R/W   [15] DMAEN (external data accesses)
//! F1A114    DSP_CTRL       R/W   [11] BUS_HOG (external instruction fetch)
//! ```
//!
//! The controller's post-configuration decode is as follows. The ROM0
//! aperture includes Tom at offset `$100000` and Jerry at `$110000`
//! (official \[1] pp. 9–11, 122). The board resolves populated storage and
//! CD/cartridge subwindows within these apertures.
//!
//! ```text
//! Target       ROMHI = 1        ROMHI = 0        Controller bus width
//! DRAM0        000000–3FFFFF    C00000–FFFFFF    DWIDTH0
//! DRAM1        400000–7FFFFF    800000–BFFFFF    DWIDTH1
//! ROM1         800000–DFFFFF    200000–7FFFFF    ROMWIDTH (shared with ROM0)
//! ROM0         E00000–FFFFFF    000000–1FFFFF    ROMWIDTH for ROM, device width for I/O
//!   Tom        F00000–F0FFFF    100000–10FFFF    Mostly 16-bit, see notes 2–3
//!   Jerry      F10000–F1FFFF    110000–11FFFF    16-bit host interface on retail
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Reset and board decode.** On reset ROM0 and its ASIC subwindows
//!    repeat every 2 MiB throughout the 24-bit space. The MEMCON1 write
//!    selects the configured map at the write effect. ROMSPEED resets to
//!    zero. ROMHI, ROMWIDTH, CPU32 and BIGEND come from board straps. Other
//!    undefined fields have no guaranteed reset readback (official \[1]
//!    pp. 8–11, 120). Use the map above for controller selection. On the
//!    retail profile only the first 2 MiB of DRAM are populated. For the
//!    remaining DRAM aperture, follow Virtual Jaguar v3.16.0's 68000
//!    all-ones reads and discarded writes and its coprocessor read mirror
//!    of the first 2 MiB with discarded writes. MAME mirrors reads and
//!    writes for both. Virtual Jaguar's retail address handlers use fixed
//!    addresses for ROM0 and the ASICs. (Single-source for hole behavior
//!    \[3], divergence \[4], U-2815.)
//!
//! 2. **Phrase and lane selection.** A phrase is eight bytes at an
//!    eight-byte boundary. With BIGEND set, offsets 0 through 7 select
//!    D63–D56 through D7–D0, with byte enables 7 through 0. Clearing
//!    BIGEND reverses the address-to-lane order. Derive lanes from address
//!    and transfer size, and carry the mask through to the target. For
//!    example, in big endian a word at phrase base + 2 enables lanes 5
//!    and 4 (mask `$30`), with its high byte on lane 5. A partial write
//!    changes only the enabled bytes, without a separate bus read for a
//!    DRAM byte mask. A master's own read/modify/write sequence still
//!    consumes the reads and writes it requests. Tom's internal XSIZ
//!    values 0–3 mean 8, 1, 2 and 4 bytes, respectively. A 68000 instead
//!    drives its upper and lower strobes, and other external agents have
//!    a separate XSIZ encoding of 4, 1, 2 and 3 bytes. (Official \[1]
//!    pp. 7, 11, 29, 120–121, 124–125.)
//!
//! 3. **Target width and size.** ROMWIDTH and DWIDTH encodings 0–3
//!    select 8, 16, 32 and 64 bits. Decode each beat by its byte address
//!    and the target's width and accepted access sizes. For a narrow
//!    memory, Tom emits the necessary subtransfers at successive target
//!    addresses, assembles reads in lane order and strobes only selected
//!    bytes on writes. A full phrase takes one 64-bit DRAM beat or four
//!    16-bit ROM beats, while a word on 8-bit ROM takes two beats. The
//!    initiator completes after the final beat. For an initial model,
//!    keep the grant through the controller's expansion of a single
//!    request (U-2813). Jerry is a 16-bit external master on retail, so
//!    its external long needs two word handshakes (official \[1]
//!    pp. 7, 23, 69, 120, 124–125). Use the one-tick interword pause
//!    from Virtual Jaguar as an initial estimate (single-source \[3],
//!    U-2813).
//!
//!    Internal I/O generally uses 16-bit accesses, with 32-bit writes
//!    into designated windows. In particular, the GPU host window
//!    documents low-address-then-high-address pairs of 16-bit accesses
//!    and a 32-bit write-only port at +`$8000`. A 68000 word cycle can
//!    finish while its device-side halfword remains latched. Preserve the
//!    actual address, width and mask when routing to the target, including
//!    both halves of a 68000 long. Device-specific pairing and aliases
//!    belong to the port decode (official \[1] pp. 10, 29–31, 36).
//!    Virtual Jaguar also models CPU-side RAM pairing \[3] (U-2814).
//!
//! 4. **Dynamic priority.** Pick the highest currently eligible requester
//!    at a grant boundary. From highest to lowest (official \[1] p. 8):
//!
//!    ```text
//!    1  Higher-priority external daisy-chain master, if fitted
//!    2  DRAM refresh, when its batch is eligible (note 7)
//!    3  DSP DMA
//!    4  GPU DMA
//!    5  Blitter with BUSHI
//!    6  Object Processor
//!    7  DSP normal
//!    8  68000 with Tom interrupt boost
//!    9  GPU normal
//!    10 Blitter normal
//!    11 68000 normal
//!    ```
//!
//!    GPU/DSP DMAEN affects external operand transfers. Fetches retain
//!    their normal rank. BUSHI raises blitter requests above OP. Tom
//!    asserting the CPU interrupt raises CPU rank until a write to
//!    INT2 takes effect. The boost survives IACK, CPU interrupt masking
//!    and clearing INT1 pending bits. OP, DSP normal, elevated GPU,
//!    elevated blitter, DSP DMA and eligible refresh still beat the
//!    boosted CPU. A rank change while a request waits is reflected at
//!    the next grant boundary. Reserve the external rank for a
//!    board-supplied request/grant handshake on BR/BG/BGACK (U-2816)
//!    (official \[1] pp. 8, 16–17, 37, 58–59, 75, 108–109, 122).
//!    INT2 byte/word effect is also supported by Virtual Jaguar
//!    (single-source \[3], U-2810, U-2814).
//!
//! 5. **Grant, hold and release.** A request waits until visible on the
//!    arbiter's clock and eligible. Ownership can change between memory
//!    cycles even during a continuous request. An active memory cycle
//!    runs through its completion, including target waits. Re-arbitrate
//!    when it releases, retaining preempted requests. The blitter
//!    requests continuously for an operation, including its internal
//!    ticks, so an unboosted 68000 waits for the whole blit. Released
//!    software reprograms the blitter right after a launch without
//!    polling and depends on that wait. The OP may hold across
//!    fetch gaps or offer them to lower-ranked requesters with RELEASE.
//!    The RISC `BUS_HOG` control can retain a request in external fetch
//!    gaps. A higher-ranked eligible master can take over at a boundary
//!    in all these cases. No owner may use shared memory until granted.
//!    A 68000 TAS reserves the bus between its read and write halves.
//!    (Official \[1] pp. 18–19, 29, 61, 69, 111, 121–122. For CPU RMW
//!    see official \[2] §5.1.3 and project contract \[5]. U-2810,
//!    U-2813, U-2817.)
//!
//!    For deterministic scheduling, first commit the ending transfer and
//!    release any expired ownership, then apply request, IRQ and refresh
//!    changes visible at that boundary, then select the next grant by the
//!    rank table. Queue requests of the same rank for a master in issue
//!    order. A request visible after the boundary waits for a later one.
//!    This is the initial ordering policy pending pin-level confirmation
//!    (U-2810, ordering inferred from official \[1] pp. 29, 121–122,
//!    127–128 and project edge rules \[5]). Autonomous device samples and
//!    transport publications that feed a tied host strobe follow ADR-0035's
//!    device phases before arbitration.
//!
//! 6. **DRAM and other target latencies.** In DRAM, two ticks per page-mode
//!    beat. A row change adds precharge and RAS-to-CAS overhead. Compute
//!    the byte span of a row from the bank's COLS (256, 512, 1024, 2048)
//!    and bytes per physical beat (1, 2, 4, 8). Track the currently open
//!    row at the DRAM controller across masters, using the decoded bank
//!    and physical row. A same-page access can hit after a handoff. A
//!    different row or a refresh requires a new row activation on the
//!    next affected DRAM access. The initial board model starts with
//!    closed rows, tracks one open row per bank and closes the affected
//!    bank on refresh, or both for a board-wide refresh. Use the same
//!    miss cost for the first access as for a changed row (U-2812).
//!    These controller timings are official \[1] pp. 7, 10–11, 21,
//!    120–121. Virtual Jaguar's tables agree \[3].
//!
//!    ```text
//!    DRAMSPEED        0   1   2   3
//!    Precharge        4   4   3   2
//!    RAS-to-CAS       3   3   2   1
//!    Hit              2   2   2   2
//!    Miss (total)     9   9   7   5
//!    Refresh          5   4   4   3    per refresh cycle
//!    ROMSPEED        10   8   6   5    per ROM beat (FASTROM forces 2)
//!    IOSPEED         18  10   4   6    per external peripheral beat
//!    ```
//!
//!    External I/O strobes are active for two ticks fewer than its total
//!    cycle. External WAIT can extend ROM and peripheral transfers when
//!    sampled before the final tick, with a resample each wait tick.
//!    DRAM has its own controller timing. The manual also describes one
//!    tick for the blitter's read-to-write turnaround. For uncovered
//!    owner changes the initial model adds no separate idle penalty
//!    beyond the next request's documented synchronization and decode.
//!    (Official \[1] pp. 10, 69, 121, 127–128, U-2810, U-2812, U-2813.)
//!
//! 7. **Refresh.** REFRATE zero disables generation. Otherwise accumulate
//!    one cycle due each `64 × (REFRATE + 1)` system ticks. Queue refresh
//!    service when eight cycles are due, or drain what is due when OP
//!    reaches STOP. Until either trigger the OP can continue. Charge each
//!    serviced cycle at the DRAMSPEED refresh rate, and invalidate the
//!    open row for the refreshed bank. The next access to that bank pays
//!    a miss even at the previous address. Apply the priority table at
//!    a safe boundary. For the initial model, start an eight-cycle batch
//!    at the next free boundary if the threshold is reached during a
//!    long OP run. Drain the requested batch at refresh priority and
//!    let an already active memory cycle finish first. Exact counter
//!    and grant edges remain open (official \[1] pp. 7–8, 10–11, 24,
//!    120, U-2811, U-2812).
//!
//! 8. **68000 adapter.** The 68000 emits byte or word cycles. For a byte,
//!    even addresses assert /UDS (D15–D8), odd addresses assert /LDS
//!    (D7–D0). A word uses both strobes. The core owns odd-address faults
//!    and sends each half of a long separately, with the instruction's
//!    ordering and separate sequence tokens. Another master may take the
//!    bus between ordinary halves. The exception is the explicit TAS
//!    reservation in note 5. Decode IACK before memory, using the IACK
//!    cycle kind and CPU function code 7. The retail level-2 IACK returns
//!    vector `$40` on D7–D0 with /DTACK (official \[1] pp. 121–122,
//!    135 and \[2] §5, level and vector consensus \[3]\[4], project
//!    contract \[5]).
//!
//!    - **Post.** Keep the request's master, sequence, byte address, size,
//!      direction/kind, write data and function code. Publish once as
//!      `Access::Posted` while the bus is unavailable. Posting and retrying
//!      the same token produce no device effect or second transaction.
//!    - **Grant.** Select the posted cycle at a free boundary. Latch its
//!      decode and occupy the bus. Convert between the CPU and controller
//!      clocks against the board timebase. /AS is Tom's transfer request.
//!      The documented external ROM example has a synchronization state
//!      and a decode state before the programmed beats. Use those two
//!      stages for the initial CPU adapter. Publish `Access::Granted`
//!      with open timing when the acknowledge edge is still contingent
//!      on the target.
//!    - **Wait and sample.** Tom makes read data available with /DTACK
//!      when the target transfer is ready, and holds it until /AS releases.
//!      The CPU tests termination at the S4 falling edge and inserts
//!      whole CPU clocks until a valid test edge. It latches read data
//!      on the falling edge of S6 of the extended cycle. Count the
//!      four-CPU-clock minimum (eight system ticks) once and extend
//!      only as required by the handshake. Apply writes at the target's
//!      effect edge once, with the original lanes, even if the CPU
//!      result is still outstanding. Preserve the earlier /DTACK data
//!      for the CPU sample instead of rereading the target.
//!    - **Complete.** After the applicable sample and result, the CPU
//!      retires at the reported cycle end. Return the latched low-byte
//!      or low-word data and status once via `finish` (or inline
//!      `Done` where the scheduler allows it). Retiring the result
//!      leaves occupancy in force through the hold's end. In the ROM
//!      example, Tom samples /AS release before dropping /DTACK. Keep the
//!      CPU's wait and result edges ordered even if those pins span
//!      different controller edges. Reset abandons uncommitted CPU work
//!      under the existing bus contract.
//!
//!    The hardware handshake above is official \[1] pp. 121–122,
//!    127–128 and \[2] §§5.1–5.3. Exact target and clock-crossing
//!    alignment is U-2813. TopEmu's `CycleReq` and `Cycle` are sufficient
//!    for this adapter (project contract \[5]): CPU data are at most 16
//!    bits per cycle, and `strobes()` supplies the two 68000 byte
//!    lanes. Keep phrase payloads, the eight-lane mask, per-beat
//!    progression, refresh and grants in the Jaguar arbiter. The CPU
//!    record carries the CPU-facing result, while the arbiter tracks
//!    physical bus occupancy and the target effect. The CPU data latch
//!    is represented by the result, with `SampleAt` reserved for a
//!    separate asynchronous-input sample the core still owes. Preserve
//!    posted and in-flight cycles, remaining beats, latch data, holds,
//!    interrupt boost, page state and refresh phase across a scheduler stop.
//!
//! 9. **Virtual Jaguar experimental timing.** Use v3.16.0 with the
//!    clean-room stock behavior settings for baseline comparisons.
//!    `virtualjaguar_dram_timing=measured`, off by default and introduced
//!    in v3.15.0, fits one NTSC probe console. It distinguishes 68000
//!    waiting by ROM speed and DRAM fetch/read/write, adds a penalty
//!    when the 68000's last 4 KiB row changes, and fits the cost of OP,
//!    GPU/DSP traffic and blitter activity. The fitted extra CPU DRAM
//!    waits are about 2.83 ticks for fetch/read, 4.92 for write and
//!    another 4.50 on a changed row. The fit is a comparison for
//!    aggregate pacing (single-source \[3], U-2818). v3.16.0 corrects
//!    inflated measured GPU access costs and serializes overlapping GPU
//!    bus transactions when optional pipeline timing is on \[3].
//!
//!    Virtual Jaguar charges OP/refresh and part of RISC contention by
//!    half-line, caps what the 68000 owes, and defers pooled stall debt
//!    during the boosted interrupt interval. The pool includes OP and
//!    refresh costs even though those outrank the boosted CPU in the
//!    manual. Its refresh budget lacks the eight-cycle/OP-STOP grant
//!    schedule. Its row history tracks the 68000's accesses only. The
//!    timings leave PAL, board variation, external-master grants,
//!    mixed-priority preemption, pin edges and wait-state placement
//!    uncalibrated. Use Atari's timing and priority rules above for these
//!    mechanisms (official \[1], divergence from single-source \[3],
//!    U-2810–U-2813, U-2816, U-2818).
//!
//! 10. **Contention fixtures.** Check grant, effect, sample, end and
//!     subsequent owner as separate observations (project contract \[5]).
//!     Use the documented ordering for expected results (official
//!     \[1]\[2]) and the stated initial policy for unresolved edges.
//!
//!     - Post a CPU request while the GPU or blitter has an active
//!       normal transfer. Assert Tom IRQ before, on and after a grant
//!       boundary. Complete the active transfer, grant the boosted CPU
//!       ahead of normal GPU/blitter, then write INT2 and confirm normal
//!       ordering. Repeat with refresh, OP, DSP normal and DMA pending.
//!     - Reach both OP STOP with fewer than eight refresh cycles due and
//!       the threshold of eight during a long OP run. Verify cost and
//!       first access after refresh, including REFRATE zero. A competing
//!       CPU waits while refresh is granted.
//!     - Alternate masters between one shared DRAM row and a different
//!       row in the same bank. For DRAMSPEED 3 expect a two-tick hit and
//!       a five-tick miss, including the first beat after refresh.
//!     - Seed a phrase, then write bytes on both 68000 lane parities and
//!       a word at phrase base + 2. Read back the full phrase from
//!       another master and check all unselected bytes. Repeat through
//!       8-bit ROM word assembly and a 16-bit port with a write side
//!       effect. Include a CPU long straddling a phrase boundary.
//!     - Queue OP, GPU and blitter together. With normal requests expect
//!       OP first, GPU next, blitter last. Repeat with BUSHI and a
//!       GPU data request at DMA priority, and exercise an OP release
//!       gap. Sweep request timing either side of the final memory beat.
//!
//! # Known unknowns
//!
//! - U-2810 — Internal grant and release edges and IRQ/INT2 ties. Sweep
//!   request and interrupt phase against XPCLK with overlapping masters.
//! - U-2811 — Refresh threshold during an active OP run, STOP overlap,
//!   and REFRATE changes. Capture /RAS, /CAS and XPCLK at both triggers.
//! - U-2812 — Bank/row retention across non-DRAM cycles, refresh scope
//!   and exact cold-row cost. Probe alternating rows and banks with
//!   /RAS and /CAS captures.
//! - U-2813 — 68000/Jerry handshake skew and preemption inside a split
//!   request. Capture /AS, /DTACK, /BGACK and memory strobes for each
//!   width and wait condition.
//! - U-2814 — Wrong-size or out-of-order host-port accesses. Probe
//!   byte, word and long operations with distinct adjacent sentinels.
//! - U-2815 — Read data and acknowledgement in unpopulated banks. Probe
//!   each master after driving known data on the bus.
//! - U-2816 — External daisy-chain timing. Trace /BR, /BG and /BGACK
//!   with a synthetic requesting expansion device.
//! - U-2817 — Applicability of the early Tom OP preemption and short
//!   Jerry grant errata. Exercise high-priority requests around the OP
//!   fetch boundary and closely spaced Jerry requests on named retail
//!   revisions (official errata \[1] pp. 136, 138, 141).
//! - U-2818 — Calibration beyond the single NTSC console. Repeat the
//!   same isolated and contended access probes on PAL and another NTSC
//!   revision with wait/clock traces.
//! - U-2819 — Internal ASIC beat cost and its position relative to CPU
//!   sampling. Use two system ticks from decode as the initial cost.
//!
//! # References
//!
//! 1. Martin Brennan, Tim Dunn and John Mathieson, Atari, [Jaguar Technical
//!    Reference Manual: Tom & Jerry, revision 8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf).
//!    Public developer manual PDF hosted by Hill Software, title page
//!    dated 28 February 2001. Page numbers above are printed pages.
//! 2. Motorola/Freescale, [M68000 8-/16-/32-Bit Microprocessors User's
//!    Manual](https://www.nxp.com/docs/en/reference-manual/MC68000UM.pdf),
//!    Ninth Edition, §5, NXP's public copy.
//! 3. [Virtual Jaguar libretro v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e),
//!    `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`.
//!    `src/core/jaguar.h:56–64` (clock ratio and nominal rates).
//!    `src/cd/jagcd_bios.c:262–275` (CD ROM1 boot ROM placement).
//!    `src/core/jaguar.c:89–97,464–482,559–654,658–715,785–833,891–953,
//!    1060–1200,1232–1290` (decode, CPU cycles and host pairing),
//!    `:1419–1454,2020–2085` (half-line charging and interrupt stall debt).
//!    `src/m68000/m68kinterface.c:618–628`, `src/tom/tom.c:2320–2325,
//!    2365–2371,2435–2448` (interrupt boost and controller writes).
//!    `src/core/bus_arbiter.c:22–80,174–221,248–328,353–457` (controller
//!    tables and experimental charges), `src/tom/blitter_mmio.c:190–213,
//!    758–797` (experimental blit waiting).
//!    `libretro_core_options.h:394–437` (experimental options),
//!    `docs/RELEASE_NOTES_v3.15.0.md:3–49` (fit, one-console limits),
//!    `docs/RELEASE_NOTES_v3.16.0.md:68–75` (timing changes).
//! 4. [MAME Jaguar driver](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/mame/atari/jaguar.cpp),
//!    `492ba87b59b1c76884736f05c209c36cf4d59270`,
//!    `src/mame/atari/jaguar.cpp:1074–1140,1270–1329,1702–1710`.
//! 5. TopEmu `crates/top-bus/src/lib.rs:133–158,169–240,294–357,404–443`,
//!    `crates/top-bus/src/record.rs:25–115,186–222`,
//!    `crates/top-m68000/src/lib.rs:426–467`, ADR-0002 §§4–6 and
//!    ADR-0004 §§3.1–3.4 (CPU bus and scheduler contract).
//!
//! Provenance: Stage 1 used the public Atari and Motorola manuals and
//! the pinned public emulator implementations. Stage 2 works from this
//! header and project fixtures.

pub(super) mod arbiter;

pub(super) use arbiter::{
    Arbiter, Beat, BusState, Port, ReadyPort, RiscPort, Target, deadline, risc_kind,
};
