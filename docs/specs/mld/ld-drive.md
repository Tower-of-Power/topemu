<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega LD / LaserDisc transport and stops

- System / chip: `mld` / LaserDisc transport and stops
- Status: draft (M-MLD R1, reference 791)

**Provenance.** Stage 1 under [clean room](../../process/CLEAN-ROOM.md).
I read reference source and will never implement any M-MLD component.

## Claims, citations and confidence

[Pin](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98)
means `ref: ares@99a40a48677075c4b6b120ef69c656fe48fbed98`.
Ranges are inclusive. Each pin citation assigns **single-source (ares)**
to its paragraph or table, including derived examples, unless marked otherwise.
P0 gives the manual links and comparison sources.
Plan rules are project
choices. No new hardware measurements or retail runs.

R = pin `ares/md/mcd/megald.cpp`, D = `ares/md/mcd/cdd.cpp`,
M = `ares/md/mcd/mcd.cpp`, S = `nall/nall/cd/session.hpp`.
Register names and hex values follow the [bridge](pac-bridge.md).
Timing and counts below are decimal.

## Behaviour

### 1. One cursor and two schedules

**Transport** (D:59–190, M:161–182,194–195, plan C3). The address is
a signed sector and a stereo-pair offset 0–587. In playing state each
44,100 Hz tick consumes one pair period, **including data tracks**.
Only an audio track supplies a digital pair. At 588 periods resolve
one movement (§3), reset the pair offset on an in-track landing and
re-evaluate track, picture and stops. A repeated sector still consumes
588 periods. Paused and seeking states do not consume them. Muting or
dropping host sound or pictures cannot gate these events.

**Reference service** (M:119–147,161–182,194–195, D:12–55,302–327, pin
`ares/md/mcd/cdc.cpp:1–44`). The pin services CDD every 434 groups of
384 clocks at 12.5 MHz (166,656 clocks, about 75.0048 Hz). The divider
rolls over even with host clock disabled, but service then does nothing.
When enabled, deliver a pending CDD reply interrupt first. If playing,
sample the **current** sector for subcode and its interrupt. On data
only, present that sector to CDC, subject to decoder enable. The pin
synthesizes a Mode 1 BCD header, raises decoder pending and buffers
data if write request is set. Service never increments the PAC cursor.
A coincident service observes position before the pair tick in the pin.

**PAC delivery contract** ([ADR-0017](../../adr/0017-mega-ld-composition.md#one-position-separate-delivery),
[nominal schedule](../../../crates/top-core/src/mcd/cdd.rs) and the existing
[input cadence](../../../crates/top-core/src/mcd/mod.rs#L1093-L1128),
project choice). Keep the pin's service count for seek dwell. For stream
delivery, use the exact drive grid, 384 edges per pair, 225,792 per
sector period. At the start of a playing sector period latch the side
and ABA for subcode and, on data tracks, the whole CDC delivery. Byte
i of 2,352 arrives at offset 96i edges, starting at zero. Byte 2351
is at 225,696. The last byte cannot move the head. Finish the pair
periods before choosing the next sector. A repeated sector creates a
fresh delivery. A seek or eject invalidates unfinished old delivery.
Do not also inject the pin's instantaneous block on a CDD service.

**PAC interrupt timing** (same project contract, D:12–55,302–327 for
comparison). At each playing sector start on the drive grid, publish
the latched subcode and request IRQ6 once, on audio and data alike.
Request IRQ4 for a pending CDD reply on the next enabled service tick,
even without a playing sector. The pin places both on service ticks.
If the two schedules coincide, process the pending reply first, then
the sector publication. These are source requests before gate masking.

Use the [Mega CD drive](../../../crates/top-core/src/mcd/cdd.rs) and [gate array](../../../crates/top-core/src/mcd/gate.rs)
for CDC registers, transfer, DMA and interrupt masking (CDD level 4,
CDC 5, subcode 6). Plan D1 retains their Mega CD baseline. The LD
contract supplies the sector and schedule. Do not run an additional
ordinary data-track advance or CD-DA cursor. The pin's approximate
service period can sample the same sector twice even at 1×. Count
service edges separately from changes of LBA in reference comparisons.

**Field cadence** (**official**, [ITU-R BT.470-6, Table 1, system M](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.470-6-199811-S%21%21PDF-E.pdf#page=2)
and [SMPTE RP 2110-24:2023 §5.2](https://pub.smpte.org/latest/rp2110-24/rp2110-24-2023.pdf#page=6)).
The nominal 525-line colour NTSC broadcast rate is 60,000/1,001 fields/s,
two fields per picture, hence 30,000/1,001 pictures/s.

**Player model** (pin `ares/md/mcd/mcd.hpp:469–478`, R:2494–2523,
3121–3151, D:176–190). One sector per 588 pairs gives 75 sectors/s at
1×. The pin derives pictures from whole sectors, presents them at VDP
raster boundaries and can repeat or select fields. Neither a field nor the physical
control exchange (Pioneer ARP2757 p. 99, **official**) advances ABA.
See [field selection](overlay-audio.md).

### 2. Units and seeks

**Address conversion** (S:12–78, R:947–1046,2445–2523,2574–2604,
2801–2813, D:649–689). ABA = LBA + 150. Use nearest integer, ties
away from zero, for the pin's rounding convention. For nonnegative
ABA the zero-based picture index is round(ABA × 400/1001). Add one
for reported CAV picture or decompose that **one-based** number in
nominal 30ths for CLV O16–19. No VBI renumbering. A seek to a picture
selects a representative sector, so the inverse need not return the
original ABA.

| ABA | 0 | 1 | 2 | 4 | 6 | 7 | 150 | 151 | 152 |
|---|---|---|---|---|---|---|---|---|---|
| CAV picture | 1 | 1 | 2 | 3 | 3 | 4 | 61 | 61 | 62 |

For negative ABA, readback uses index zero. The lead-in lookup uses
−round(ABA × 400/1001) − 1, capped at its last index. This can give
−1 at ABA −1. At or beyond the active count subtract that count and
cap at the last lead-out picture. **Profile safeguard** (plan C2b,
U-0865) treats negative indices and absent regions as no picture,
never an out-of-range fetch. The mapping alone does not force the
mechanism to traverse these regions.

**QON order** (R:95–117,2584–2596,2801–2813). For B lead-in and A
active pictures, region-local index k maps to zero-based QON index k
in lead-in, B + k in active and B + A + k in lead-out. Lead-in index
zero selects the **first** stored lead-in picture. The pin does not
reverse the index a second time when looking up the record.

**Target** (R:1822–1952,2321–2487, D:599–631). For an LD with a digital
stream, read BCD bytes, most significant first. Trigger, staging and
failure flags are in [bridge §§2–3](pac-bridge.md).

| I06 low three bits | Destination |
|---|---|
| 00, 04 | Reuse saved destination. |
| 01 | I07 digital track index 1 LBA plus I09–0B in M:S:F (4,500 M + 75 S + F sectors). |
| 05 | Same track start without offset. |
| 02 | Absolute digital M:S:F in I09–0B gives ABA. Subtract 150 once for LBA. |
| 06 CAV | I08–0A form picture p. ABA = round((max(1,p) − 1) × 1001/400). |
| 06 CLV | I08 low nibble then I09–0B give H:M:S:F. Count nominal 30-frame seconds, multiply by 1001/400 and round to ABA. No subtraction of one. |
| 03, 07 | Program or cancel a stop, keeping the previous seek destination (§4). |

Track 00 passes LD range validation as first track but the retained
number remains zero. The later relative seek rejects it when the first
track is 1 (R:2387–2404,2459–2463, D:604–614). Use explicit 01 for
normal tests. CLV 00:00:01:00 targets ABA 75 and reads back 00:00:01:01.
CAV 61 targets ABA 150. Chapter precedence is **unknown** (U-0865).

**Seek latency, approximation only** (D:12–55,292–300,583–631,
S:371–398, pin `ares/md/mcd/mcd.hpp:364–370`). Let L be the signed
lead-in LBA decoded from the session. For LBA x use the dimensionless
CD radial position

    r(x) = sqrt(24² + (58² − 24²) × (x + L) / 344250) / 34

The sign is intentional. In the pin, a first valid lead-in Q at record
zero gives L = −7350. Use floor(20 + 10 × |r(old) − r(target)|) enabled
service ticks. Restart the 434-group count, install target sector and
pair zero immediately and update track if in range. Seeking ends on
the last tick, entering the requested play/pause state. Play/pause
during a seek changes that destination state. No data service on the
transition tick. Even zero distance costs 20 ticks (about 267 ms).
A seek request resets the picture-skip base. The first subsequent
in-track movement clears the extra seek indication even when it
repeats the picture (R:610–619,2445–2452,2574–2611).

### 3. Movement and picture qualification

**I03** (R:1599–1658,2574–2678, D:59–174). Bit 3 selects reverse for
step and scan. Each column gives the effect of bits 2–0 at a 588-pair
boundary. A skip divisor counts **picture changes**, a slow step divisor
counts **sector periods**, scan entries are **sectors per period**.

| High nibble / rate | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|---|
| 0 play, forward | +1 | +1 | +1 | +1 | +1 | +1 | +1 | +1 |
| 1 skip, forward +1, display divisor | 1 | special | 2 | 4 | 8 | 16 | 30 | 90 |
| 2 step, periods per ±1 | still | single | 2 | 4 | 8 | 16 | 30 | 90 |
| 3 scan, signed stride magnitude | 1 | 2 | 3 | 8 | 14 | 20 | 1* | 1* |

- Play reports speed zero. Skip starts forward, admits the first
  post-seek picture and uses a new base when its divisor changes or
  the base index is zero. Otherwise admit differences divisible by
  that divisor. Rate 1 toggles direction indication on new candidates
  but the pin's divisor −1 discards none. A trigger resets its base.
- Still cycles the same sector. Single step advances until the candidate
  differs from the stored picture/region, then returns to still (O07=20)
  before stop tests. I00.0 can retrigger it. Slow step counts from
  zero after movement, with no stride until the threshold. Mode 2
  silences disc sound (D:275–279).
- *Search* (6/7) reports 6. The pin leaves a unit stride, signed by
  direction. Its notes suggest a burst and jump instead (see Divergences).
- Only an in-track landing updates track, sector, picture and comparator.
  A miss enters lead-in for negative proposed LBA, lead-out otherwise,
  without installing that LBA. Do not index the TOC by a lead marker.
  The pin writes A0/AA into a seven-bit track field (D:167–173, pin
  `ares/md/mcd/mcd.hpp:371`). Physical boundary reports remain U-0865.

### 4. Stops and order

**Programming** (R:1837–1848,1942–1951,2257–2319,2508–2523,
D:682–689). Enter 03/07 or change a parameter there, regardless of
seek enable. The pin uses
**disc format** for either selector. Mask I08 to its low nibble for
LD stops. I07 is reported but does not override the time.

- CAV picture p gives ABA = round((p − 1) × 1001/400). There is no
  seek clamp, so p = 0 gives ABA −3.
- CLV uses the video time conversion in §2.
- CD uses absolute M:S:F directly as ABA = 4,500 M + 75 S + F.
  Compare without subtracting 150. For example, 00:02:00 stops at ABA 150.

I07=FF disables the comparator. Changing repeat alone does not program
a fresh address. Reprogramming a stop while already stopped can call
the stop action immediately. See [O1A–1F](pac-bridge.md) for readback.

**Landing order** (D:152–164, R:2525–2572,2574–2800). These events are
guest-visible even with host video off.

1. Qualify the picture. Unchanged candidates (except still), skipped
   pictures, an already latched hold or LD blank can return before VBI.
   Current step speed is resolved before testing stops.
2. On a newly accepted CAV picture with I0C.7 clear, check both fields
   in the [VBI table](media-mmi.md), regardless of displayed field.
   Either `$82CFFF` pauses CDD, marks stopped, sets O07=20 and O09=01
   and disables the programmed comparator without rewriting O1A–1F.
   A subsequent cancel bit alone does not resume.
3. If still armed, test **equality** with the landed ABA even when no
   picture was accepted. A scan can jump over it. I06.7 **at the hit**
   requests a seek to the retained start, leaving the comparator armed.
   Otherwise pause, mark stopped, set O07=20 and O09=03, disarm and
   consume the stop display. Thus a coincident eligible VBI hit wins.
   Neither stop acts in still or single step. Slow step is eligible.

Stopped is distinct from I02 pause. An effective I00.0 edge can clear
the indication and resume unless pause is requested, and can seek again
if armed. A changed valid I03 can also release stop (R:1184–1244,
1455–1509,1599–1657). Do not synthesize another hit just from a redraw.

### 5. Tray and side

R:5–55,149–183,1405–1472, D:538–581, M:78–111 and pin
`desktop-ui/emulator/mega-ld.cpp:12–121` distinguish guest open from
host removal. Guest open reports 1 and ejects the session, while a
host disconnect also drops the medium. Connect selects streams and
a TOC, initializing the mechanism closed. There is no automatic command
to play the opposite side. The pin clears its analog view on eject,
so reopening without reconnecting does not prove analog recovery.

**Plan C3 policy** extends [tray events](../../../crates/top-core/src/mcd/cdd.rs). Record
eject, insert/select by ordered side identity and close/load in emulated
order, including order at equal timestamps. While detached, no old
sector, VBI event or seek completion can arrive. Bind all streams to
the new side together, require firmware load/play, and keep a held
image identified with its original side. Never change side by merely
crossing lead-out. Reset retention remains U-0863 in the bridge.

## Divergences

- R:2534–2552 reports roughly 130/250/500 ms of dwell for 9/100/1,000
  picture backward loops. These observations measure visible dwell,
  not the service countdown. D:138–145 suggests 0.75 s play and a
  four-second jump. Pioneer ARP2757 p. 91 fig. 8-8 (**official**) describes
  clear scan with sync recovery, analog muted and digital −12 dB.
  Its connection to I03 remains **unknown**.
- R:2601 appears to assign running state during a still test. Exclude
  that side effect from the contract. R:2679–2716 describes latching
  while paused, but D:152–190 only advances pictures during play.
  No measured rule for a paused seek follows. BlastEm's standalone
  player has no comparable PAC path (P0 §4, **single-source**, BlastEm).

## Open questions

- [U-0864](../../unknowns/U-0864-mld-seek.md) — latency, rates and search
- [U-0865](../../unknowns/U-0865-mld-address.md) — chapters, boundaries and BCD
- [U-0866](../../unknowns/U-0866-mld-stops.md) — stop ordering and visible field

## Test expectations

**Single-source (ares), §§1–5, plan T2a.** Start playing at ABA 150
with picture 61 stored and phase zero. After 587 pairs expect 150,
after 588 expect 151, after 1,176 expect 152, on audio and data.
Check each delivery's LBA, subcode IRQ, and data-only CDC payload
and decoder IRQ separately. From that same start, 21 lands still at
152, 22 yields 150,151,151,152 and 33 yields 158,166,174 (pictures
64,67,71). Check exact and skipped programmed ABAs, simultaneous stops,
cancel before versus after the VBI edge and a repeat across a seek.
Replay mid-seek and eject mid-seek, with video and sound delivery off.

**PAC contract, §1.** Offset the CDD service tick from sector start
with a reply pending. Check IRQ4 only at service and IRQ6 only at the
playing sector start. Repeat with coincident deadlines and verify one
request per source.
