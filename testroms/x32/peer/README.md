# SH peer reference cartridge

The peer contract specifies
the SDRAM, cache, TAS and DMAC observations. Confidence for the reference
timing is **single-source (ares)**. These programs compare guest-visible
values and order on two CPU implementations. They do not measure silicon.

Both SH reset stubs copy their own assembled program to SDRAM, enable their
local cache, and run there. Master initializes the backing words before
releasing slave through COMM0. Polling uses the through alias. Main runs its
monitor in work RAM and waits for COMM3 before exporting any results. For
each of 32 words it waits for the master's sequence number and acknowledges
only after writing both bytes. The last byte, at SRAM offset 64, is the
completion marker `A5`. This distinguishes a completed all-zero result from
an unexecuted test.

| SRAM long index (big-endian) | Program and expected observation |
|---|---|
| 0–3 | Slave primes a cached zero, acknowledges master, and waits for master to publish `11223344`. Cached, through and locally purged/refilled reads then yield `0, 11223344, 11223344`. |
| 4–6 | Both CPUs execute one through-alias TAS on the same initially zero byte. Exactly one T bit is 1. In master/slave order either `1,0` or `0,1` is legal. The backing byte is `80`. |
| 7 | Master writes the high byte of COMM2 and slave the low byte. After the private SDRAM acknowledgement master samples the combined `5A35`. |
| 8–13 | Master allocates zero source and destination lines before seeding backing memory through the direct alias. Its auto-request DMAC copies two incrementing longs. TE mask, remaining TCR, cached destination, two through loads and locally purged destination are `2, 0, 0, 11223344, EEDDCCBB, 11223344`. |
| 14–15 | The same warmed instruction loop reads the same physical word 32 times, first as cache hits, then through the direct alias. Both elapsed FRC low-byte deltas include the loop and timer reads. The interpreter's zero extra SDRAM wait predicts equal positive deltas within one divide-by-eight timer tick. The recompiler's clock batching can change both the timer samples and the TAS winner. |

Tower keeps the existing exact external path at COMM, cartridge and video
selects and the B/3 rule for MD-caused lines. Ares uses its own synchronization
at these interfaces. Compare the acknowledged word order and values. Absolute
MD select times, handoff timestamps and FRC deltas across emulators have no
equality requirement. The shipping Tower board still charges its direct SDRAM
read wait; its through loop should take longer than the hot loop.

## Run

Assemble with big-endian SH-2 and 68000 GNU Binutils (author run 2.44).
Set `CROSS` and `SH_CROSS` to the respective executable prefixes if needed.

```sh
testroms/x32/peer/build.sh "$SCRATCH/fixture"
export TOP_X32_PEER_FIXTURE="$SCRATCH/fixture"
cargo test -p top-core --lib peer_reference_cartridge_signature -- --ignored --nocapture
cargo test --release -p top-core --lib peer_reference_cartridge_signature -- --ignored --nocapture
```

The SHA-1s of the assembled inputs are `7361a0beca60d2ec6bf01430d30612db1ef887d0`
(cartridge), `cd3ad89c75b863a15c569b8cde74e4a37569b9a3` (master) and
`7fec70bc37da7d0af22f69ea58516042af81472d` (slave).

For the independent reference, use a scratch checkout of ares at
`99a40a48677075c4b6b120ef69c656fe48fbed98`. Supply the authored boot
images as the two firmware resources before building its desktop frontend.
The original MD overlay works because Main executes from work RAM across
the map changes.

```sh
cp "$SCRATCH/fixture/master.bin" "$ARES_SRC/mia/Firmware/Mega 32X/sh2.boot.mrom"
cp "$SCRATCH/fixture/slave.bin" "$ARES_SRC/mia/Firmware/Mega 32X/sh2.boot.srom"
cmake -S "$ARES_SRC" -B "$SCRATCH/ares-build" -G Ninja -DARES_CORES=md -DARES_SKIP_DEPS=ON -DENABLE_IPO=OFF -DCMAKE_BUILD_TYPE=Release
cmake --build "$SCRATCH/ares-build" --target desktop-ui -j2
```

Launch `peer.32x` as Mega 32X from cold power with the frontend's
`Developer/ForceInterpreter=true` setting and an empty save directory. Wait
for the SRAM save, then check it. Repeat from cold power with a separate
empty directory and `Developer/ForceInterpreter=false`.

```sh
python3 testroms/x32/peer/check.py interpreter "$INTERPRETER_SAVE/peer.ram"
python3 testroms/x32/peer/check.py recompiler "$RECOMPILER_SAVE/peer.ram"
```

## Recorded signatures

Both modes of the pinned ares desktop build reached the SRAM completion
marker and passed the independent checker. The FRC columns are elapsed
divide-by-eight timer ticks over 32 reads.

| Cold-boot run | Master TAS T | Slave TAS T | Hot FRC | Direct FRC |
|---|---:|---:|---:|---:|
| ares interpreter | 1 | 0 | 12 | 13 |
| ares recompiler | 0 | 1 | 25 | 0 |
| Tower arbitrated profile, epochs 23 and 25, Play and stepped Global Exact | 1 | 1 | 23 | 67 |
| Tower epoch 26, Play and stepped Global Exact | 1 | 0 | 23 | 23 |

The recompiler sampled the same timer byte at both ends of the direct
loop. Both reference modes and both Tower timing profiles agreed on the cache,
mailbox, final lock byte and DMA data observations.

## Current Tower witness

In the arbitrated profile, Play and stepped Global Exact agree at exclusive
cuts 349, 350, 351, 12,345, 90,001 and 300,000. Both SHs report TAS success
(`1,1`) with final lock byte `80`. The current-profile Rust test records
this outcome, which `check.py` rejects. The epoch-26 fixture requires a
single TAS winner. Its direct and hot loops take the same number of timer
ticks because direct reads retain the SH data-access phase.
[TAS lock witness and hardware question](../../../docs/unknowns/U-0599-32x-sh-pair-tas-bus-lock.md)

### Split-turn TAS witness

With the same MD cartridge, install `tas-master.bin` and `tas-slave.bin`
in the SH firmware slots. Both start in ROM and run the short program in
`tas.s`. Two NOPs put the next countdown between the master’s through-alias
TAS read and write. The slave issues its TAS read on the same initially zero
byte while the master owns the lock. Each publishes `0x40 | T` in its own
COMM word. In Tower's epoch-26 cold boot, COMM0 and COMM1 read `0041,0040`
by tick 45,000. Disabling the lock yields `0041,0041`. The MD monitor stays
in its COMM3 wait loop and the result is read directly from COMM.

Binutils 2.44 produces SHA-1 `c827d3e9923a30f52ea78daa8373e16d4fff1208`
(master) and `46d6f01e6215e9a179b25dd65956e58cc017fa05` (slave).

The ordinary test `peer_tas_lock_survives_the_turn_and_restore` also stops
with both private clocks at 147, the master owning the lock and the slave's
read from tick 140 still posted. It saves and resumes that state. The earlier
ares reference above used the original firmware pair.
