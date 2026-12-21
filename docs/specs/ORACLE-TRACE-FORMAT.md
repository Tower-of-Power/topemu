# Oracle trace formats

## PC Engine instruction and event records (pce-oracle-v1)

The PC Engine fixtures use a text stream with TPOT's separation of state
samples, timestamps, events, and provenance. The HuC6280 changes speed
during a run and input events need not be periodic, so the stream does not
use TPOT's chip-specific binary header or pin rows.

The first line is `# pce-oracle-v1`. Lines beginning with `#` are comments.
Files use ASCII, LF line endings, single spaces between fields, and a final
LF. Master and CPU counts are unsigned decimal since the fixture's reset
entry. PC and logical address use four uppercase hexadecimal digits. Byte
fields use two uppercase hexadecimal digits. Rows stay in callback order
even when timestamps match.

| Kind | Fields following the kind | Sampling point |
|---|---|---|
| `I` | master, CPU, PC, opcode, A, X, Y, SP, P, MPR0–7 (eight concatenated bytes), speed (`H` or `L`), IRQ pending bits, IRQ disable bits | Before the opcode fetch and before the instruction consumes P.T. |
| `R` | master, CPU, logical address, value | After the read produced a value. Data and dummy reads share this record. |
| `W` | master, CPU, logical address, value | Before the write takes effect. ST0/ST1/ST2 use strobe offsets 0000/0002/0003 respectively. Identify strobes by the opcode in the preceding `I` row. |
| `S` | master, CPU, IRQ pending bits | First selected bus callback observing a change from the previous sampled value. The probe's sample set defines the resolution of this observation. |
| `D` | master, CPU, handler PC, IRQ pending bits | CPU interrupt delivery after vector fetch and before the first handler instruction. |
| `END` | five mailbox bytes | The last publication write and the four bytes already in RAM. |

IRQ bits 0/1/2 denote IRQ2, IRQ1 and timer respectively. `S` and `D`
separate observation of a changed request mask from delivery. A sampled
change can bracket an edge between observations. Record native pin edges
only with a capture source that exports them. These files omit unselected
bus accesses and internal idle phases. Use the master count for elapsed
time. In particular, Mesen includes the fixed VDC/VCE read wait in its
master count while its CPU count omits that wait.

The [PC Engine oracle guide](../tools/PCE-MESEN-ORACLE.md) pins the tools,
stimuli, sampling ranges, termination condition, and SHA-256 manifest for
the committed goldens. A stream without `END` is incomplete.

## PSG and OPN2 binary traces (TPOT v1)

Golden outputs for the PSG and YM2612/YM3438 cores. The bytes live in the
private corpus at `$TOP_CORPUS_DIR/oracles/{psg,opn2}/`. This repository
keeps the stimulus scripts and the SHA-256 manifests
(`corpus/oracles/psg.sha256`, `corpus/oracles/opn2.sha256`).

The traces were produced by clocking the pinned die-derived models named
in the [PSG documentation](../../crates/top-psg/src/lib.rs) and
[`crates/top-opn2/src/lib.rs`](../../crates/top-opn2/src/lib.rs) and recording the public results. They are
black-box oracles for a later implementation.
They are not a transcription of those models.

## File layout

Little-endian, packed, no padding. A file is a 128-byte header, then
`n_pin` pin rows, then `n_snap` snapshot rows, then `n_event` events.

| Chip | File | Pin row | Snapshot row |
|---|---|---:|---:|
| PSG | `psg/<id>.tpot` | 40 bytes | none (`n_snap` is 0) |
| OPN2 | `opn2/<id>.<mode>.tpot` | 32 bytes | 858 bytes |

`<mode>` is `ym2612`, `ym3438`, or `ym3438-restricted`.

Magic is the four bytes `TPOT`. Version is 1.

### Header

| Offset | Type | Field |
|---:|---|---|
| 0 | 4 bytes | magic |
| 4 | u16 | version |
| 6 | u16 | chip: 1 PSG, 2 OPN2 |
| 8 | u32 | mode, see below |
| 12 | u32 | reference master clock, 53 693 175 |
| 16 | u16 | clocks per row: 15 PSG, 42 OPN2 |
| 18 | u16 | stored 0; row gaps are allowed |
| 20 | u32 | `n_pin` |
| 24 | u32 | `n_snap` |
| 28 | u32 | `n_event` |
| 32 | 32 bytes | script id, NUL-padded |
| 64 | 16 bytes | model name, NUL-padded (`nuked-psg` or `nuked-opn2`) |
| 80 | 40 bytes | model commit, exactly 40 hex digits, not a C string |
| 120 | u16 | snapshot period in chip clocks; 0 for PSG |
| 122 | u16 | flags; bit 0 means pin rows may skip clocks |
| 124 | u32 | reserved 0 |

OPN2 `mode` uses the same bits as the model's chip-type word:

| Value | Profile |
|---:|---|
| 0 | Restricted decode. Port 0 is live. A status byte read there remains on the other ports for 40 000 000 slots. |
| 1 | YM2612 ladder and status. Port 0 is live. The residual is 300 000 slots. CSM still follows the die load edge; see the YM2612 header, note 9 (divergence D6) in [crates/top-opn2/src/lib.rs](../../crates/top-opn2/src/lib.rs). |
| 2 | Standard YM3438. All four ports are live. No ladder gain. |

One OPN2 clock in these files is one slot (master / 42). One PSG clock is
one PSG input clock (master / 15). Row 0 is the image after reset and
before any stimulus clock. Its OPN2 slot byte is `0xFF`.

`pin off` in a script still advances time and still records events. It
omits pin rows and snapshots until `pin on`.

## Pin rows

### PSG (40 bytes)

| Offset | Type | Field |
|---:|---|---|
| 0 | u32 | clock |
| 4 | f32 | mixed output, IEEE-754 binary32 |
| 8 | u16 | four packed attenuation nibbles, channel 3 in the low nibble |
| 10 | u16 | LFSR |
| 12 | u16 × 3 | tone periods |
| 18 | u16 × 4 | channel visit counters, noise first, then tone 0–2 |
| 26 | u8 × 4 | attenuation registers, 0 loudest, 15 silent |
| 30 | u8 | tone sign bits |
| 31 | u8 | noise control |
| 32 | u8 | latched register index |
| 33 | u8 | channel-visit one-hot |
| 34 | u8 | counter overflow shifter |
| 35 | u8 | visit index 0–3 |
| 36 | u8 | flags: bit 0 IC, bit 1 noise retrigger, bit 2 register reset, bit 3 data mask |
| 37 | u8 | noise overflow |
| 38 | u8 | output gate |
| 39 | u8 | noise output latch |

In normal mode, the output gate is tone 2 in bit 1, tone 1 in bit 2,
tone 0 in bit 3, and the noise latch in bit 0. In volume-override mode
the recorded gate is `0xF`, and the mixer selects one attenuation code. While the gate bit is clear the channel
contributes silence even if its attenuation register is loud. Compare a
volume step only on rows where that channel's gate bit is set and the
other three attenuations are 15.

Measured YM7101 levels on those rows: index 0 is 1, index 1 is 0.772,
index 14 is 0.009, index 15 is 0. In normal mode the gate switches the channel between silence and its
nonnegative level. The integer chip comparison rounds the recorded f32
mix to thousandths of full scale.

### OPN2 (32 bytes)

Captured after the slot named in the row. `mol` and `mor` are the pin
codes for that slot.

| Offset | Type | Field |
|---:|---|---|
| 0 | u32 | clock |
| 4 | i16 | mol |
| 6 | i16 | mor |
| 8 | i16 | held channel accumulator |
| 10 | u8 | busy (status D7 as it will read) |
| 11 | u8 | Timer A sticky flag |
| 12 | u8 | Timer B sticky flag |
| 13 | u8 | IRQ pin, OR of the two sticky flags |
| 14 | u8 | slot just executed, 0–23 |
| 15 | u8 | channel index just executed, 0–5 |
| 16 | u8 | LFO phase Q |
| 17 | u8 | AM latch |
| 18 | u8 | PM latch |
| 19 | u8 | channel 3 mode |
| 20 | u8 | DAC substitution enable |
| 21 | u8 | busy counter |
| 22 | u16 | Timer A count |
| 24 | u8 | Timer B count |
| 25 | u8 | Timer B prescaler |
| 26 | u16 | envelope timer |
| 28 | u8 | LFO divider |
| 29 | u8 | CSM mode selected |
| 30 | u8 | TEST pin output, sampled after the slot (see below) |
| 31 | u8 | CSM key pulse |

The TEST pin byte is the pin level after the named slot completes, read
at the same point as `mol`/`mor`. With `$2C` bit 7 set, it is high on rows
whose slot byte is 22 (the model's slot counter then reads 23). Traces made
before 3de-spec read it before the slot and put the pulse one row late, on
slot 23. Only `test-registers` was affected, and that pair has been
regenerated.

## OPN2 snapshots

Present when `snap_every` is nonzero, on clock 0 and whenever
`clock % snap_every == 0`, and only while pin recording is on.
`snap_every` 1 stores every slot.

Operator index `i` follows the slot map in the YM2612 spec. Channel `c`
(0–5, channel 1 is index 0) has operator 1 at `c`, operator 3 at `c+6`,
operator 2 at `c+12`, and operator 4 at `c+18`.

| Offset | Type | Field |
|---:|---|---|
| 0 | u32 | clock |
| 4 | 8 × u8 | slot, channel, LFO Q, LFO enable mask, CH3 mode, CSM, CSM key, DAC enable |
| 12 | u16 × 24 | raw envelope level |
| 60 | u16 × 24 | effective envelope |
| 108 | u8 × 24 | envelope state |
| 132 | u8 × 24 | effective key latched at the ADSR update (manual OR CSM) |
| 156 | u8 × 24 | CSM key |
| 180 | u8 × 24 | SSG direction |
| 204 | u8 × 24 | SSG inversion |
| 228 | u8 × 24 | SSG hold latch |
| 252 | u8 × 24 | SSG code |
| 276 | u32 × 24 | phase |
| 372 | u32 × 24 | phase increment |
| 468 | i16 × 24 | operator output |
| 516 | i16 × 6 | published channel output |
| 528 | i16 × 6 | channel accumulator |
| 540 | i16 × 6 × 2 | operator-1 feedback history |
| 564 | u16 × 6 | FNUM |
| 576 | u16 × 6 | channel-3 special FNUM |
| 588 | u8 × 6 | block |
| 594 | u8 × 6 | algorithm |
| 600 | u8 × 6 | feedback |
| 606 | u8 × 24 | total level |
| 630 | u8 × 24 | sustain code |
| 654 | u8 × 24 | multiplier code |
| 678 | u8 × 24 | detune |
| 702 | u8 × 24 | attack rate |
| 726 | u8 × 24 | decay rate |
| 750 | u8 × 24 | sustain rate |
| 774 | u8 × 24 | release rate |
| 798 | u8 × 24 | key scale |
| 822 | u8 × 24 | AM gate |
| 846 | u8 × 6 | pan, bit 0 left, bit 1 right, 1 enables |
| 852 | u16 | DAC code |
| 854 | u16 | Timer A preload |
| 856 | u8 | Timer B preload |
| 857 | u8 | pad |

`sustain code` is the comparator's mapped value. Architectural 15 is
stored as 31, and the held raw level measured for that code is 992.
`multiplier code` is 1 when MUL is 0 and twice MUL otherwise. Compare
`phase increment`, not the architectural nibble. Channel arrays are
0-based.

## Events (8 bytes)

| Offset | Type | Field |
|---:|---|---|
| 0 | u32 | clocks already completed |
| 4 | u8 | kind |
| 5 | u8 | port |
| 6 | u8 | data |
| 7 | u8 | value |

| Kind | Meaning |
|---:|---|
| 1 | write. PSG port is 0 and `data` is the bus byte. OPN2 uses `port` and `data`. |
| 2 | read. OPN2: `port` is the port and `value` the returned byte. PSG (model read API): `data` is the low byte and `value` the high byte of the packed attenuation word. |
| 3 | reset |
| 4 | PSG IC, level in `data` |
| 5 | PSG test word. `data` is the low byte, `value` is the high byte. |
| 6 | OPN2 TEST pin, level in `data` |

A write or test recorded at clock T is pending until the following chip
clock. Two OPN2 writes with no `run` between them are sampled in the same
slot. Reads do not advance time. Several reads at one clock are separate
events with the same timestamp.

## Stimulus scripts

Text, one command per line. `#` comments and blank lines are ignored.
Numbers accept `strtol` base 0 (`0x` hex allowed).

| Command | Use |
|---|---|
| `id NAME` | trace name, also the header script field |
| `chip psg` or `chip opn2` | required |
| `mode ym2612`, `ym3438`, `ym3438-restricted`, or `both` | OPN2. `both` writes two files. |
| `snap N` | OPN2 snapshot period. Default 24. PSG ignores it. |
| `reset` | re-run the model reset. The clock counter restarts at 0. |
| `run N` | N chip clocks |
| `write BYTE` | PSG data bus |
| `write PORT BYTE` | OPN2 port 0–3 |
| `read PORT` | OPN2 status or diagnostic read |
| `read` | PSG model read: the packed gated attenuation word. It is not a CPU bus read (U-0131). |
| `ic 0` or `ic 1` | PSG IC pin |
| `test NUMBER` | PSG test word. Bit 9 enables the volume override. Bits 11–10 select the channel. |
| `testpin 0` or `testpin 1` | OPN2 TEST pin |
| `pin on` or `pin off` | row recording. Default on. |

Scripts live in `corpus/oracles/scripts/{psg,opn2}/` and are named for the
spec section they exercise.

PSG coverage of the spec test plan: T1 through T5 and T10 have their own
files. 3de-spec added `t1-data-bit6`, `t2-period-zero`,
`t3-noise-write-phase` (noise-control writes at every input-clock phase),
`t5-ic-writes` and `t7-model-reads` (the model's read word only). OPN2
gained `dac-test-pan` (`$2C` bit 5 with pan changes) and `ssg-enable-latch`
(a `$90`/`$9C` write swept over 72 slot phases). T6's half-cycle shorten is the 8→4→12 sequence in
`t2-period-live-compare`. The rate-3 source change is
`t3-noise-rate3-phase`. T7 (CPU lanes), T8 (board outputs), and T9
(expansion audio) are outside this chip model. YM board-level analog
([U-0007](../unknowns/U-0007-md-analog-audio-per-board.md)) is outside it
too.

## Checked against the specs

A drive of these traces matched the numeric claims below. Nothing in the
set contradicted a numbered claim far enough to open a new unknown.

PSG: post-reset attenuation 15, periods 0, output 0; the first data byte
updates tone 0; volume 0.772 / 0.009 / 0; tone edge spacing
`max(N, 1) × 16` input clocks including N = 0 and N = 1; live compare
shortens 8→4; noise shift spacing 512 / 1024 / 2048 input clocks for
rates 0–2; rate 3 follows tone 2's rising edges; white feedback is the
left-shift form of taps 0 and 3; periodic output is high once per 16
shifts; both noise-control write forms clear the LFSR.

OPN2, both chip-type flags unless noted: busy is set for the 32 slots
after a data strobe accepted with busy clear, and a strobe on the wrap
extends it by another 32; an address alone does not start busy; DAC bytes
`00 7F 80 FF` with bit 0 clear store signed codes −256, −2, 0, 254;
the YM2612 ladder drives the last slot of the channel-6 cell with the
×3 gain and the sign pedestal on the other three, and YM3438 drives the
last three slots with the raw code and zeros a panned-off side; steady
LFO steps match the mask table; SL 15 is stored as 31 and raw level holds
at 992; a live attack rate of 31 freezes the current level; Timer A and
B reload spacing matches `(1024−A)` and `(256−B)×16` frames; channel 3
modes 2 load-edge keys and mode 3 does not, in both chip-type flags;
channel 6 does not take the special pitch; carriers match the algorithm
table.

3de-spec additions, same models and build: the TEST output is high after
slot 22; DAC test refreshes the cell pan latch every cell while the sample
latch holds; the SSG enable used by ADSR is the value latched two slots
earlier. For the PSG: register data lands on input clock 1 or 2 after a
write; the noise-control clear lands 7, 8, 9 or 6 clocks after the write
by phase; tone data bit 6 is ignored; writes landing under the IC data
mask are dropped and retained for the next broadcast; the model read word
equals the packed pin field and changes no state.
