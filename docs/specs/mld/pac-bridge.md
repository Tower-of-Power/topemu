<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega LD / PD6103A player interface

- System / chip: `mld` / PD6103A player interface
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

R = pin `ares/md/mcd/megald.cpp`, D = `ares/md/mcd/cdd.cpp`.
Other bare filenames below are in `ares/md/mcd/`. Register indices and
byte values are hex, bit numbers and counts decimal.

## Behaviour

### 1. Bus select

Pioneer ARP2779 p. 4 (**official**) separates LD control from the CD
interface on PAC-S10. Nemesis identifies the processor as PD6103A
(P0 §1, MegaLDRegEditor, **single-source**). The register contract here
covers S1 and S10 provisionally. It does not expose a player CPU.

On a Sega PAC, select Sub `$FD0000–$FDFFFF` on the **24-bit address before
the ordinary 20-bit decode**, for reads, writes and deferred effects alike.
Otherwise `$FDFE41` would land at `$DFE41` in the 1M Word RAM window.
Keep `$0DFE41` and ordinary Mega CD aliases unchanged. A7 selects input
(0) or output (1), A5–1 select a byte, A6 and A15–8 alias. Thus I[n] and O[n]
are canonically `$FDFE41 + 2n` and `$FDFE81 + 2n` for n = 00–1F.
(Pin `bus-internal.cpp:1–36,95–108`, R:185–225, [gate array §§1–2](../../../crates/top-core/src/mcd/gate.rs),
plan C1 for precedence.)

| Strobes asserted | Read | Write |
|---|---|---|
| Neither or upper alone (even byte) | Incoming bus value, no register read | Ignored |
| Lower alone (odd byte) | Register on D7–0 | D7–0 once |
| Both (aligned word) | `$00rr` in the pin, one read | D7–0 once, ignore D15–8 |

The table describes the pin's zero extension on a word. Electrical drive
on D15–8 is **unknown** (U-0860). Main has no direct LD window in pin
`bus-external.cpp:1–88` or `io-external.cpp:1–160`. Main can use the normal
command/status mailboxes at `$A12010–1F` and `$A12020–2F` and force reset
(§5). Sub BIOS calls are a separate software interface (P0 §2, L:961–1077,
**single-source**, Nemesis).

### 2. Transactions

- **Input staging** (R:185–217,233–323). Writing I00.7 clear while live
  copies live I once. Reads then see edits, including I00. Further
  writes with .7 clear retain staged edits. I01–18 wait for commit.
  I19–1F also take effect immediately. Setting .7 releases the group.
  I00.6 controls O independently, even during staging.
- **Snapshot** (R:233–254,355–369,589–620). On .6 rising sample all
  32 live outputs **before** the new handshake or input commit. This
  evaluates O06 once. Holding .6 high retains that sample. Clearing it
  returns to live reads. No automatic refresh on another high write.
- **Commit** (R:233–323,1184–1245,1375–1519,1599–1657,1822–1952,2254,
  2334–2396). On release the staged I00 includes the releasing byte.

  1. Copy I06–0B together and try to latch a target against the old
     mechanism if the selector specifies a destination.
  2. Apply I02 (mechanism).
  3. Apply I03 (playback mode).
  4. Apply the staged bank in ascending order, 00–1F. The I00.0 edge
     precedes I01 and I04 onward. I02 and I03 are inert repeats.
     Compare I06–0B against their pre-commit values for change effects.
  5. Process the releasing I00 write itself against the now-live I00.
     Its bit 0 already matches, so there is no second edge.

  Releasing an unchanged trigger does not itself seek. A deferred
  I02=25/35 on an already loaded drive needs the trigger for a fresh
  seek, whereas a newly loaded side can seek as part of that command.
- **Trigger** (R:1184–1245). Either change of effective I00.0 clears
  error and reached-stop indications. If armed, try the current target
  or reuse the saved destination in retain/stop mode. Retrigger a spent
  single step or reset the one-shot skip base. In state 5 reapply pause
  or play. A staged change that returns to the old bit has no edge.
- **Live parameters** (R:1822–1952,2334–2382). In state 5 with seek
  enabled, a mode change to 05, 02 or 06 or a direct I07–0B write in
  those modes can attempt an immediate seek. The pin evaluates a live
  I06 mode change before storing that byte, so the latch can still see
  the old selector. Use staged vectors for unambiguous addresses.
  Latching requires media and both current and requested state 5.
  Invalid state or track sets O09=11. Stop programming is independent.
- **O writes** (R:185–209,323–352,369–386,1047–1131). Live writes echo
  the whole byte on the next five reads of that index, ahead of even
  a snapshot. A frozen write edits its snapshot, preserving O00.7.
  In either case O00 bits 5–1 and all O1A–1F also update backing bytes.
  Editing the stop display does not program the comparator. These counts
  are reference approximations, with no established time equivalent.

### 3. Inputs

| I | Effect | Pin |
|---|---|---|
| 00 | .7 commit/live, .6 snapshot, .0 handshake (§2) | R:233–323,1184–1245 |
| 01 | 7–6 game only (0), overlay with one disc source (1), overlay with field choice and two sources (2/3) | R:1246–1305,2730–2732,3162–3171, D:203–207 |
| 02 | 3–0 mechanism, .4 pause, .5 enable seek. Only changes in 5–0 reissue and clear errors. A pause-bit transition updates the pause request with 0, 5 or 7. | R:1375–1519 |
| 03 | 7–4 play/skip/step/scan (0–3), .3 direction, 2–0 rate. Same byte inert. A changed valid mode clears stop and errors, invalid mode sets O09=10. | R:1599–1657 |
| 04, 10–18, 1C–1D | Stored, no active effect established | R:1659–1666,2041–2112,2162–2181,2254 |
| 05 | TOC query selector (§4). Decode BCD below 99, otherwise literal, including 99. | R:1667–1700 |
| 06 | 1–0 retain/relative/absolute/stop, .2 domain, .7 repeat at stop | R:1822–1850,2536–2571 |
| 07–0B | BCD track/chapter, hours or high pair, minutes or middle pair, seconds or low pair, fraction. FF in I07 cancels a stop in stop mode. | R:1851–1952,2257–2319,2387–2442 |
| 0C | .7 cancel picture stop, .5 hold, .3 sync, .2 blank, .1 memory, .0 field | R:1953–1995,2717–2776 |
| 0D–0F | Digital route/source, analog route/mute, digital level respectively | D:203–254 |
| 19, 1A, 1B | Possible near-black key (inactive), graphics weight, backdrop weight | R:2113–2161,3282–3298 |
| 1E, 1F | Analog attenuation control and value | R:2182–2247 |

See [drive](ld-drive.md) for mode, timing and stop tables and
[overlay and audio](overlay-audio.md) for the full mix.

**Mechanism requests** (R:1392–1519,2321–2332, D:538–596). 1 opens
and ejects, 2 closes and stops, 3 unloads and stops. All three reset the
seek destination to track-relative zero. From states ≤3, 4 and 5 insert
and seek track 1 paused, resetting that destination. 4 stays loaded and
paused, 5 enters running state with requested pause and possible seek
(25 to play, 35 to pause). Repeating load 4 from ≥4 gives O09=10.
Requests 0 and 7 leave the current mechanism state unchanged. They
send pause/play to the drive only with media present in state 5.
Without media, 4/5/7 give O09=12 and 0 gives O09=00. Invalid requests
give 10 or 12 if empty.

**Pause before the media check** (R:1375–1406,1493–1512,589–620,
3056–3066, **single-source (ares)**). A transition of I02.4 with
request 0, 5 or 7 updates both current and requested pause before
checking for a disc. Thus I02=10 requests 0 while the closed empty
mechanism stays in state 2. Once the reporting delay expires, O06
reads 12. Clearing I02.4 with I02=00 returns O06 to 02.

### 4. Live outputs

Here “present” means a connected disc with digital stream, “loaded”
means present in state ≥4, “running” means present in state 5, even
during pause. Use actual mechanism state for these tests, independently
of O06 reporting delay (D:695–712, R:419–495,684–687,939–1046).

| O | Meaning | Pin |
|---|---|---|
| 00, 01 | 00 has .7 high, .6 low, .0 live I00.0, bits 5–1 retained. 01 fixed 80. | R:369–399 |
| 02 | Open 00, empty 10, CD 20, LD 80 before load then C5 CAV or C6 CLV | R:400–429 |
| 03 | Zero open, retained in 2/3. From 4, .3 present and 7–6 LD side (1 for side ≤1, else 2, non-LD 0). | R:430–466 |
| 04 | Low nibble loaded LD audio C or data E, loaded CD 2, otherwise 0. .5 high except loaded LD. .7 mirrors I0D.4 unless a CD is present and closed, then zero. | R:467–495 |
| 05 | Remote idle 7F | R:496–541 |
| 06 | 3–0 reported state, .7 busy, .5 seeking, .4 current or requested pause | R:542–620 |
| 07 | Effective mode, direction and rate, 20 at stop or still | R:621–662 |
| 08 | .7 running LD, .6 present CD from 2 or LD from 4, .0 loaded | R:663–687 |
| 09 | Flags .4/.1/.0. 00 clear, 10/11/12 errors above, 01 VBI stop, 03 programmed stop | R:688–742,2557–2571,2780–2796 |
| 0A–0F, 10 | Live I06–0B then I05, even when saved target differs | R:743–807 |
| 11–14 | TOC control and three BCD fields below | R:808–927, D:633–680 |
| 15 | BCD current track running, 01 present and closed before run, otherwise zero | R:928–946 |
| 16–19 | Zero unless running. BCD CAV one-based picture high to low then 00, CLV H:M:S:F, CD fixed 01 then track-relative MSF | R:947–1046, D:660–665 |
| 1A–1F | Chapter (00 becomes FF), fraction (CAV 00), seconds, minutes, hours (low nibble, CD zero), flag 01. CAV places low/middle/high digits at 1C–1E. Cancel fills 1A–1E with FF and leaves 01, consumption fills FF and clears 1F. | R:2257–2282,2557–2571 |

**O06** (R:185–209,243–249,589–620,2574–2584). An evaluation is a live,
unfrozen O06 read without a write echo, or the snapshot on the rising
edge of I00.6. Echo-served and frozen reads do not count.
The snapshot evaluates O06 once even if an echo is pending. On a state
mismatch start a ten-count delay. Ten evaluations show busy and the old
nibble. The eleventh publishes the then-current state. A reported 5
additionally sets .7 and .5 while seeking or playing before the first
post-seek picture update. A stop indication alone need not set .4.

**I05 → O11–14** (R:835–927,1699). 00 gives current control in the high
nibble with low nibble 1, then absolute MSF. An ordinary valid track
gives its control and index 1 MSF. Above track count O11 is zero and
the fields are FF except A0/B0 (first track, count, 00), A1/B1 (lead-out
MSF) and FF (current MSF if tracks exist). The pin compares against
count even when the first track differs from 1.

**Empty tray, I05=00** (R:835–842,1699,3062, D:538–542,565–571,
633–635,645–647,674–680,714–724, pin `nall/nall/cd/session.hpp:94–98,149–154`,
**single-source (ares)**). Live O11 reads **F1**. Selector zero passes
the above-count check and queries track slot zero. Its default control
nibble is F, and the pin supplies 1 in the low nibble even without a
valid track. This value does not establish that a disc is present.

### 5. Reset and recognition

Main writes word `$FF00` to `$A12002`, then bytes `03,02,00` to
`$A12001` (Sega Mega-CD Hardware Manual pp. 56–57, **official**,
[gate array reset](../../../crates/top-core/src/mcd/gate.rs)). The pin tests the gate state
and the incoming byte. It does not require a history of 03 then 02
(pin `io-external.cpp:72–119`, `io-internal.cpp:206–214`, D:714–726,
R:3018–3083).

- **Before the write**, bus request is asserted, run is clear, PRG RAM
  protection is FF, the bank is zero and the Word RAM switch request
  is set. This sticky latch is set by any low-lane write at `$A12002`
  with bit 1 clear. Writing bit 1 set leaves the latch unchanged. A Sub
  write at `$FF8002` that changes the bank select bit clears it.
- **The incoming write** selects the low lane at `$A12000` (byte
  `$A12001`) and has bits 1–0 clear.
- **On match**, skip that write's ordinary SRES/SBRQ update and reset
  CDD first, then the PAC.

Both resets here clear I00–0B, staged and output images, echoes, freeze
flags, errors, pause, seek/stop state, rate/direction, delays and TOC
selection. Start closed (2), CDD clock enabled and banks **live despite
I00 reading 00**. Cold initialization also clears I0C–1F except I1A–1D
= FF and invalidates stored video. Forced gate reset preserves live
I0C–1F and does not perform that video clear. Separate gain latches are
not explicitly reset there (R:3018–3083, pin `mcd.cpp:194–226`).

Plan D7 admits all four PAC BIOS hashes in P0 §6,
preferring US 1.04 and JP 1.02. Player identification and spin-up
(Pioneer ARP2757 pp. 95, 98, 104, **official**) do not establish which
sectors each firmware accepts. Do not equate host metadata or O04=E
in the low nibble with Sega recognition (U-0862).

## Divergences

- Nemesis L:26–43,64–82 (**single-source**, P0 §2) reports even reads
  51 and hangs outside `$FDFE40–BF`. BlastEm@5a2d25d46828
  `segacd.c:1540–1585` (**single-source**) stubs the handshake and reads
  FFFF on words. Follow §1 pending probes.
- Pioneer ARP2757 p. 99 figs. 8-14/15 (**official**) gives ten status
  nibbles including the previous reply, then ten request nibbles, about
  13.3 ms playing CD, 16.6 ms playing LD and 20 ms otherwise. Neither
  read-count approximation derives from this link. R:409–428 also omits
  intermediate disc-type states reported in the author's notes.

## Open questions

- [U-0860](../../unknowns/U-0860-mld-decode.md) — lanes and aliases
- [U-0861](../../unknowns/U-0861-mld-link.md) — link, status and IRQ timing
- [U-0862](../../unknowns/U-0862-mld-recognition.md) — firmware acceptance
- [U-0863](../../unknowns/U-0863-mld-reset.md) — reset and revision differences

## Test expectations

**Single-source (ares), §§1–5.** With an empty tray expect O00/01/02 =
80/80/10 and O06 = 80 ten times then 02. With I05=00 expect O11=F1.
Write I02=10 then 00 and expect live O06=12 then 02, with O09=00
after each write. Write I04 through an alias,
read the aligned word and verify an even write and an even read of O06
have no effect. Sentinel Word RAM survives only the PAC select. Stage
I00=01 then commit C1. Frozen O00 still reads 80, release with 81 gives
81. From cold reset write O06=55 live, then snapshot. Expect five reads
of 55 followed by frozen 80 for any number of reads. Release the snapshot.
Expect nine more busy reads before 02. Also reset mid-echo. Compare
cold and forced reset after setting hold and both weights. **Plan C1**
tests the empty player screen separately from direct Sub register tests.
