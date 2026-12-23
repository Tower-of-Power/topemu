// SPDX-License-Identifier: MPL-2.0
//! Mega LD `LaserDisc` transport and stops (PD6103A drive model).
//!
//! # Used in
//!
//! Mega LD (`LaserActive` with the Sega PAC). Register names and hex values
//! follow `top_mld::bridge`; picture/VBI inputs come from the MMI reader
//! (`top-content` `mmi` module); field acceptance and the mix are in
//! `top_mld::video` and `top_mld::audio`. Inclusive ranges assign
//! single-source (ares) \[1] unless marked otherwise.
//!
//! # Overview
//!
//! One cursor serves both the digital CD stream and the analog `LaserDisc`
//! picture: a signed sector (LBA) plus a stereo-pair offset 0–587. Playing
//! consumes one 44,100 Hz pair period per tick, including data tracks; only
//! an audio track supplies a digital pair. At 588 periods one movement
//! resolves, the pair offset resets on an in-track landing, and track,
//! picture and stops are re-evaluated. A repeated sector still consumes 588
//! periods. Paused and seeking states do not consume them. Muting or
//! dropping host sound or pictures cannot gate these events \[1]\[2]\[3]
//! (`cdd.cpp:59–190`, `mcd.cpp:161–182,194–195`). All times below are Drive
//! edges unless stated.
//!
//! ```text
//! Quantity                    Value
//! Pairs per sector period     588 (225,792 Drive edges; 384 per pair)
//! Reference CDD service       every 434 groups of 384 clocks at 12.5 MHz
//!                             = 166,656 clocks, about 75.0048 Hz
//! Field rate (official)       60,000/1001 fields/s; 30,000/1001 pictures/s
//! Sectors per second at 1x    75 (588 pairs per sector)
//! ```
//!
//! # Register / port map
//!
//! ```text
//! ABA/LBA     ABA = LBA + 150. Zero-based CAV picture index for
//!             nonnegative ABA: round(ABA x 400/1001); reported CAV picture
//!             is that index + 1. CLV O16-19 decompose the one-based number
//!             in nominal 30ths. No VBI renumbering.
//!             ABA:      0  1  2  4  6  7  150 151 152
//!             CAV pic:  1  1  2  3  3  4  61  61  62
//! I03 high    0 play (+1/sector) | 1 skip forward (+1, display divisor)
//!             2 step (periods per +-1) | 3 scan (signed stride magnitude)
//! I03 low     skip divisor / step periods / scan stride; .3 reverse
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Reference service.** The pin services CDD every 434 groups of 384
//!    clocks at 12.5 MHz (166,656 clocks, about 75.0048 Hz). The divider
//!    rolls over even with host clock disabled, but service then does
//!    nothing. When enabled, deliver a pending CDD reply interrupt first.
//!    If playing, sample the **current** sector for subcode and its
//!    interrupt. On data only, present that sector to CDC, subject to
//!    decoder enable; the pin synthesizes a Mode 1 BCD header, raises
//!    decoder pending and buffers data if write request is set. Service
//!    never increments the PAC cursor. A coincident service observes
//!    position before the pair tick in the pin \[1][2][3]
//!    (`mcd.cpp:119–147,161–182,194–195`, `cdd.cpp:12–55,302–327`,
//!    `cdc.cpp:1–44`).
//! 2. **Tower delivery contract** (project choice, ADR-0017 \[8]). Keep the
//!    pin's service count for seek dwell. For stream delivery use the exact
//!    drive grid: 384 edges per pair, 225,792 per sector period. At the
//!    start of a playing sector period latch the side and ABA for subcode
//!    and, on data tracks, the whole CDC delivery. Byte `i` of 2,352 arrives
//!    at offset `96i` edges, starting at zero; byte 2351 is at 225,696. The
//!    last byte cannot move the head. Finish the pair periods before
//!    choosing the next sector. A repeated sector creates a fresh delivery.
//!    A seek or eject invalidates unfinished old delivery. Do not also
//!    inject the pin's instantaneous block on a CDD service. Use the Mega CD
//!    drive and gate array (`crates/top-mcd/src/cdd.rs`,
//!    `crates/top-core/src/mcd/gate.rs`) for CDC registers, transfer, DMA and
//!    interrupt masking (CDD level 4, CDC 5, subcode 6); the LD contract
//!    supplies the sector and schedule. Do not run an additional ordinary
//!    data-track advance or CD-DA cursor. The pin's approximate service
//!    period can sample the same sector twice even at 1x; count service
//!    edges separately from changes of LBA in reference comparisons.
//! 3. **PAC interrupt timing** (same project contract). At each playing
//!    sector start on the drive grid, publish the latched subcode and
//!    request IRQ6 once, on audio and data alike. Request IRQ4 for a pending
//!    CDD reply on the next enabled service tick, even without a playing
//!    sector. The pin places both on service ticks \[1][2]
//!    (`cdd.cpp:12–55,302–327`). If the two schedules coincide, process the
//!    pending reply first, then the sector publication. These are source
//!    requests before gate masking. Test: offset the CDD service tick from
//!    sector start with a reply pending; IRQ4 only at service, IRQ6 only at
//!    the playing sector start; coincident deadlines give one request per
//!    source.
//! 4. **Player model.** One sector per 588 pairs gives 75 sectors/s at 1x.
//!    The pin derives pictures from whole sectors, presents them at VDP
//!    raster boundaries and can repeat or select fields \[1][3]
//!    (`megald.cpp:2494–2523,3121–3151`, `cdd.cpp:176–190`,
//!    `mcd.hpp:469–478`). Neither a field nor the physical control exchange
//!    (Pioneer ARP2757 p. 99, official \[4]) advances ABA. Field cadence is
//!    official: 60,000/1001 fields/s, two fields per picture, hence
//!    30,000/1001 pictures/s \[5][6]. See field selection in
//!    `top_mld::video`.
//! 5. **Address conversion** \[1][2][7] (`session.hpp:12–78`,
//!    `megald.cpp:947–1046,2445–2523,2574–2604,2801–2813`,
//!    `cdd.cpp:649–689`). ABA = LBA + 150. Use nearest integer, ties away
//!    from zero, for the pin's rounding convention. For nonnegative ABA the
//!    zero-based picture index is `round(ABA × 400/1001)`. Add one for the
//!    reported CAV picture, or decompose that **one-based** number in
//!    nominal 30ths for CLV O16–19. A seek to a picture selects a
//!    representative sector, so the inverse need not return the original
//!    ABA. For negative ABA, readback uses index zero; the lead-in lookup
//!    uses `−round(ABA × 400/1001) − 1`, capped at its last index (this can
//!    give −1 at ABA −1). At or beyond the active count subtract that count
//!    and cap at the last lead-out picture. Profile safeguard (plan C2b,
//!    U-0865) treats negative indices and absent regions as no picture,
//!    never an out-of-range fetch; the mapping alone does not force the
//!    mechanism to traverse these regions.
//! 6. **QON order.** For B lead-in and A active pictures, region-local index
//!    `k` maps to zero-based QON index `k` in lead-in, `B + k` in active and
//!    `B + A + k` in lead-out. Lead-in index zero selects the **first**
//!    stored lead-in picture; the pin does not reverse the index a second
//!    time when looking up the record \[1]
//!    (`megald.cpp:95–117,2584–2596,2801–2813`).
//! 7. **Seek target decode** \[1][2]
//!    (`megald.cpp:1822–1952,2321–2487`, `cdd.cpp:599–631`). For an LD with a
//!    digital stream read BCD bytes, most significant first. Trigger,
//!    staging and failure flags are in `top_mld::bridge` §§2–3.
//!
//!    ```text
//!    I06 low 3 bits   Destination
//!    00, 04           reuse saved destination
//!    01               I07 digital track index 1 LBA plus I09-0B in M:S:F
//!                     (4,500M + 75S + F sectors)
//!    05               same track start without offset
//!    02               absolute digital M:S:F in I09-0B gives ABA;
//!                     subtract 150 once for LBA
//!    06 CAV           I08-0A form picture p;
//!                     ABA = round((max(1,p) - 1) x 1001/400)
//!    06 CLV           I08 low nibble then I09-0B give H:M:S:F; count nominal
//!                     30-frame seconds, multiply by 1001/400, round to ABA
//!                     (no subtraction of one)
//!    03, 07           program or cancel a stop, keeping the previous seek
//!                     destination (note 11)
//!    ```
//!
//!    Track 00 passes LD range validation as first track but the retained
//!    number remains zero; the later relative seek rejects it when the first
//!    track is 1 \[1][2] (`megald.cpp:2387–2404,2459–2463`,
//!    `cdd.cpp:604–614`). Use explicit 01 for normal tests. CLV 00:00:01:00
//!    targets ABA 75 and reads back 00:00:01:01. CAV 61 targets ABA 150.
//!    Chapter precedence is unknown (U-0865).
//! 8. **Seek latency (approximation only)** \[1][2][3][7]
//!    (`cdd.cpp:12–55,292–300,583–631`, `session.hpp:371–398`,
//!    `mcd.hpp:364–370`). Let `L` be the signed lead-in LBA decoded from the
//!    session; for LBA `x` the dimensionless CD radial position is
//!    `r(x) = sqrt(24² + (58² − 24²) × (x + L) / 344250) / 34` — the sign is
//!    intentional. In the pin a first valid lead-in Q at record zero gives
//!    `L = −7350`. Use `floor(20 + 10 × |r(old) − r(target)|)` enabled
//!    service ticks. Restart the 434-group count, install target sector and
//!    pair zero immediately, and update track if in range. Seeking ends on
//!    the last tick, entering the requested play/pause state. Play/pause
//!    during a seek changes that destination state. No data service on the
//!    transition tick. Even zero distance costs 20 ticks (about 267 ms). A
//!    seek request resets the picture-skip base. The first subsequent
//!    in-track movement clears the extra seek indication even when it
//!    repeats the picture \[1] (`megald.cpp:610–619,2445–2452,2574–2611`).
//! 9. **Movement (I03).** Bit 3 selects reverse for step and scan. Each
//!    column below is the effect of bits 2–0 at a 588-pair boundary. A skip
//!    divisor counts **picture changes**, a slow-step divisor counts
//!    **sector periods**, scan entries are **sectors per period** \[1][2]
//!    (`megald.cpp:1599–1658,2574–2678`, `cdd.cpp:59–174`).
//!
//!    ```text
//!    High nibble/rate   0     1       2   3   4   5   6   7
//!    0 play, forward    +1    +1      +1  +1  +1  +1  +1  +1
//!    1 skip, forward +1 1     special 2   4   8   16  30  90 (display divisor)
//!    2 step, per +-1    still single  2   4   8   16  30  90 (periods)
//!    3 scan, stride mag 1     2       3   8   14  20  1*  1*  (sectors/period)
//!    ```
//!
//!    - Play reports speed zero. Skip starts forward, admits the first
//!      post-seek picture and uses a new base when its divisor changes or
//!      the base index is zero; otherwise admit differences divisible by
//!      that divisor. Rate 1 toggles the direction indication on new
//!      candidates but the pin's divisor −1 discards none. A trigger resets
//!      its base.
//!    - Still cycles the same sector. Single step advances until the
//!      candidate differs from the stored picture/region, then returns to
//!      still (O07=20) before stop tests; I00.0 can retrigger it. Slow step
//!      counts from zero after movement, with no stride until the threshold.
//!      Mode 2 silences disc sound \[2] (`cdd.cpp:275–279`).
//!    - *Search* (6/7) reports 6; the pin leaves a unit stride signed by
//!      direction. Its notes suggest a burst and jump instead (note 14).
//!    - Only an in-track landing updates track, sector, picture and
//!      comparator. A miss enters lead-in for negative proposed LBA,
//!      lead-out otherwise, without installing that LBA. Do not index the
//!      TOC by a lead marker. The pin writes A0/AA into a seven-bit track
//!      field \[1][2]\[3] (`cdd.cpp:167–173`, `mcd.hpp:371`). Physical
//!      boundary reports remain U-0865.
//! 10. **Stop programming** \[1][2]
//!     (`megald.cpp:1837–1848,1942–1951,2257–2319,2508–2523`,
//!     `cdd.cpp:682–689`). Enter 03/07 or change a parameter there,
//!     regardless of seek enable. The pin uses **disc format** for either
//!     selector. Mask I08 to its low nibble for LD stops. I07 is reported
//!     but does not override the time. CAV picture `p` gives
//!     `ABA = round((p − 1) × 1001/400)` with no seek clamp, so `p = 0`
//!     gives ABA −3. CLV uses the video-time conversion of note 7. CD uses
//!     absolute M:S:F directly as `ABA = 4,500M + 75S + F` without
//!     subtracting 150 (e.g. 00:02:00 stops at ABA 150). I07=FF disables the
//!     comparator. Changing repeat alone does not program a fresh address.
//!     Reprogramming a stop while already stopped can call the stop action
//!     immediately. See O1A–1F readback in `top_mld::bridge`.
//! 11. **Landing order** \[1][2] (`cdd.cpp:152–164`,
//!     `megald.cpp:2525–2572,2574–2800`). These events are guest-visible
//!     even with host video off: (1) qualify the picture — unchanged
//!     candidates (except still), skipped pictures, an already latched hold
//!     or LD blank can return before VBI; current step speed is resolved
//!     before testing stops. (2) On a newly accepted CAV picture with
//!     I0C.7 clear, check both fields in the VBI table (see `top_mld::video`
//!     and the MMI reader header), regardless of displayed field: either
//!     `$82CFFF` pauses CDD, marks stopped, sets O07=20 and O09=01 and
//!     disables the programmed comparator without rewriting O1A–1F; a
//!     subsequent cancel bit alone does not resume. (3) If still armed, test
//!     **equality** with the landed ABA even when no picture was accepted —
//!     a scan can jump over it. I06.7 **at the hit** requests a seek to the
//!     retained start, leaving the comparator armed; otherwise pause, mark
//!     stopped, set O07=20 and O09=03, disarm and consume the stop display.
//!     Thus a coincident eligible VBI hit wins. Neither stop acts in still
//!     or single step; slow step is eligible. Stopped is distinct from I02
//!     pause: an effective I00.0 edge can clear the indication and resume
//!     unless pause is requested, and can seek again if armed; a changed
//!     valid I03 can also release stop \[1]
//!     (`megald.cpp:1184–1244,1455–1509,1599–1657`). Do not synthesize
//!     another hit just from a redraw.
//! 12. **Tray and side.** Guest open and host removal are distinct \[1][2][3]
//!     (`megald.cpp:5–55,149–183,1405–1472`, `cdd.cpp:538–581`,
//!     `mcd.cpp:78–111`, `mega-ld.cpp:12–121`): guest open reports 1 and
//!     ejects the session, while a host disconnect also drops the medium.
//!     Connect selects streams and a TOC, initializing the mechanism
//!     closed. There is no automatic command to play the opposite side. The
//!     pin clears its analog view on eject, so reopening without
//!     reconnecting does not prove analog recovery. Project policy extends
//!     tray events (`crates/top-content/src/disc/stream.rs`): record eject,
//!     insert/select by ordered side identity and close/load in emulated
//!     order, including order at equal timestamps. While detached, no old
//!     sector, VBI event or seek completion can arrive. Bind all streams to
//!     the new side together, require firmware load/play, and keep a held
//!     image identified with its original side. Never change side by merely
//!     crossing lead-out. Reset retention remains U-0863.
//! 13. **Tests (single-source (ares)).** Start playing at ABA 150 with
//!     picture 61 stored and phase zero: after 587 pairs expect 150, after
//!     588 expect 151, after 1,176 expect 152, on audio and data. Check each
//!     delivery's LBA, subcode IRQ, and data-only CDC payload and decoder
//!     IRQ separately. From that start, 21 lands still at 152, 22 yields
//!     150,151,151,152 and 33 yields 158,166,174 (pictures 64,67,71). Check
//!     exact and skipped programmed ABAs, simultaneous stops, cancel before
//!     versus after the VBI edge and a repeat across a seek. Replay mid-seek
//!     and eject mid-seek, with video and sound delivery off.
//! 14. **Divergences.** \[1] `megald.cpp:2534–2552` reports roughly
//!     130/250/500 ms dwell for 9/100/1,000-picture backward loops; these
//!     measure visible dwell, not the service countdown. \[2]
//!     `cdd.cpp:138–145` suggests 0.75 s play and a four-second jump.
//!     Pioneer ARP2757 p. 91 fig. 8-8 (official \[4]) describes clear scan
//!     with sync recovery, analog muted and digital −12 dB; its connection
//!     to I03 remains unknown. \[1] `megald.cpp:2601` appears to assign
//!     running state during a still test — exclude that side effect from
//!     the contract. \[1] `megald.cpp:2679–2716` describes latching while
//!     paused, but \[2] `cdd.cpp:152–190` only advances pictures during
//!     play; no measured rule for a paused seek follows. `BlastEm`'s standalone
//!     player has no comparable PAC path (single-source, `BlastEm`) \[9].
//!
//! # Known unknowns
//!
//! - [U-0864] — Latency, rates and search.
//! - [U-0865] — Chapters, boundaries and BCD.
//! - [U-0866] — Stop ordering and visible field.
//! - [U-0863] — Reset retention across tray/side events (see `top_mld::bridge`).
//!
//! # References
//!
//! 1. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/megald.cpp` (R). Inclusive ranges; single-source (ares).
//! 2. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/cdd.cpp` (D), same pin.
//! 3. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/mcd.cpp`, `cdc.cpp`, `mcd.hpp`, and
//!    `desktop-ui/emulator/mega-ld.cpp`, same pin.
//! 4. Pioneer, ARP2757
//!    pp. 91, 99 (official).
//! 5. ITU, [Recommendation BT.470-6, Table 1, system M](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.470-6-199811-S%21%21PDF-E.pdf#page=2)
//!    (official).
//! 6. SMPTE, [RP 2110-24:2023 §5.2](https://pub.smpte.org/latest/rp2110-24/rp2110-24-2023.pdf#page=6)
//!    (official).
//! 7. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `nall/nall/cd/session.hpp` (S), same pin.
//! 8. Tower of Power, [ADR-0017][adr17] (project delivery contract).
//! 9. Michael Pavone, `BlastEm` standalone `LaserDisc` player (single-source;
//!    no comparable PAC path).
//!
//! [adr17]: archived source
//! [U-0863]: archived source
//! [U-0864]: archived source
//! [U-0865]: archived source
//! [U-0866]: archived source

use top_state::pod_struct;
use top_time::DriveClock;

use crate::{LdFormat, LdSide};

// 434 * 384 clocks at 12.5 MHz, converted to the 16.9344 MHz Drive
// domain. Keep the fractional remainder rather than rounding every tick.
const SERVICE_WHOLE: u64 = 225_777;
const SERVICE_FRACTION: u16 = 8_583;
const SERVICE_DENOMINATOR: u16 = 15_625;
pub const LEAD_IN_LBA: i32 = -7350;
const DIVISORS: [u8; 8] = [1, 1, 2, 4, 8, 16, 30, 90];
const STRIDES: [i32; 8] = [1, 2, 3, 8, 14, 20, 1, 1];

/// A zero-based QON index paired with the side that owns it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub side: u32,
    pub index: u32,
    pub field: Option<bool>,
}
pod_struct!(Picture { 1 => side: u32, 2 => index: u32, 3 => field: Option<bool> });

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent transport and raster latches.
pub struct Transport {
    pub aba: i32,
    pub track: u8,
    pub pair: u16,
    pub next_pair: Option<u64>,
    pub stationary: Option<u64>,
    pub service: Option<u64>,
    service_fraction: u16,
    pub seek_left: u8,
    pub just_sought: bool,
    pub stopped: u8,
    pub mode: u8,
    pub target: Option<i32>,
    pub programmed: Option<i32>,
    pub delivery_side: Option<u32>,
    pub media_events: u64,
    pub picture: Option<Picture>,
    pub displayed: Option<Picture>,
    pub picture_at: Option<u64>,
    pub field_b: bool,
    pub raster_blank: bool,
    pub raster_at: Option<u64>,
    skip_base: Option<u32>,
    step_phase: u8,
    reverse_skip: bool,
    pub period_start: bool,
    pub analog_pair: [i16; 2],
    pub digital_pair: [i16; 2],
}
pod_struct!(Transport {
    1 => aba: i32, 2 => track: u8, 3 => pair: u16, 4 => next_pair: Option<u64>,
    5 => service: Option<u64>, 6 => seek_left: u8, 7 => just_sought: bool,
    8 => stopped: u8, 9 => mode: u8, 10 => target: Option<i32>, 11 => programmed: Option<i32>,
    12 => delivery_side: Option<u32>, 13 => media_events: u64, 14 => picture: Option<Picture>,
    15 => displayed: Option<Picture>, 16 => picture_at: Option<u64>, 17 => field_b: bool,
    18 => raster_blank: bool, 19 => skip_base: Option<u32>, 20 => step_phase: u8,
    21 => reverse_skip: bool, 22 => period_start: bool, 23 => analog_pair: [i16; 2], 24 => digital_pair: [i16; 2], 25 => raster_at: Option<u64>, 26 => service_fraction: u16, 27 => stationary: Option<u64>,
});

impl Transport {
    pub const COLD: Self = Self {
        aba: 0,
        track: 0,
        pair: 0,
        next_pair: None,
        stationary: None,
        service: Some(SERVICE_WHOLE + 1),
        service_fraction: SERVICE_FRACTION - 1,
        seek_left: 0,
        just_sought: false,
        stopped: 0,
        mode: 0,
        target: None,
        programmed: None,
        delivery_side: None,
        media_events: 0,
        picture: None,
        displayed: None,
        picture_at: None,
        field_b: false,
        raster_blank: true,
        raster_at: None,
        skip_base: None,
        step_phase: 0,
        reverse_skip: false,
        period_start: true,
        analog_pair: [0; 2],
        digital_pair: [0; 2],
    };

    pub fn valid(&self, sides: &[LdSide], selected: Option<u32>, mechanism: u8) -> bool {
        let side = selected.and_then(|i| sides.get(i as usize));
        let valid_picture = |p: Picture| {
            sides
                .get(p.side as usize)
                .is_some_and(|s| (p.index as usize) < s.vbi.pictures().len())
        };
        (LEAD_IN_LBA + 150..450_000).contains(&self.aba)
            && (self.track <= 99 || matches!(self.track, 0xa0 | 0xaa))
            && self.stationary.is_none_or(|edge| {
                mechanism >= 4 && side.is_some() && edge % DriveClock::SAMPLE_EDGES == 0
            })
            && self.pair < 588
            && self.step_phase < 90
            && self.mode >> 4 <= 3
            && self.target.is_none_or(|aba| (0..450_000).contains(&aba))
            // Even non-decimal nibbles pass through decimal(). Bound the
            // comparator by the largest CLV parameter word it can receive.
            && self.programmed.is_none_or(|aba| (-3..=video_aba(LdFormat::Clv, &[0xff;32], true)).contains(&aba))
            && self.seek_left < 40
            && self.service_fraction < SERVICE_DENOMINATOR
            && matches!(self.stopped, 0 | 1 | 3)
            && (self.seek_left == 0 || self.next_pair.is_none())
            && (self.seek_left == 0 && self.next_pair.is_none() || mechanism >= 4 && side.is_some())
            && (self.next_pair.is_none() || self.seek_left == 0 && self.stopped == 0)
            && (self.delivery_side.is_none() || self.delivery_side == selected && mechanism >= 4)
            && self.picture.is_none_or(valid_picture)
            && self.displayed.is_none_or(valid_picture)
            && (self.picture_at.is_none() || self.picture.is_some())
    }

    pub fn detach(&mut self, hold: bool) {
        self.aba = 0;
        self.track = 0;
        self.target = None;
        self.programmed = None;
        self.seek_left = 0;
        self.just_sought = false;
        self.stopped = 0;
        self.next_pair = None;
        self.delivery_side = None;
        self.period_start = true;
        self.pair = 0;
        self.stationary = None;
        self.analog_pair = [0; 2];
        self.digital_pair = [0; 2];
        self.reset_skip();
        if !hold {
            self.picture = None;
            self.picture_at = None;
        }
    }

    pub fn change_mode(&mut self, mode: u8) {
        self.mode = mode;
        self.stopped = 0;
        self.step_phase = 0;
        self.reverse_skip = false;
        self.reset_skip();
    }

    pub fn reset_skip(&mut self) {
        self.skip_base = None;
    }

    pub fn rate(&self) -> u8 {
        if self.stopped != 0 {
            return 0x20;
        }
        let rate = self.mode & 7;
        match self.mode >> 4 {
            0 => 0,
            1 => (self.mode & !8) | (u8::from(self.reverse_skip) << 3),
            2 if rate == 0 => 0x20,
            3 if rate >= 6 => (self.mode & !7) | 6,
            _ => self.mode,
        }
    }

    pub fn set_running(&mut self, running: bool, at: u64) {
        if running
            && self.seek_left == 0
            && self.stopped == 0
            && self.track <= 99
            && self.track != 0
        {
            if self.next_pair.is_none() {
                self.next_pair = at.checked_next_multiple_of(DriveClock::SAMPLE_EDGES);
            }
        } else {
            self.next_pair = None;
        }
    }

    pub fn seek(&mut self, side: &LdSide, aba: i32, at: u64) {
        self.seek_left = seek_ticks(self.aba, aba);
        self.aba = aba;
        self.track = landing_track(side, aba).unwrap_or(if aba < 150 { 0xa0 } else { 0xaa });
        self.restart_service(at);
        self.just_sought = true;
        // A seek moves the analog pickup even if playback stays paused.
        self.stationary = at.checked_next_multiple_of(DriveClock::SAMPLE_EDGES);
        self.digital_pair = [0; 2];
        self.next_pair = None;
        self.delivery_side = None;
        self.pair = 0;
        self.period_start = true;
        self.step_phase = 0;
        self.reset_skip();
    }

    pub fn restart_service(&mut self, edge: u64) {
        self.service_fraction = SERVICE_DENOMINATOR - 1;
        self.schedule_service(edge);
    }

    fn schedule_service(&mut self, edge: u64) {
        let phase = self.service_fraction + SERVICE_FRACTION;
        self.service_fraction = phase % SERVICE_DENOMINATOR;
        self.service = edge.checked_add(SERVICE_WHOLE + u64::from(phase / SERVICE_DENOMINATOR));
    }

    pub fn service(&mut self, enabled: bool, playing: bool, edge: u64) {
        self.schedule_service(edge);
        if enabled && self.seek_left != 0 {
            self.seek_left -= 1;
            if self.seek_left == 0 {
                // Starting on the next pair edge keeps this service tick free of data.
                self.set_running(playing, edge.saturating_add(DriveClock::SAMPLE_EDGES));
            }
        }
    }

    /// Returns true at pair zero of each playing sector, after resolving landing.
    pub fn tick_pair(&mut self, edge: u64) -> bool {
        self.next_pair = edge.checked_add(DriveClock::SAMPLE_EDGES);
        if core::mem::take(&mut self.period_start) {
            return true;
        }
        self.advance_pair()
    }

    /// Advance the shared 588-pair sector cursor on the board's pair clock.
    pub fn advance_pair(&mut self) -> bool {
        self.pair += 1;
        if self.pair < 588 {
            return false;
        }
        self.pair = 0;
        true
    }

    pub fn stride(&mut self) -> i32 {
        let rate = usize::from(self.mode & 7);
        let direction = if self.mode & 8 == 0 { 1 } else { -1 };
        match self.mode >> 4 {
            2 if rate == 0 => 0,
            2 if rate == 1 => direction,
            2 => {
                self.step_phase += 1;
                if self.step_phase < DIVISORS[rate] {
                    0
                } else {
                    self.step_phase = 0;
                    direction
                }
            }
            3 => direction * STRIDES[rate],
            _ => 1,
        }
    }

    pub fn qualifies(&mut self, index: u32) -> bool {
        if self.mode >> 4 != 1 {
            return true;
        }
        let rate = usize::from(self.mode & 7);
        let base = self.skip_base.filter(|base| *base != 0);
        if rate == 1 {
            self.reverse_skip = !self.reverse_skip;
        }
        self.skip_base = Some(base.unwrap_or(index));
        base.is_none_or(|base| base.abs_diff(index) % u32::from(DIVISORS[rate]) == 0)
    }
}

pub fn landing_track(side: &LdSide, aba: i32) -> Option<u8> {
    let aba = u32::try_from(aba)
        .ok()
        .filter(|&aba| aba < side.digital.lead_out())?;
    let track = side.digital.tracks().partition_point(|t| t.start <= aba);
    (track != 0).then(|| u8::try_from(track).expect("admitted TOC"))
}

pub fn reported_picture(aba: i32) -> u32 {
    u32::try_from(nearest(i64::from(aba.max(0)) * 400, 1001)).unwrap() + 1
}

pub fn picture(side: &LdSide, aba: i32) -> Option<u32> {
    let index = nearest(i64::from(aba) * 400, 1001);
    let regions = side.regions;
    if aba < 0 {
        let local = u32::try_from(-index - 1).ok()?;
        return Some(local.min(regions.lead_in.checked_sub(1)?));
    }
    let index = u32::try_from(index).ok()?;
    let boundary = regions.lead_in + regions.active;
    if index < regions.active {
        Some(regions.lead_in + index)
    } else {
        Some(boundary + (index - regions.active).min(regions.lead_out.checked_sub(1)?))
    }
}

fn nearest(num: i64, den: i64) -> i64 {
    num.signum() * ((num.abs() + den / 2) / den)
}

pub fn video_aba(format: LdFormat, input: &[u8; 32], stop: bool) -> i32 {
    let frame = match format {
        LdFormat::Cav => {
            let high = if stop { input[8] & 15 } else { input[8] };
            let value = decimal(high) * 10_000 + decimal(input[9]) * 100 + decimal(input[10]);
            if stop { value - 1 } else { value.max(1) - 1 }
        }
        LdFormat::Clv => {
            ((decimal(input[8] & 15) * 60 + decimal(input[9])) * 60 + decimal(input[10])) * 30
                + decimal(input[11])
        }
    };
    i32::try_from(nearest(i64::from(frame) * 1001, 400)).unwrap()
}

pub fn decimal(bcd: u8) -> i32 {
    i32::from((bcd >> 4) * 10 + (bcd & 15))
}

pub fn bcd(value: u32) -> u8 {
    let value = value % 100;
    u8::try_from((value / 10) * 16 + value % 10).unwrap()
}

pub fn msf(aba: u32) -> [u8; 3] {
    [bcd(aba / 4500), bcd(aba / 75 % 60), bcd(aba % 75)]
}

pub fn seek_ticks(old_aba: i32, target_aba: i32) -> u8 {
    // Fixed point floor(sqrt(radial square)) at 32 fractional bits.
    // The admitted ABI uses a normalized lead-in LBA of -7350 (§2).
    let radius = |aba: i32| {
        let square = 576 * 344_250 + (3364 - 576) * i64::from(aba - 150 + LEAD_IN_LBA);
        ((u128::try_from(square).unwrap() << 64) / 344_250).isqrt()
    };
    let delta = radius(old_aba).abs_diff(radius(target_aba));
    20 + u8::try_from(delta * 10 / (34 << 32_u32)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media::{
        ACTIVE, DIGITAL_END, LEAD_IN, LEAD_OUT, TRACK_TWO, encoded, encoded_file, side, sides,
    };
    use alloc::vec::Vec;
    use top_state::{Pod, StateError};

    const PAIR: u64 = DriveClock::SAMPLE_EDGES;
    /// Mechanism states from 4 up have a loaded disc (`Transport::valid`).
    const LOADED: u8 = 4;

    fn address(bytes: [u8; 4]) -> [u8; 32] {
        let mut input = [0; 32];
        input[8..12].copy_from_slice(&bytes);
        input
    }

    /// A transport playing at `aba`, with its seek already finished.
    fn playing(aba: i32) -> Transport {
        let mut t = Transport::COLD;
        t.seek(&side(LdFormat::Cav), aba, 0);
        while t.seek_left != 0 {
            t.service(true, true, t.service.unwrap());
        }
        t
    }

    /// One service tick or pair tick, whichever is due first.
    fn step(t: &mut Transport) -> bool {
        let service = t.service.unwrap();
        match t.next_pair {
            Some(edge) if edge < service => t.tick_pair(edge),
            _ => {
                t.service(true, true, service);
                false
            }
        }
    }

    #[test]
    fn cav_and_clv_addresses_follow_the_module_table() {
        for (aba, reported) in [
            (-1, 1),
            (0, 1),
            (1, 1),
            (2, 2),
            (4, 3),
            (6, 3),
            (7, 4),
            (150, 61),
            (151, 61),
            (152, 62),
        ] {
            assert_eq!(reported_picture(aba), reported, "ABA {aba}");
        }
        let cav = |bytes, stop| video_aba(LdFormat::Cav, &address(bytes), stop);
        let clv = |bytes, stop| video_aba(LdFormat::Clv, &address(bytes), stop);
        for stop in [false, true] {
            assert_eq!(cav([0, 0, 0x01, 0], stop), 0);
            assert_eq!(cav([0, 0, 0x61, 0], stop), 150);
            // 9,999 pictures after the first: 25,022.4975 sectors.
            assert_eq!(cav([0x01, 0, 0, 0], stop), 25_022);
            assert_eq!(clv([0, 0, 0x01, 0], stop), 75);
            // The high nibble of the hour is not part of the address.
            assert_eq!(clv([0xf1, 0, 0, 0], stop), 270_270);
        }
        // CLV 00:00:01:00 reads back as 00:00:01:01, one-based picture 31.
        assert_eq!(reported_picture(75), 31);
        // Every CAV picture seek must land on a sector of that same picture.
        for picture in 1..=54_000_u32 {
            let bytes = [bcd(picture / 10_000), bcd(picture / 100), bcd(picture), 0];
            assert_eq!(reported_picture(cav(bytes, false)), picture);
        }
    }

    #[test]
    fn a_seek_clamps_picture_zero_and_a_stop_does_not() {
        let zero = address([0; 4]);
        assert_eq!(video_aba(LdFormat::Cav, &zero, false), 0);
        assert_eq!(video_aba(LdFormat::Cav, &zero, true), -3);
        assert_eq!(video_aba(LdFormat::Clv, &zero, true), 0);
        // A CAV stop masks the high digit byte to its low nibble.
        let high = address([0xf1, 0, 0, 0]);
        assert_eq!(video_aba(LdFormat::Cav, &high, true), 25_022);
    }

    #[test]
    fn picture_lookup_caps_at_the_region_ends() {
        let mut side = side(LdFormat::Cav);
        let end = LEAD_IN + ACTIVE;
        for (aba, index) in [
            (-7200, Some(LEAD_IN - 1)),
            (-4, Some(1)),
            (-2, Some(0)),
            // The rounded address is zero here, which names no lead-in picture.
            (-1, None),
            (0, Some(LEAD_IN)),
            (150, Some(LEAD_IN + 60)),
            (183, Some(end - 1)),
            (184, Some(end)),
            (449_999, Some(end + LEAD_OUT - 1)),
        ] {
            assert_eq!(picture(&side, aba), index, "ABA {aba}");
        }
        // An absent region has no picture, instead of one out of range.
        side.regions.lead_in = 0;
        side.regions.lead_out = 0;
        assert_eq!(picture(&side, -4), None);
        assert_eq!(picture(&side, 183), Some(ACTIVE - 1));
        assert_eq!(picture(&side, 184), None);
    }

    #[test]
    fn landing_track_ends_at_the_track_and_disc_boundaries() {
        let side = side(LdFormat::Cav);
        let [two, end] = [TRACK_TWO, DIGITAL_END].map(|aba| i32::try_from(aba).unwrap());
        for (aba, track) in [
            (-1, None),
            (0, Some(1)),
            (two - 1, Some(1)),
            (two, Some(2)),
            (end - 1, Some(2)),
            (end, None),
        ] {
            assert_eq!(landing_track(&side, aba), track, "ABA {aba}");
        }
        assert_eq!(msf(4500 + 75 * 2 + 3), [0x01, 0x02, 0x03]);
    }

    #[test]
    fn seek_outside_the_tracks_does_not_start_playback() {
        for (aba, marker) in [(-1, 0xa0), (i32::try_from(DIGITAL_END).unwrap(), 0xaa)] {
            let t = playing(aba);
            assert_eq!((t.aba, t.track, t.seek_left), (aba, marker, 0));
            assert_eq!(t.next_pair, None);
            assert!(t.valid(&sides(), Some(0), LOADED));
        }
    }

    #[test]
    fn seek_latency_follows_the_radial_distance() {
        // Reference values come from the formula in quirk 8, not from the code.
        for (from, to, ticks) in [
            (0, 0, 20),
            (0, 150, 20),
            (0, 100_000, 24),
            (LEAD_IN_LBA + 150, 449_999, 32),
        ] {
            assert_eq!(seek_ticks(from, to), ticks, "{from} to {to}");
            assert_eq!(seek_ticks(to, from), ticks, "{to} to {from}");
        }
    }

    #[test]
    fn seek_counts_enabled_services_and_delivers_nothing_on_the_last() {
        let mut t = Transport::COLD;
        let at = 1000;
        t.seek(&side(LdFormat::Cav), 150, at);
        assert_eq!((t.aba, t.track, t.pair, t.seek_left), (150, 1, 0, 20));
        assert_eq!(t.stationary, Some(3 * PAIR));
        // Play during a seek changes the destination state only.
        t.set_running(true, at);
        assert_eq!(t.next_pair, None);
        // A stopped host clock keeps the divider running without progress.
        t.service(false, true, t.service.unwrap());
        assert_eq!(t.seek_left, 20);
        let mut last = 0;
        for left in (0..20).rev() {
            assert_eq!(t.next_pair, None);
            last = t.service.unwrap();
            t.service(true, true, last);
            assert_eq!(t.seek_left, left);
        }
        let first = t.next_pair.unwrap();
        assert!(first >= last + PAIR && first < last + 2 * PAIR);
        assert_eq!(first % PAIR, 0);

        // The same seek with pause requested ends without a pair clock.
        t.seek(&side(LdFormat::Cav), 150, first);
        while t.seek_left != 0 {
            t.service(true, false, t.service.unwrap());
        }
        assert_eq!(t.next_pair, None);
    }

    #[test]
    fn service_period_keeps_its_exact_fraction() {
        let mut t = Transport::COLD;
        t.restart_service(0);
        for _ in 1..SERVICE_DENOMINATOR {
            t.service(true, false, t.service.unwrap());
        }
        // 15,625 periods of 166,656 clocks at 12.5 MHz, on the 16.9344 MHz grid.
        assert_eq!(t.service, Some(166_656 * 21_168));
    }

    #[test]
    fn a_sector_lasts_588_pairs() {
        let mut t = playing(150);
        let first = t.next_pair.unwrap();
        assert!(t.tick_pair(first));
        for sector in 1..=2 {
            for _ in 0..587 {
                assert!(!t.tick_pair(t.next_pair.unwrap()));
            }
            assert!(t.tick_pair(t.next_pair.unwrap()));
            assert_eq!(t.pair, 0);
            assert_eq!(t.next_pair, Some(first + sector * 588 * PAIR + PAIR));
        }
    }

    #[test]
    fn rate_changes_move_the_pickup_as_the_mode_table_says() {
        let mut t = playing(150);
        let mut run = |mode, periods: usize| -> Vec<i32> {
            t.change_mode(mode);
            let mut aba = 150;
            (0..periods)
                .map(|_| {
                    aba += t.stride();
                    aba
                })
                .collect()
        };
        assert_eq!(run(0x00, 3), [151, 152, 153]);
        assert_eq!(run(0x1d, 3), [151, 152, 153]);
        assert_eq!(run(0x20, 3), [150, 150, 150]);
        assert_eq!(run(0x21, 2), [151, 152]);
        assert_eq!(run(0x22, 4), [150, 151, 151, 152]);
        assert_eq!(run(0x2a, 4), [150, 149, 149, 148]);
        assert_eq!(run(0x33, 3), [158, 166, 174]);
        for (rate, stride) in [1, 2, 3, 8, 14, 20, 1, 1].into_iter().enumerate() {
            let rate = u8::try_from(rate).unwrap();
            assert_eq!(run(0x30 | rate, 1), [150 + stride]);
            assert_eq!(run(0x38 | rate, 1), [150 - stride]);
        }
        // The slowest step moves on period 90. A rate change restarts the count.
        let slow = run(0x27, 90);
        assert_eq!((slow[88], slow[89]), (150, 151));
        run(0x27, 89);
        assert_eq!(run(0x22, 1), [150]);
    }

    #[test]
    fn skip_admits_multiples_of_its_divisor_from_a_fresh_base() {
        let mut t = Transport::COLD;
        let admitted = |t: &mut Transport, from: u32| -> Vec<u32> {
            (from..from + 9).filter(|&i| t.qualifies(i)).collect()
        };
        t.change_mode(0x13);
        assert_eq!(admitted(&mut t, 61), [61, 65, 69]);
        t.change_mode(0x12);
        assert_eq!(admitted(&mut t, 62), [62, 64, 66, 68, 70]);
        t.reset_skip();
        assert_eq!(admitted(&mut t, 63), [63, 65, 67, 69, 71]);
        // Index zero does not hold as a base: picture 1 becomes the next one.
        t.change_mode(0x13);
        assert_eq!(admitted(&mut t, 0), [0, 1, 5]);
        // Outside the skip mode every picture qualifies.
        t.change_mode(0x33);
        assert_eq!(admitted(&mut t, 0).len(), 9);
    }

    #[test]
    fn reported_rate_covers_stop_still_search_and_skip_direction() {
        let mut t = Transport::COLD;
        for (mode, reported) in [
            (0x05, 0x00),
            (0x13, 0x13),
            (0x20, 0x20),
            (0x28, 0x20),
            (0x2b, 0x2b),
            (0x35, 0x35),
            (0x37, 0x36),
            (0x3f, 0x3e),
        ] {
            t.change_mode(mode);
            assert_eq!(t.rate(), reported, "mode {mode:02x}");
        }
        t.change_mode(0x11);
        assert!(t.qualifies(61));
        assert_eq!(t.rate(), 0x19);
        assert!(t.qualifies(62));
        assert_eq!(t.rate(), 0x11);
        t.stopped = 3;
        assert_eq!(t.rate(), 0x20);
    }

    #[test]
    fn a_stop_holds_the_pair_clock_until_a_mode_change_releases_it() {
        let mut t = playing(150);
        t.stopped = 1;
        t.set_running(true, 0);
        assert_eq!(t.next_pair, None);
        t.change_mode(0x33);
        assert_eq!(t.stopped, 0);
        t.set_running(true, PAIR + 1);
        assert_eq!(t.next_pair, Some(2 * PAIR));
        // Play while already playing keeps the pair phase.
        t.set_running(true, 10 * PAIR);
        assert_eq!(t.next_pair, Some(2 * PAIR));
        t.set_running(false, 10 * PAIR);
        assert_eq!(t.next_pair, None);
    }

    #[test]
    fn detach_cancels_a_seek_and_keeps_only_a_held_picture() {
        let sides = sides();
        for hold in [false, true] {
            let mut t = Transport::COLD;
            t.seek(&sides[0], 300, 0);
            t.target = Some(300);
            t.programmed = Some(310);
            t.analog_pair = [1, 2];
            t.picture = Some(Picture::default());
            t.picture_at = Some(5);
            t.service(true, true, t.service.unwrap());
            assert!(t.seek_left > 0);

            t.detach(hold);
            assert_eq!((t.aba, t.track, t.pair, t.seek_left), (0, 0, 0, 0));
            assert_eq!((t.target, t.programmed), (None, None));
            assert_eq!((t.stationary, t.delivery_side), (None, None));
            assert_eq!((t.analog_pair, t.digital_pair), ([0; 2], [0; 2]));
            assert_eq!(t.picture.is_some(), hold);
            assert_eq!(t.picture_at.is_some(), hold);
            assert!(t.valid(&sides, None, 0));
            // No old seek completion arrives, and nothing plays without a disc.
            t.service(true, true, t.service.unwrap());
            t.set_running(true, 0);
            assert_eq!(t.next_pair, None);
        }
    }

    #[test]
    fn restore_continues_a_seek_and_a_slow_step() {
        let sides = sides();
        let mut seeking = Transport::COLD;
        seeking.seek(&sides[0], 300, 1000);
        seeking.change_mode(0x13);
        seeking.target = Some(300);
        for _ in 0..7 {
            seeking.service(true, true, seeking.service.unwrap());
        }
        let mut stepping = playing(150);
        stepping.change_mode(0x25);
        for _ in 0..1000 {
            if step(&mut stepping) {
                stepping.stride();
            }
        }
        assert_ne!((stepping.pair, stepping.step_phase), (0, 0));

        for saved in [seeking, stepping] {
            let (raw, file) = (encoded(&saved), encoded_file(&saved));
            let mut from_raw = Transport::COLD;
            from_raw.get(&mut raw.as_slice()).unwrap();
            let mut from_file = Transport::COLD;
            from_file.get_file(&mut file.as_slice()).unwrap();
            for mut restored in [from_raw, from_file] {
                assert!(restored.valid(&sides, Some(0), LOADED));
                assert_eq!(encoded(&restored), raw);
                let mut original = saved;
                for index in 0..12_000 {
                    let start = step(&mut original);
                    assert_eq!(step(&mut restored), start);
                    if start {
                        assert_eq!(restored.stride(), original.stride());
                        assert_eq!(restored.qualifies(index), original.qualifies(index));
                    }
                }
                assert!(original.next_pair.is_some());
                assert_eq!(encoded(&restored), encoded(&original));
            }
        }
    }

    #[test]
    fn a_truncated_restore_leaves_the_transport_unchanged() {
        let raw = encoded(&playing(150));
        let mut t = playing(300);
        let before = encoded(&t);
        assert_eq!(
            t.get(&mut &raw[..raw.len() - 1]),
            Err(StateError::Truncated)
        );
        assert_eq!(encoded(&t), before);
    }

    #[test]
    fn restore_validation_rejects_impossible_states() {
        let sides = sides();
        let base = playing(150);
        assert!(Transport::COLD.valid(&sides, None, 0));
        assert!(base.valid(&sides, Some(0), LOADED));
        // A moving pickup needs a loaded disc that exists.
        assert!(!base.valid(&sides, Some(0), LOADED - 1));
        assert!(!base.valid(&sides, None, LOADED));
        assert!(!base.valid(&sides, Some(1), LOADED));

        let picture = |side, index| {
            Some(Picture {
                side,
                index,
                field: None,
            })
        };
        let with = |change: &dyn Fn(&mut Transport)| {
            let mut t = base;
            change(&mut t);
            t.valid(&sides, Some(0), LOADED)
        };
        let count = LEAD_IN + ACTIVE + LEAD_OUT;
        let accepted: [&dyn Fn(&mut Transport); 7] = [
            &|t| t.aba = LEAD_IN_LBA + 150,
            &|t| t.aba = 449_999,
            &|t| t.pair = 587,
            &|t| t.mode = 0x3f,
            &|t| t.programmed = Some(-3),
            &|t| t.delivery_side = Some(0),
            &|t| t.picture = picture(0, count - 1),
        ];
        for (case, change) in accepted.into_iter().enumerate() {
            assert!(with(change), "accepted case {case}");
        }
        let rejected: [&dyn Fn(&mut Transport); 18] = [
            &|t| t.aba = LEAD_IN_LBA + 149,
            &|t| t.aba = 450_000,
            &|t| t.track = 100,
            &|t| t.pair = 588,
            &|t| t.step_phase = 90,
            &|t| t.mode = 0x40,
            &|t| t.target = Some(-1),
            &|t| t.target = Some(450_000),
            &|t| t.programmed = Some(-4),
            &|t| t.service_fraction = SERVICE_DENOMINATOR,
            &|t| t.stopped = 2,
            // Playing during a seek, or while stopped.
            &|t| t.seek_left = 1,
            &|t| t.stopped = 1,
            &|t| t.stationary = Some(PAIR + 1),
            &|t| t.delivery_side = Some(1),
            &|t| t.picture = picture(0, count),
            &|t| t.displayed = picture(1, 0),
            &|t| t.picture_at = Some(0),
        ];
        for (case, change) in rejected.into_iter().enumerate() {
            assert!(!with(change), "rejected case {case}");
        }
        // The countdown bound applies on its own, with the pair clock stopped.
        let mut t = base;
        t.next_pair = None;
        t.seek_left = 39;
        assert!(t.valid(&sides, Some(0), LOADED));
        t.seek_left = 40;
        assert!(!t.valid(&sides, Some(0), LOADED));
    }
}
