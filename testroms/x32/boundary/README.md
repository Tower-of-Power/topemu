<!-- SPDX-License-Identifier: MPL-2.0 -->
# Cartridge 32X boundary reference

The primary oracle is the interpreter at [the pinned ares revision](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98). The recompiler is a separate
sensitivity control at the same revision. The programs in this directory are
authored 68000 and SH-2 assembly. The headless client supplies a cartridge,
a controller and, for the litmus tests, two authored SH boot images through
the public platform interface. It reads nine guest-owned result words through
the debugger after five video callbacks. Each case must reach the final store
of `005a`. No internal scheduler, register file or countdown is inspected.
See the cooperative board contract.

The author build used GNU binutils 2.44. The SHA-256 of the sorted 180-line
`sha256sum` manifest of the 60 cartridge/master/slave triples is
`73cf11826f648584c95de2205877d8b918ba1eac837a29e41a3bbe504020a683`.
Build those six cases with `BOUNDARY_CASES="access rv fifo palette irq cut"` in an empty directory. Generate the same manifest there with
`find . -type f \( -name probe.32x -o -name master.bin -o -name slave.bin \) -print0 | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum`.

## Guest words

| Cartridge | What distinguishes the outcomes |
|---|---|
| `access` | MD and slave set opposite COMM lanes. The slave writes the H period first. MD changes the display page, pushes FIFO, then writes its COMM lane. The master samples COMM, H period, display page and FIFO in that order, both early and after the MD acknowledgement. A fixed-size through-SDRAM NOP sled moves the first observation by 0–49 interpreter clocks. The second sample has the same phase offset. |
| `rv` | The MD runs in work RAM with RV set. The SH acknowledges before loading an external long. After MD releases RV the SH returns the authored high/low ROM words `365a 42c7`. MD samples the SH completion flag as `0000` before release and `002a` after release. |
| `fifo` | The SH pops `1234`. MD disables the partial transfer with `5678` still queued, restarts it, and writes `2468`. The next SH pop returns `2468`. |
| `palette` | MD enables indexed display and lends FM to the SH. The master observes PEN clear, reads the initial `1357` after release, and races a second read against the MD reclaiming FM. The racing and acknowledged reads both returned `37a2`. PEN was `2000` at the first return. |
| `irq` | A pending masked CMD leaves the guest flag zero. A taken branch enables CMD in its delay slot. The handler sets the flag, records stacked PC minus the branch target, clears CMD and returns. Results are `0000 0001 0026 0000`. |
| `cut` | A 68000 long writes two mailbox words. The SH reads the long and waits for an independent slave acknowledgement. The guest sees `1234 5678 006a`. The exclusive Tower cut fixtures below cover presentation and resumption. |

With no access NOPs both engines saw four early zeros. The first interpreter
change for each resource is at the following offset. The recompiler kept its
early zeros throughout. Late COMM is `5237`, H is `0037` and the page is 1.
Exactly one of the two FIFO observations returns `3456`. These phase sweeps
exercise fresh and nearly due alignments of the documented 10- and 50-clock
cadences. A pad index is an input to the guest program. It does not expose
either reference engine's hidden remaining count.

| First changed early sample | H period | COMM low byte | Page bit | FIFO word |
|---|---:|---:|---:|---:|
| Interpreter NOP count | 6 | 9 | 13 | 14 |
| Value | `0037` | `0037` | `0001` | `3456` |

[Both measured signature sets](signatures.json) include both non-access
alignments (0 and 9) and the late control words. The
[peer cartridge](../peer/README.md) retains the cache/through/purge, mailbox,
TAS and DMA witnesses. 
## Reproduce

Use a disposable build directory and remove it afterwards.
With a checkout or release archive of the pinned
reference under `$SCRATCH/reference-src`, CMake, Ninja, a C++ compiler, and
the two GNU binutils prefixes on PATH:

```sh
export TMPDIR="$SCRATCH/tmp"
mkdir -p "$TMPDIR"
cmake -S "$SCRATCH/reference-src" -B "$SCRATCH/reference-build" -G Ninja \
  -DARES_CORES=md -DARES_SKIP_DEPS=ON -DENABLE_IPO=OFF -DCMAKE_BUILD_TYPE=Release
cmake --build "$SCRATCH/reference-build" --target desktop-ui -j2
cd testroms/x32/boundary
python3 -B build-reference.py "$SCRATCH/reference-build" "$SCRATCH/reference"
./build.sh "$SCRATCH/fixtures"
python3 -B verify.py litmus --oracle "$SCRATCH/reference" --images "$SCRATCH/fixtures" --scratch "$TMPDIR"
python3 -B verify.py cuts
python3 -B verify.py scene --oracle "$SCRATCH/reference" --media "$TOP_X32_CORPUS" --scratch "$TMPDIR" star-wars interpreter
```

The client explicitly selects the engine, NTSC-U, controller port 1 and
`Control Pad`. Field 0 is the first completed video callback from power.
A movie edge takes effect before the corresponding run. Picture fingerprints
fold 24-bit RGB values in callback order. Stream fingerprints fold signed
16-bit samples from PSG, YM2612 and PWM in callback/channel order. The
per-source sample count and peak-to-peak range distinguish silence or DC
from changing audio. A condition variable pairs each video callback with its
field before reading the result. It never advances guest time.

[Movies](movies.json) give the cartridge and firmware identities, button
edges, exclusive windows and zero field offset. [Scene signatures](scene-signatures.json)
retain per-field picture/PCM fingerprints inside each window, both endpoint
VDP VRAM/CRAM and 32X DRAM/CRAM fingerprints, and a digest over **every** field
from power. Source memories are useful for locating divergence. The reference
client has no Tower layer-span or selector surface. Compare the public picture,
ordered milestones and channel activity across emulators. Require canonical
equality of both native layers, selection, PCM and guest state within Tower.

[Exclusive cut fixtures](cuts.json) record 19 hand-written expected states
across a nested catch-up, a saved two-caller return stack, a completed FIFO pop with an outstanding return,
a split long with intervening bank change, and reset during RV retry. Their
portable oracle is the running maximum of local execution times, exclusive
at the public cut. The reference ROM establishes guest values. The cut
verifier checks each prefix, serializes the cursor, presentation tick and state,
then restores them and checks every later cut. The new Tower machine will
have to reproduce those prefixes, including one-shot and save/load, in PR 2.

Movie button labels joined by `+` hold both buttons until the next edge.
The ID in each qualification row selects a manifest entry, including the
longer cold preroll. The SHA-256 includes input polls, stream counts and
ranges as well as output hashes from field 0.

## Scalar timing probes

The additional programs in [timing.s](timing.s) run through SDRAM after a
fixed 1 KiB copy per CPU. The two copies have different destinations. Pad
changes never change the copy length. Results are nine unsigned big-endian
words, ending in decimal 90. The [interpreter](timing-interpreter.txt) is the
Play oracle. The [recompiler](timing-recompiler.txt) is a sensitivity control.
Both use the same pin, field count and resource checks as the original suite.
All observations have single-source (ares) confidence.

| Case | Guest observations in order, before the completion word |
|---|---|
| ways | Selected address-array long after a data touch or TW without CP, four reads with data replacement inhibited following the fifth conflict, then a raw array write/read long. Values 10–13 are resident and 50–53 are backing. |
| code | Optional executed marker, then four inhibited reads after a fifth conflict. The optional fetch protects the oldest line. |
| patch | Code result before and after the slave overwrites its first word, through result, purged result, taken BT marker and skipped-line array read. BT at byte 12 or 14 crosses an untouched line. |
| pipeline | FRC delta and dependent sum, MAC-to-STS delta and product, immediate DIVU quotient and remainder, RTE delta and slot marker. One extra NOP displaces the load/use pairs and spaces MAC and STS. |
| charge | Peer progress before a cart word, after its six-clock charge and after a twelve-clock fill. The slave alternates backing and mailbox writes. Compare the captured value, its cached reread and live backing. A separate cart long returns both authored words. The 20 entry offsets sweep two peer periods. |
| restart | MD and SH completion flags across a restart during an RV-blocked long, followed by both halves of a fresh read. |
| block | A four-long overlapping DMA transfer with count 4 or 2. The next instruction disables DMA. The result gives the 24-bit count, TE and four destination values. |

The original IRQ, palette and RV cases cover masked CMD, the stacked PC,
palette retry and RV release. A pad is a guest input, never a read of a
hidden scheduler phase. To replay from this directory after building as above:

```sh
for mode in interpreter recompiler; do
    python3 -B timing.py "$SCRATCH/reference" "$SCRATCH/fixtures" "$mode"
done
TOP_X32_TIMING_FIXTURE="$SCRATCH/fixtures" cargo test -p top-core --lib play_timing_cartridge_signatures -- --ignored --nocapture
```

The ignored Tower test compares all cases and reports every differing guest
vector. Its timeout is 300,000 reference ticks. It requires the scalar engine.
For the After Burner attempt count build the same client with
`build-reference.py --count` and run the interpreter scene verification.
GNU ld wraps calls from the board into the CPU instruction entry point.
Each repeated SLEEP counts, an interrupt-only pass does not. Per-field
counts go to stderr, leaving video, polling and audio fingerprints unchanged.

Use the following counted run from the same directory. Check column order
with the access-0 control. From field 2 the master loops in through SDRAM
and attempts twice as many instructions as the slave in boot ROM. On the
pin, field 2 counted 384,000 and 192,000 respectively.

```sh
python3 -B build-reference.py --count "$SCRATCH/reference-build" "$SCRATCH/counted"
python3 -B verify.py scene --oracle "$SCRATCH/counted" --media "$TOP_X32_CORPUS" \
    --scratch "$SCRATCH" --census "$SCRATCH/attempts" after-burner interpreter
awk '$1>=720 && $1<1020 {m+=$2; s+=$3} END {print m,s,(m+s)/300}' "$SCRATCH/attempts"
```

The counted replay matched all 1,020 frozen video, audio and input callback
rows and the checkpoint memory signatures. Over [720,1020), the master
attempted 73,675,652 instructions and the slave 112,374,954. That gives
**620,168.69 attempts per field** across both chips. Substituting N = 0.62016869
in the original scenario
gives 435.33M scalar and 426.03M fused at 68.615% coverage.
These are estimates with the original non-SH allowance. Use matched Linux
PMU windows to price the actual change.
