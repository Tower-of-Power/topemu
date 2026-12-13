// SPDX-License-Identifier: MPL-2.0
//! PD6103A player-interface bridge — the Sega PAC's `LaserDisc` register bank.
//!
//! # Used in
//!
//! Mega LD (`LaserActive` with the Sega PAC), PAC-S1 and PAC-S10 provisionally.
//! Pioneer ARP2779 p. 4 (official \[4]) separates LD control from the CD
//! interface on PAC-S10. Nemesis identifies the processor as PD6103A \[5]
//! (single-source). The contract modelled here is the register interface;
//! it does not expose a player CPU. Register indices and byte values are
//! hex, bit numbers and counts decimal. Ranges cited are inclusive and
//! assign single-source (ares) \[1]\[2]\[3] unless marked otherwise.
//!
//! # Overview
//!
//! The bridge stages Sub-CPU input writes, snapshots live outputs, commits
//! staged groups in a fixed order, and reports mechanism, transport and
//! stop state through 32 input (`I`) and 32 output (`O`) bytes. Transport
//! motion is in [`super::transport`]; picture/field acceptance and the
//! video mix are in [`super::video`]; disc-sound routing levels are in
//! [`super::audio`]. The Mega CD gate array owns the surrounding CD
//! banking, grants and local resets (`crates/top-core/src/mcd/gate.rs`).
//!
//! # Register / port map
//!
//! ```text
//! Select    Sub $FD0000-$FDFFFF on the 24-bit address before the 20-bit decode
//!           I[n] = $FDFE41 + 2n, O[n] = $FDFE81 + 2n, n = 00-1F
//!           A7: 0 = input, 1 = output. A5-A1 select the byte.
//!           A6 and A15-A8 alias.
//! Strobes   Neither/upper alone: read incoming bus, write ignored
//!           Lower alone (odd):   read/write register on D7-D0
//!           Both (aligned word): read $00rr, write D7-D0 once (D15-D8 ignored)
//! ```
//!
//! On a Sega PAC the select applies to reads, writes and deferred effects
//! alike, before the ordinary 20-bit decode; otherwise `$FDFE41` would land
//! at `$DFE41` in the 1M Word RAM window \[3] (`bus-internal.cpp:1–36,95–108`,
//! \[1] `megald.cpp:185–225`). `$0DFE41` and ordinary Mega CD aliases are
//! unchanged. The word-read zero extension is the pin's \[1]; electrical
//! drive on D15–D8 is unknown (U-0860). Main has no direct LD window \[3]
//! (`bus-external.cpp:1–88`, `io-external.cpp:1–160`); it can use the normal
//! command/status mailboxes at `$A12010–1F` and `$A12020–2F` and force reset
//! (§Reset below). Sub BIOS calls are a separate software interface \[5]
//! (`L:961–1077`, single-source, Nemesis).
//!
//! ```text
//! Input   Meaning
//! I00     .7 commit/live, .6 snapshot, .0 handshake trigger
//! I01     7-6 display mode: 0 game only, 1 overlay one disc source,
//!         2/3 overlay with field choice and two sources
//! I02     3-0 mechanism, .4 pause, .5 enable seek
//! I03     7-4 play/skip/step/scan (0-3), .3 direction, 2-0 rate
//! I04, 10-18, 1C-1D  stored, no active effect established
//! I05     TOC query selector (drives O11-O14)
//! I06     1-0 retain/relative/absolute/stop, .2 domain, .7 repeat at stop
//! I07-0B  BCD track/chapter, hours or high pair, minutes or middle pair,
//!         seconds or low pair, fraction. FF in I07 cancels a stop in stop mode
//! I0C     .7 cancel picture stop, .5 hold, .3 sync, .2 blank, .1 memory, .0 field
//! I0D-0F  digital route/source, analog route/mute, digital level
//! I19,1A,1B  possible near-black key (inactive), graphics weight, backdrop weight
//! I1E,1F  analog attenuation control and value
//! ```
//!
//! Input effects: \[1] `megald.cpp:233–323,1184–1245,1246–1305,1375–1519,
//! 1599–1666,1667–1700,1822–1952,1953–1995,2041–2112,2113–2161,2162–2181,
//! 2182–2256,2254,2257–2319,2321–2332,2334–2396,2536–2571,2717–2776,
//! 2730–2732,3162–3171`; \[2] `cdd.cpp:203–254`.
//!
//! ```text
//! Output  Meaning ("present" = connected disc with digital stream,
//!         "loaded" = present in state >=4, "running" = present in state 5)
//! O00-01  O00: .7 high, .6 low, .0 live I00.0, bits 5-1 retained. O01 fixed 80
//! O02     open 00, empty 10, CD 20, LD 80 before load then C5 CAV / C6 CLV
//! O03     zero open, retained in 2/3; from 4: .3 present, 7-6 LD side
//!         (1 for side <=1, else 2; non-LD 0)
//! O04     low nibble: loaded LD audio C or data E, loaded CD 2, else 0.
//!         .5 high except loaded LD. .7 mirrors I0D.4 unless a CD is
//!         present and closed, then zero
//! O05     remote idle 7F
//! O06     3-0 reported state, .7 busy, .5 seeking, .4 current/requested pause
//! O07     effective mode, direction and rate; 20 at stop or still
//! O08     .7 running LD, .6 present CD from 2 or LD from 4, .0 loaded
//! O09     flags .4/.1/.0: 00 clear, 10/11/12 errors, 01 VBI stop, 03 programmed stop
//! O0A-0F,10  live I06-0B then I05, even when the saved target differs
//! O11-14  TOC control and three BCD fields (I05 query, below)
//! O15     BCD current track running; 01 present and closed before run; else 0
//! O16-19  zero unless running: BCD CAV one-based picture high-to-low then 00,
//!         CLV H:M:S:F, CD fixed 01 then track-relative MSF
//! O1A-1F  chapter (00 becomes FF), fraction (CAV 00), seconds, minutes,
//!         hours (low nibble; CD zero), flag 01. CAV places low/middle/high
//!         digits at 1C-1E. Cancel fills 1A-1E with FF and leaves 01;
//!         consumption fills FF and clears 1F
//! ```
//!
//! Output evidence: \[1] `megald.cpp:369–742,743–1060,2257–2282,2557–2571`;
//! \[2] `cdd.cpp:633–680,660–665,695–712`.
//!
//! # Behaviour and quirks
//!
//! 1. **Input staging.** Writing I00.7 clear while live copies live `I` once;
//!    reads then see edits, including I00. Further writes with .7 clear retain
//!    staged edits. I01–18 wait for commit; I19–1F also take effect
//!    immediately. Setting .7 releases the group. I00.6 controls `O`
//!    independently, even during staging \[1] (`megald.cpp:185–217,233–323`).
//! 2. **Snapshot.** On the .6 rising sample all 32 live outputs are sampled
//!    **before** the new handshake or input commit; this evaluates O06 once.
//!    Holding .6 high retains that sample. Clearing it returns to live reads.
//!    No automatic refresh on another high write \[1] (`megald.cpp:233–254,
//!    355–369,589–620`).
//! 3. **Commit order.** On release the staged I00 includes the releasing byte:
//!    (a) copy I06–0B together and try to latch a target against the old
//!    mechanism if the selector specifies a destination; (b) apply I02
//!    (mechanism); (c) apply I03 (playback mode); (d) apply the staged bank
//!    in ascending order 00–1F (the I00.0 edge precedes I01 and I04 onward;
//!    I02 and I03 are inert repeats; compare I06–0B against pre-commit values
//!    for change effects); (e) process the releasing I00 write itself against
//!    the now-live I00 — its bit 0 already matches, so there is no second
//!    edge. Releasing an unchanged trigger does not itself seek. A deferred
//!    I02=25/35 on an already loaded drive needs the trigger for a fresh seek,
//!    whereas a newly loaded side can seek as part of that command \[1]
//!    (`megald.cpp:233–323,1184–1245,1375–1519,1599–1657,1822–1952,2254,
//!    2334–2396`).
//! 4. **Trigger.** Either change of effective I00.0 clears error and
//!    reached-stop indications. If armed, try the current target or reuse the
//!    saved destination in retain/stop mode. Retrigger a spent single step or
//!    reset the one-shot skip base. In state 5 reapply pause or play. A staged
//!    change that returns to the old bit has no edge \[1]
//!    (`megald.cpp:1184–1245`).
//! 5. **Live parameters.** In state 5 with seek enabled, a mode change to 05,
//!    02 or 06 or a direct I07–0B write in those modes can attempt an immediate
//!    seek. The pin evaluates a live I06 mode change before storing that byte,
//!    so the latch can still see the old selector; use staged vectors for
//!    unambiguous addresses. Latching requires media and both current and
//!    requested state 5. Invalid state or track sets O09=11. Stop programming
//!    is independent \[1] (`megald.cpp:1822–1952,2334–2382`). Transport target
//!    decoding is in [`super::transport`].
//! 6. **Output writes and echoes.** Live writes echo the whole byte on the next
//!    five reads of that index, ahead of even a snapshot. A frozen write edits
//!    its snapshot, preserving O00.7. In either case O00 bits 5–1 and all
//!    O1A–1F also update backing bytes. Editing the stop display does not
//!    program the comparator. These counts are reference approximations, with
//!    no established time equivalent (U-0861) \[1]
//!    (`megald.cpp:185–209,323–352,369–386,1047–1131`).
//! 7. **Mechanism requests (I02).** 1 opens and ejects, 2 closes and stops,
//!    3 unloads and stops; all three reset the seek destination to
//!    track-relative zero. From states ≤3, 4 and 5 insert and seek track 1
//!    paused, resetting that destination: 4 stays loaded and paused, 5 enters
//!    running state with requested pause and possible seek (25 to play, 35 to
//!    pause). Repeating load 4 from ≥4 gives O09=10. Requests 0 and 7 leave
//!    the mechanism state unchanged; they send pause/play to the drive only
//!    with media present in state 5. Without media, 4/5/7 give O09=12 and 0
//!    gives O09=00. Invalid requests give 10 or 12 if empty \[1]
//!    (`megald.cpp:1392–1519,2321–2332`); \[2] (`cdd.cpp:538–596`).
//! 8. **Pause before the media check.** A transition of I02.4 with request 0,
//!    5 or 7 updates both current and requested pause before checking for a
//!    disc. Thus I02=10 requests 0 while the closed empty mechanism stays in
//!    state 2; once the reporting delay expires O06 reads 12. Clearing I02.4
//!    with I02=00 returns O06 to 02 (single-source (ares) \[1]
//!    `megald.cpp:1375–1406,1493–1512,589–620,3056–3066`).
//! 9. **I02/I03 change rules.** Only changes in I02 bits 5–0 reissue and clear
//!    errors; a pause-bit transition updates the pause request with 0, 5 or
//!    7 \[1] (`megald.cpp:1375–1519`). I03: same byte inert; a changed valid
//!    mode clears stop and errors, an invalid mode sets O09=10 \[1]
//!    (`megald.cpp:1599–1657`). I05 decodes BCD below 99, otherwise literal,
//!    including 99 \[1] (`megald.cpp:1667–1700`).
//! 10. **O06 reporting delay.** An evaluation is a live, unfrozen O06 read
//!     without a write echo, or the snapshot on the rising edge of I00.6;
//!     echo-served and frozen reads do not count. The snapshot evaluates O06
//!     once even if an echo is pending. On a state mismatch a ten-count delay
//!     starts: ten evaluations show busy and the old nibble, the eleventh
//!     publishes the then-current state. A reported 5 additionally sets .7
//!     and .5 while seeking or playing before the first post-seek picture
//!     update. A stop indication alone need not set .4 \[1]
//!     (`megald.cpp:185–209,243–249,589–620,2574–2584`). Tests: empty tray
//!     O00/01/02 = 80/80/10 and O06 = 80 ten times then 02.
//! 11. **I05 → O11–14 TOC query.** 00 gives current control in the high nibble
//!     with low nibble 1, then absolute MSF. An ordinary valid track gives its
//!     control and index-1 MSF. Above track count O11 is zero and the fields
//!     are FF except A0/B0 (first track, count, 00), A1/B1 (lead-out MSF) and
//!     FF (current MSF if tracks exist). The pin compares against count even
//!     when the first track differs from 1 \[1] (`megald.cpp:835–927,1699`).
//!     Empty tray with I05=00: live O11 reads **F1** — selector zero passes
//!     the above-count check and queries track slot zero, whose default
//!     control nibble is F with the pin supplying 1 in the low nibble even
//!     without a valid track; this does not establish that a disc is present
//!     (single-source (ares) \[1]\[2]\[3] `megald.cpp:835–842,1699,3062`,
//!     `cdd.cpp:538–542,565–571,633–635,645–647,674–680,714–724`,
//!     `nall/nall/cd/session.hpp:94–98,149–154`).
//! 12. **Reset and recognition.** Main writes word `$FF00` to `$A12002`, then
//!     bytes `03,02,00` to `$A12001` (Sega Mega-CD Hardware Manual pp. 56–57,
//!     official \[7]; `crates/top-core/src/mcd/gate.rs`). The pin tests the gate
//!     state and the incoming byte; it does not require a history of 03 then
//!     02 \[3]. Before the write: bus request asserted, run clear, PRG RAM
//!     protection FF, bank zero, Word RAM switch request set — a sticky latch
//!     set by any low-lane write at `$A12002` with bit 1 clear (writing bit 1
//!     set leaves it unchanged; a Sub write at `$FF8002` that changes the bank
//!     select bit clears it). The incoming write selects the low lane at
//!     `$A12000` (byte `$A12001`) with bits 1–0 clear. On match, skip that
//!     write's ordinary SRES/SBRQ update and reset CDD first, then the PAC.
//!     Both resets clear I00–0B, staged and output images, echoes, freeze
//!     flags, errors, pause, seek/stop state, rate/direction, delays and TOC
//!     selection, and start closed (2) with CDD clock enabled and banks live
//!     despite I00 reading 00. Cold initialization also clears I0C–1F except
//!     I1A–1D = FF and invalidates stored video; forced gate reset preserves
//!     live I0C–1F and does not perform that video clear. Separate gain
//!     latches are not explicitly reset there \[1]\[2]\[3]
//!     (`megald.cpp:3018–3083`, `cdd.cpp:714–726`, `mcd.cpp:194–226`,
//!     `io-external.cpp:72–119`, `io-internal.cpp:206–214`). Player
//!     identification/spin-up (Pioneer ARP2757 pp. 95, 98, 104, official \[4])
//!     does not establish which sectors each PAC firmware accepts; do not
//!     equate host metadata or O04=E with Sega recognition (U-0862). Tests:
//!     write I02=10 then 00, expect live O06=12 then 02 with O09=00 after each
//!     write; stage I00=01 then commit C1; frozen O00 still reads 80, release
//!     with 81 gives 81; from cold reset write O06=55 live, then snapshot —
//!     five reads of 55 followed by frozen 80 for any number of reads; release
//!     the snapshot and expect nine more busy reads before 02; also reset
//!     mid-echo, and compare cold and forced reset after setting hold and
//!     both weights. Sentinel Word RAM survives only the PAC select; write via
//!     an alias, read the aligned word, and verify an even write and an even
//!     read of O06 have no effect.
//! 13. **Divergences.** Nemesis \[5] reports even reads 51 and hangs outside
//!     `$FDFE40–BF` (single-source). BlastEm@5a2d25d46828 \[6]
//!     (`segacd.c:1540–1585`, single-source) stubs the handshake and reads FFFF
//!     on words. Pioneer ARP2757 p. 99 figs. 8-14/15 (official \[4]) gives ten
//!     status nibbles including the previous reply, then ten request nibbles
//!     — about 13.3 ms playing CD, 16.6 ms playing LD and 20 ms otherwise;
//!     neither read-count approximation derives from this link. \[1]
//!     `megald.cpp:409–428` also omits intermediate disc-type states reported
//!     in the author's notes.
//!
//! # Known unknowns
//!
//! - [U-0860] — Lanes and aliases (D15–D8 drive, decode edges).
//! - [U-0861] — Link, status and IRQ timing (echo counts, ten-count delay).
//! - [U-0862] — Firmware acceptance of sectors per PAC BIOS.
//! - [U-0863] — Reset and revision differences (also tray/side retention).
//!
//! # References
//!
//! 1. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/megald.cpp` (R). Inclusive ranges; single-source (ares).
//! 2. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/cdd.cpp` (D), same pin.
//! 3. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/bus-internal.cpp`, `bus-external.cpp`, `io-external.cpp`,
//!    `io-internal.cpp`, `mcd.cpp`, and `nall/nall/cd/session.hpp`, same pin.
//! 4. Pioneer, ARP2779 p. 4 and ARP2757
//!    pp. 91, 95, 98, 99, 104 (official).
//! 5. Nemesis, Mega LD research notes P0 §§1–2 and `MegaLDRegEditor`
//!    (single-source, archived).
//! 6. Michael Pavone, [BlastEm at 5a2d25d46828](https://www.retrodev.com/repos/blastem/file/5a2d25d46828/segacd.c),
//!    `segacd.c:1540–1585` (single-source).
//! 7. Sega, Mega-CD Hardware Manual v1.0, pp. 56–57 (official).
//! 8. Tower of Power, [ADR-0017][adr17] and the Mega CD
//!    [gate array][gate] spec (project choices, not hardware claims).
//!
//! [adr17]: archived source
//! [gate]: archived source
//! [U-0860]: archived source
//! [U-0861]: archived source
//! [U-0862]: archived source
//! [U-0863]: archived source
use top_bus::CycleReq;
use top_state::pod_struct;
use top_time::Time;

use super::audio::Sound;
use super::transport::{
    Picture, bcd, decimal, landing_track, msf, picture, reported_picture, video_aba,
};
use super::{LdFormat, LdSide, Transport};

#[derive(Clone, Copy)]
pub(crate) struct Access<'a> {
    pub side: Option<&'a LdSide>,
    pub edge: u64,
    pub when: Time,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct VideoInput {
    picture: Option<Picture>,
    control: u8,
    mode: u8,
    weights: [u8; 2],
    paused: bool,
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent bridge latches.
pub(crate) struct Bridge {
    pub(super) input: [u8; 32],
    pub(crate) sound: Sound,
    staged: [u8; 32],
    frozen: [u8; 32],
    echo: [u8; 32],
    echo_left: [u8; 32],
    output_bits: [u8; 7],
    staging: bool,
    snapshot: bool,
    paused: bool,
    mechanism: u8,
    reported: u8,
    busy_left: u8,
    error: u8,
    pub(crate) word_switch: bool,
    pub(crate) transport: Transport,
    side_status: u8,
}

pod_struct!(Bridge {
    1 => input: [u8; 32], 2 => staged: [u8; 32], 3 => frozen: [u8; 32],
    4 => echo: [u8; 32], 5 => echo_left: [u8; 32], 6 => output_bits: [u8; 7],
    7 => staging: bool, 8 => snapshot: bool, 9 => paused: bool,
    10 => mechanism: u8 => 1..6, 11 => reported: u8 => 0..6, 12 => busy_left: u8 => 0..11,
    13 => error: u8, 14 => word_switch: bool, 15 => transport: Transport, 16 => side_status: u8, 17 => sound: Sound,
});

impl Default for Bridge {
    fn default() -> Self {
        Self::COLD
    }
}

impl Bridge {
    pub(crate) const TAG: [u8; 4] = *b"MLD ";
    pub(crate) const VERSION: u16 = 3;

    const COLD: Self = Self {
        input: {
            let mut input = [0; 32];
            input[0x1a] = 0xff;
            input[0x1b] = 0xff;
            input[0x1c] = 0xff;
            input[0x1d] = 0xff;
            input
        },
        sound: Sound::COLD,
        staged: [0; 32],
        frozen: [0; 32],
        echo: [0; 32],
        echo_left: [0; 32],
        output_bits: [0; 7],
        staging: false,
        snapshot: false,
        paused: false,
        mechanism: 2,
        reported: 0,
        busy_left: 0,
        error: 0,
        word_switch: false,
        transport: Transport::COLD,
        side_status: 0,
    };

    pub(crate) fn gate_reset(&mut self) {
        let old = *self;
        *self = Self::COLD;
        self.input[0x0c..].copy_from_slice(&old.input[0x0c..]);
        self.sound = old.sound;
        self.word_switch = old.word_switch;
        self.transport.media_events = old.transport.media_events;
        self.transport.picture = old.transport.picture;
        self.transport.picture_at = old.transport.picture_at;
        self.transport.displayed = old.transport.displayed;
        self.transport.field_b = old.transport.field_b;
        self.transport.raster_blank = old.transport.raster_blank;
        self.transport.raster_at = old.transport.raster_at;
    }

    pub(crate) fn tray_open(&self) -> bool {
        self.mechanism == 1
    }

    pub(crate) fn valid(&self, sides: &[LdSide], selected: Option<u32>) -> bool {
        matches!(self.mechanism, 1..=5)
            && self.reported <= 5
            && (self.side_status == 0 || !self.tray_open())
            && matches!(self.side_status, 0 | 0x48 | 0x88)
            && self.transport.valid(sides, selected, self.mechanism)
            && self.busy_left <= 10
            && self.echo_left.iter().all(|&count| count <= 5)
            && matches!(self.error, 0 | 0x10..=0x12)
            && self.output_bits[0] & !0x3e == 0
            && (!self.snapshot || self.frozen[0] & 0x80 != 0)
            && (!self.staging || self.staged[0] & 0x80 == 0)
    }

    /// The caller supplies incoming bus data in physical lanes. A word with
    /// both lanes asserted exposes the reference's zero-extended byte.
    #[cfg(test)]
    pub(crate) fn access(&mut self, req: &CycleReq, incoming: u16) -> u16 {
        self.access_at(
            req,
            incoming,
            Access {
                side: None,
                edge: 0,
                when: Time::drive(0),
            },
        )
    }

    pub(crate) fn access_at(&mut self, req: &CycleReq, incoming: u16, at: Access<'_>) -> u16 {
        if !req.strobes().1 {
            return incoming;
        }
        let index = ((req.addr >> 1) & 31) as usize;
        let output = req.addr & 0x80 != 0;
        if req.kind.is_write() {
            let byte = req.data.to_be_bytes()[3];
            if output {
                self.write_output(index, byte);
            } else {
                self.write_input(index, byte, at);
            }
            return incoming;
        }
        u16::from(if output {
            self.read_output(index, at.side)
        } else if self.staging {
            self.staged[index]
        } else {
            self.input[index]
        })
    }

    fn write_input(&mut self, index: usize, byte: u8, at: Access<'_>) {
        if index == 0 {
            self.write_control(byte, at);
        } else if self.staging && index < 0x19 {
            self.staged[index] = byte;
        } else {
            if self.staging {
                self.staged[index] = byte;
            }
            self.apply_input(index, byte, at);
        }
    }

    fn write_control(&mut self, byte: u8, at: Access<'_>) {
        let freeze = byte & 0x40 != 0;
        if freeze && !self.snapshot {
            for index in 0..32 {
                self.frozen[index] = self.live_output(index, at.side);
            }
        }
        self.snapshot = freeze;

        if byte & 0x80 == 0 {
            if !self.staging {
                self.staged = self.input;
                self.staging = true;
            }
            self.staged[0] = byte;
            return;
        }

        if self.staging {
            self.staged[0] = byte;
            self.staging = false;

            // Publish the target bank before mechanism and mode changes.
            // Relative and absolute targets require media in the old mechanism.
            let previous_target: [u8; 6] = self.input[6..=0x0b].try_into().unwrap();
            self.input[6..=0x0b].copy_from_slice(&self.staged[6..=0x0b]);
            if matches!(self.input[6] & 3, 1 | 2) {
                self.latch_target(at.side, self.staged[2]);
            }
            self.apply_input(2, self.staged[2], at);
            self.apply_input(3, self.staged[3], at);
            // I02/I03 are inert repeats. I00 observes the target bank before
            // individual parameters apply their post-commit effects.
            for index in 0..32 {
                let byte = self.staged[index];
                if (6..=0x0b).contains(&index) {
                    self.apply_input_change(index, previous_target[index - 6], byte, at, true);
                } else {
                    self.apply_input(index, byte, at);
                }
            }
        }
        self.apply_input(0, byte, at);
    }

    fn apply_input(&mut self, index: usize, byte: u8, at: Access<'_>) {
        let old = self.input[index];
        // The live selector arms a seek before the new selector is stored.
        if index == 6 && (old ^ byte) & 7 != 0 && matches!(byte & 7, 2 | 5 | 6) {
            self.seek_if_armed(at);
        }
        self.input[index] = byte;
        // I1E is itself a level write, even on an unchanged selector.
        if matches!(index, 0x1e | 0x1f) {
            self.sound.write(self.input[0x1e], index, byte);
        }
        self.apply_input_change(index, old, byte, at, false);
    }

    fn apply_input_change(
        &mut self,
        index: usize,
        old: u8,
        byte: u8,
        at: Access<'_>,
        staged: bool,
    ) {
        if old == byte {
            return;
        }
        match index {
            0 if (old ^ byte) & 1 != 0 => {
                self.error = 0;
                self.transport.stopped = 0;
                if self.input[3] & 0xf7 == 0x21 {
                    self.transport.change_mode(self.input[3]);
                }
                self.transport.reset_skip();
                self.seek_if_armed(at);
                self.transport.set_running(self.playing(), at.edge);
            }
            2 if (old ^ byte) & 0x3f != 0 => self.mechanism_request(old, byte, at),
            3 if byte >> 4 <= 3 => {
                self.error = 0;
                self.transport.change_mode(byte);
                self.transport.set_running(self.playing(), at.edge);
            }
            3 => self.error = 0x10,
            6..=0x0b if self.input[6] & 3 == 3 => {
                if index != 6 || (old ^ byte) & 7 != 0 {
                    self.program_stop(at);
                }
            }
            7..=0x0b if !staged && matches!(self.input[6] & 7, 2 | 5 | 6) => {
                self.seek_if_armed(at);
            }
            _ => {}
        }
    }

    fn mechanism_request(&mut self, old: u8, byte: u8, at: Access<'_>) {
        self.error = 0;
        let request = byte & 15;
        if (old ^ byte) & 0x10 != 0 && matches!(request, 0 | 5 | 7) {
            self.paused = byte & 0x10 != 0;
        }
        match request {
            1..=3 => self.set_tray_state(request),
            4 | 5 if at.side.is_some() => {
                if request == 4 && self.mechanism >= 4 {
                    self.error = 0x10;
                    return;
                }
                let loading = self.mechanism < 4;
                self.mechanism = request;
                let side = at.side.unwrap();
                self.side_status = if side.side <= 1 { 0x48 } else { 0x88 };
                self.paused = request == 4 || byte & 0x10 != 0;
                if loading {
                    self.transport.stopped = 0;
                    self.transport.target = None;
                    self.transport.seek(
                        side,
                        i32::try_from(side.digital.tracks()[0].index_one).unwrap(),
                        at.edge,
                    );
                    if request == 5 {
                        self.seek_if_armed(at);
                    }
                }
            }
            0 => {}
            7 if at.side.is_some() && self.mechanism != 1 => {}
            _ if at.side.is_none() || self.mechanism == 1 => self.error = 0x12,
            _ => self.error = 0x10,
        }
        self.transport.set_running(self.playing(), at.edge);
    }

    fn set_tray_state(&mut self, mechanism: u8) {
        self.mechanism = mechanism;
        self.paused = false;
        self.transport.detach(self.hold());
        if mechanism == 1 {
            self.side_status = 0;
        }
    }

    pub(crate) fn host_tray(&mut self, open: bool) {
        self.set_tray_state(if open { 1 } else { 2 });
        self.transport.media_events = self.transport.media_events.wrapping_add(1);
    }

    fn seek_if_armed(&mut self, at: Access<'_>) {
        if self.input[2] & 0x20 == 0 || self.mechanism != 5 {
            return;
        }
        if self.latch_target(at.side, self.input[2])
            && let Some(side) = at.side
        {
            self.seek_saved(side, at.edge);
        }
    }

    fn seek_saved(&mut self, side: &LdSide, at: u64) {
        let target = self
            .transport
            .target
            .unwrap_or(i32::try_from(side.digital.tracks()[0].index_one).unwrap());
        self.transport.seek(side, target, at);
    }

    fn latch_target(&mut self, side: Option<&LdSide>, request: u8) -> bool {
        let Some(side) = side.filter(|_| self.mechanism == 5 && request & 15 == 5) else {
            self.error = 0x11;
            return false;
        };
        let [m, s, f] = [9, 10, 11].map(|i| decimal(self.input[i]));
        let offset = m * 4500 + s * 75 + f;
        let target = match self.input[6] & 7 {
            1 | 5 => {
                let track = usize::try_from(decimal(self.input[7])).unwrap();
                let Some(track) = track
                    .checked_sub(1)
                    .and_then(|i| side.digital.tracks().get(i))
                else {
                    self.error = 0x11;
                    return false;
                };
                i32::try_from(track.index_one).unwrap()
                    + if self.input[6] & 7 == 1 { offset } else { 0 }
            }
            2 => offset,
            6 => video_aba(side.format, &self.input, false),
            _ => return true,
        };
        if !(0..450_000).contains(&target) {
            self.error = 0x11;
            return false;
        }
        self.transport.target = Some(target);
        true
    }

    fn program_stop(&mut self, at: Access<'_>) {
        let stop = &mut self.output_bits[1..];
        stop[5] = 1;
        if self.input[7] == 0xff {
            self.transport.programmed = None;
            stop[..5].fill(0xff);
            return;
        }
        let Some(side) = at.side else { return };
        stop[0] = if self.input[7] == 0 {
            0xff
        } else {
            self.input[7]
        };
        stop[1] = if side.format == LdFormat::Cav {
            0
        } else {
            self.input[11]
        };
        stop[2] = self.input[10];
        stop[3] = self.input[9];
        stop[4] = self.input[8] & 15;
        self.transport.programmed = Some(video_aba(side.format, &self.input, true));
        if self.transport.stopped != 0 {
            self.check_programmed(side, at.edge);
        }
    }

    pub(crate) fn deadline(&self) -> Option<u64> {
        self.transport
            .service
            .into_iter()
            .chain(self.transport.next_pair)
            .chain(self.transport.stationary)
            .min()
    }

    pub(crate) fn service(&mut self, clock: bool, edge: u64) {
        self.transport.service(clock, self.playing(), edge);
    }

    fn playing(&self) -> bool {
        self.mechanism == 5 && !self.paused && self.transport.stopped == 0
    }

    pub(crate) fn loaded(&self) -> bool {
        self.mechanism >= 4
    }

    pub(crate) fn hold(&self) -> bool {
        self.input[0x0c] & 0x20 != 0
    }

    pub(crate) fn video(&self) -> VideoInput {
        VideoInput {
            picture: self.transport.picture,
            control: self.input[0x0c],
            mode: self.input[1] >> 6,
            weights: [self.input[0x1a] >> 2, self.input[0x1b] >> 2],
            paused: self.paused,
        }
    }

    pub(crate) fn mix(&self, video: VideoInput, sides: &[LdSide]) -> super::LdMix {
        let p = &self.transport;
        super::LdMix {
            picture: p.displayed.map(|image| image.key(sides)),
            second: p
                .displayed
                .and_then(|image| image.field)
                .unwrap_or(p.field_b),
            mode: video.mode,
            graphics: video.weights[0],
            backdrop: video.weights[1],
            blank: p.raster_blank,
            hold: video.control & 0x20 != 0,
        }
    }

    pub(crate) fn prefetch_pictures(
        &self,
        sides: &[LdSide],
        selected: Option<u32>,
    ) -> [Option<super::PictureKey>; 3] {
        let mut keys = [None; 3];
        // I01[7:6] selects the picture mode and I0C.2 disables LD video
        // (crates/top-core/src/mld/video.rs notes 1-2). Neither case needs a disc picture.
        if self.input[1] >> 6 == 0 || self.input[0x0c] & 4 != 0 {
            return keys;
        }
        let mut transport = self.transport;
        keys[0] = transport.picture.map(|picture| picture.key(sides));
        let Some(index) = selected.filter(|_| !self.hold() || transport.picture.is_none()) else {
            return keys;
        };
        let side = &sides[index as usize];
        if transport.next_pair.is_none() {
            return keys;
        }
        // An NTSC field spans fewer than two sector periods. Reuse the
        // transport's stride and skip rules on a copy, including its phase.
        for slot in 1..keys.len() {
            if !core::mem::take(&mut transport.period_start) {
                transport.aba += transport.stride();
            }
            if landing_track(side, transport.aba).is_none() {
                break;
            }
            if let Some(candidate) = picture(side, transport.aba) {
                let key = Picture {
                    side: index,
                    index: candidate,
                    field: None,
                }
                .key(sides);
                if !keys[..slot].contains(&Some(key)) && transport.qualifies(candidate) {
                    keys[slot] = Some(key);
                }
            }
        }
        keys
    }

    pub(crate) fn latch_raster(&mut self, at: u64, video: VideoInput) {
        let p = &mut self.transport;
        p.raster_at = Some(at);
        if p.displayed != video.picture {
            p.displayed = video.picture;
            p.field_b = false;
        } else if video.control & 0x2a == 0 {
            p.field_b = !p.field_b;
        }
        p.raster_blank = video.control & 4 != 0 || video.paused && video.control & 0x20 == 0;
    }

    pub(crate) fn pair(&mut self, edge: u64, index: u32, side: &LdSide) -> bool {
        let first = self.transport.period_start;
        if !self.transport.tick_pair(edge) {
            return false;
        }
        if !first {
            let previous = picture(side, self.transport.aba);
            let proposed = self.transport.aba + self.transport.stride();
            let Some(track) = landing_track(side, proposed) else {
                self.transport.track = if proposed < 150 { 0xa0 } else { 0xaa };
                self.transport.next_pair = None;
                return false;
            };
            self.transport.aba = proposed;
            self.transport.track = track;
            self.transport.just_sought = false;
            if self.transport.mode & 0xf7 == 0x21 && picture(side, proposed) != previous {
                self.transport.mode = 0x20;
            }
        }
        self.qualify_picture(side, index, edge);
        self.check_programmed(side, edge);
        self.transport.next_pair.is_some()
    }

    fn qualify_picture(&mut self, side: &LdSide, index: u32, edge: u64) {
        if self.hold() && self.transport.picture.is_some() {
            return;
        }
        if self.input[0x0c] & 4 != 0 {
            self.transport.picture = None;
            self.transport.picture_at = None;
            return;
        }
        let Some(candidate) = picture(side, self.transport.aba) else {
            return;
        };
        let changed = self
            .transport
            .picture
            .is_none_or(|p| p.side != index || p.index != candidate);
        let still = self.transport.mode == 0x20;
        if !(changed || still) || changed && !self.transport.qualifies(candidate) {
            return;
        }
        let explicit = self.input[1] >> 6 >= 2 && self.input[0x0c] & 0x0a != 0;
        let next = Picture {
            side: index,
            index: candidate,
            field: explicit.then(|| self.input[0x0c] & 1 != 0),
        };
        if self.transport.picture != Some(next) {
            self.transport.picture_at = Some(edge);
            self.transport.picture = Some(next);
        }
        if changed
            && self.stops_enabled()
            && side.format == LdFormat::Cav
            && self.input[0x0c] & 0x80 == 0
        {
            let vbi = side.vbi.pictures()[candidate as usize];
            if [vbi.field_a, vbi.field_b]
                .iter()
                .any(|entry| entry.valid && entry.stop)
            {
                self.reach_stop(1);
            }
        }
    }

    fn stops_enabled(&self) -> bool {
        self.transport.stopped == 0 && !matches!(self.transport.mode & 0xf7, 0x20 | 0x21)
    }

    fn check_programmed(&mut self, side: &LdSide, edge: u64) {
        if (self.stops_enabled() || self.transport.stopped != 0)
            && self.transport.programmed == Some(self.transport.aba)
        {
            if self.input[6] & 0x80 != 0 {
                self.transport.stopped = 0;
                self.seek_saved(side, edge);
            } else {
                self.reach_stop(3);
                self.output_bits[1..6].fill(0xff);
                self.output_bits[6] = 0;
            }
        }
    }

    fn reach_stop(&mut self, reason: u8) {
        self.transport.stopped = reason;
        self.transport.period_start = true;
        self.transport.next_pair = None;
        self.transport.programmed = None;
    }

    fn read_output(&mut self, index: usize, side: Option<&LdSide>) -> u8 {
        if self.echo_left[index] != 0 {
            self.echo_left[index] -= 1;
            return self.echo[index];
        }
        if self.snapshot {
            return self.frozen[index];
        }
        self.live_output(index, side)
    }

    fn write_output(&mut self, index: usize, byte: u8) {
        if self.snapshot {
            self.frozen[index] = if index == 0 {
                (self.frozen[0] & 0x80) | (byte & 0x7f)
            } else {
                byte
            };
        } else {
            self.echo[index] = byte;
            self.echo_left[index] = 5;
        }
        match index {
            0 => self.output_bits[0] = byte & 0x3e,
            0x1a..=0x1f => self.output_bits[index - 0x19] = byte,
            _ => {}
        }
    }

    fn live_output(&mut self, index: usize, side: Option<&LdSide>) -> u8 {
        let present = side.filter(|_| !self.tray_open());
        let loaded = self.loaded() && present.is_some();
        let running = self.mechanism == 5 && loaded;
        match index {
            0 => 0x80 | self.output_bits[0] | (self.input[0] & 1),
            1 => 0x80,
            2 if self.tray_open() => 0,
            2 => present.map_or(0x10, |side| {
                if loaded {
                    if side.format == LdFormat::Cav {
                        0xc5
                    } else {
                        0xc6
                    }
                } else {
                    0x80
                }
            }),
            3 => self.side_status,
            4 => {
                let digital = (self.input[0x0d] & 0x10) << 3;
                digital
                    | if loaded {
                        if present.and_then(|s| self.track(s)).is_some_and(|t| t.data) {
                            0x0e
                        } else {
                            0x0c
                        }
                    } else {
                        0x20
                    }
            }
            5 => 0x7f,
            6 => self.mechanism_status(),
            7 => {
                if running {
                    self.transport.rate()
                } else {
                    0x20
                }
            }
            8 => (if running { 0x80 } else { 0 }) | (if loaded { 0x41 } else { 0 }),
            9 => self.error | self.transport.stopped,
            0x0a..=0x0f => self.input[index - 4],
            0x10 => self.input[5],
            0x11..=0x14 => self.toc(present)[index - 0x11],
            0x15 if running => {
                if self.transport.track > 99 {
                    self.transport.track
                } else {
                    bcd(u32::from(self.transport.track))
                }
            }
            0x15 => u8::from(present.is_some()),
            0x16..=0x19 if running => self.position(present.unwrap().format)[index - 0x16],
            0x1a..=0x1f => self.output_bits[index - 0x19],
            _ => 0,
        }
    }

    pub(crate) fn track<'a>(&self, side: &'a LdSide) -> Option<&'a crate::CdTrack> {
        usize::from(self.transport.track)
            .checked_sub(1)
            .and_then(|i| side.digital.tracks().get(i))
    }

    fn toc(&self, side: Option<&LdSide>) -> [u8; 4] {
        let raw = self.input[5];
        let query = if raw <= 0x99 {
            decimal(raw)
        } else {
            i32::from(raw)
        };
        let pos = u32::try_from(self.transport.aba.max(0)).unwrap();
        let Some(side) = side else {
            return match raw {
                0 => [0xf1, 0, 0, 0],
                0xa0 | 0xa1 | 0xb0 | 0xb1 => [0; 4],
                _ => [0, 0xff, 0xff, 0xff],
            };
        };
        let tracks = side.digital.tracks();
        let reply = |track: Option<&crate::CdTrack>, aba| {
            let [m, s, f] = msf(aba);
            [
                track.map_or(0xf1, |t| if t.data { 0x41 } else { 1 }),
                m,
                s,
                f,
            ]
        };
        if query == 0 {
            reply(self.track(side), pos)
        } else if let Some(track) = tracks.get(usize::try_from(query - 1).unwrap()) {
            reply(Some(track), track.index_one)
        } else {
            match raw {
                0xa0 | 0xb0 => [0, 1, bcd(u32::try_from(tracks.len()).unwrap()), 0],
                0xa1 | 0xb1 | 0xff => {
                    let [m, s, f] = msf(if raw == 0xff {
                        pos
                    } else {
                        side.digital.lead_out()
                    });
                    [0, m, s, f]
                }
                _ => [0, 0xff, 0xff, 0xff],
            }
        }
    }

    fn position(&self, format: LdFormat) -> [u8; 4] {
        let p = reported_picture(self.transport.aba);
        match format {
            LdFormat::Cav => [bcd(p / 10_000), bcd(p / 100), bcd(p), 0],
            LdFormat::Clv => [
                bcd(p / 108_000),
                bcd(p / 1800 % 60),
                bcd(p / 30 % 60),
                bcd(p % 30),
            ],
        }
    }

    fn mechanism_status(&mut self) -> u8 {
        let pause = u8::from(self.paused) << 4;
        if self.busy_left != 0 {
            self.busy_left -= 1;
            if self.busy_left == 0 {
                self.reported = self.mechanism;
            }
        } else if self.reported != self.mechanism {
            self.busy_left = 10;
        }
        let seeking = self.reported == 5
            && (self.transport.seek_left != 0 || self.playing() && self.transport.just_sought);
        self.reported
            | pause
            | (if seeking { 0xa0 } else { 0 })
            | (if self.busy_left != 0 { 0x80 } else { 0 })
    }
}
