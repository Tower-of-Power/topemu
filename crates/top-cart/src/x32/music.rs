// SPDX-License-Identifier: MPL-2.0
//! Mega `EverDrive` PRO MD+ audio: overlay key, command queue and resident PCM.
//!
//! # Used in
//!
//! Mega `EverDrive` PRO on 32X/32X CD compositions (see [`super`]); the
//! standalone MD PRO transport in `top-cart` implements the same register
//! contract. MD+ uses a CUE attached to the cartridge. The desktop passes
//! it on the bootable slot path \[1] (`mega-cd-32x.cpp:62–79`); the fork
//! enables the interface after parsing at least one indexed track, and also
//! has diagnostic force-on without media and force-off switches \[1]
//! (`mdp.hpp:42–50,76–108`). Without an enabled interface there is no key
//! response; ordinary disc-first slots get no such CUE. `README-CD32X.md:144–146`
//! calls `$43F7FA` unmodelled; the generic board does mask to 22 bits, so an
//! enabled overlay would recognize any delivered alias. Do not infer
//! automatic MD+ from the boot disc \[1] (`everdrive-pro.cpp:1301,1359–1360,
//! 1521–1536`). Single-source (F) unless marked otherwise.
//!
//! # Overview
//!
//! A word write of `$CD54` to cart offset `$03F7FA` opens the overlay; any
//! other word there closes it. Commands are queued and processed at most
//! one per `VBlank` before emitting audio. Resident PCM is played at
//! 44,100 Hz stereo.
//!
//! # Register / port map
//!
//! ```text
//! Cart $03F7FA  key: word $CD54 opens overlay, any other word closes it;
//!               byte writes do neither; reads fall through to mapped bank
//! Cart $03F7F6/F8  open reads give $5241/$5445 (RATE)
//! Cart $03F7FC  open response word stays zero
//! Cart $03F7FE  open read: $FFFF busy or $0000 idle; a word starts a
//!               command, a second waits, a third is dropped; closing does
//!               not cancel accepted commands
//! Cart $03F800-$03FFFF  open data reads give zero; no MD+ buffer writes
//!               implemented
//! ```
//!
//! Evidence \[1]: `mdp.hpp:116–144,168–175`, `everdrive-pro.cpp:1521–1536`.
//!
//! # Behaviour and quirks
//!
//! 1. **Reads and writes.** On a read, open registers take priority over
//!    bank translation. On a write, the command decoder can see a word
//!    even with W off or the slot locked, and an ordinary forwarded write
//!    can **also** update the underlying bank if writable, including the
//!    direct port exception in `crates/top-cart/src/x32cd/ram_cart.rs` \[1]
//!    (`mega-32x.cpp:74–91`, `everdrive-pro.cpp:1359–1360,1521–1536,1572–1579`).
//! 2. **Command processing.** At each `VBlank` assertion, process at most one
//!    command before emitting audio; promote the waiting command without an
//!    idle gap. Busy tracks command execution independently of music
//!    playback \[1] (`vdp/main.cpp:134–150`, `mega-32x.cpp:114–117`,
//!    `everdrive-pro.cpp:1525–1528`, `mdp.hpp:168–177`).
//!
//!    ```text
//!    Command word   Effect (mdp.hpp:146–166,188–192)
//!    $11tt / $12tt  start CUE track tt at zero once / repeat whole track;
//!                   clear the paused selection on success; a missing,
//!                   non-audio or empty entry silences playback
//!    $13xx          stop output, retain current track, cursor and repeat
//!                   mode for resume; ignore xx; a second stop while silent
//!                   clears the saved track
//!    $14xx          resume the saved track if any; clear saved selection
//!    other          finish without changing playback
//!    ```
//!
//! 3. **Power/reset.** Power closes the overlay and clears busy, queue,
//!    answer, active track, position and sample fraction. The reset routine
//!    leaves the paused selection and repeat flag untouched \[1]
//!    (`mdp.hpp:116–119`, `everdrive-pro.cpp:1669–1671`).
//! 4. **CUE parsing.** Associate quoted FILE paths relative to the CUE with
//!    TRACK numbers and INDEX 01. Use 75 sectors/s and 2,352 bytes/sector
//!    from file start or the WAVE data chunk. End at the next indexed track
//!    in the same file or at the payload end. Preserve data-track numbers
//!    as unplayable entries. Mixed BIN/WAVE works. PREGAP and REM loop
//!    directives have no effect in this parser \[1][2]
//!    (`mdp.hpp:41–94`, `README-CD32X.md:138–140`).
//! 5. **Playback.** Read whole signed 16-bit little-endian stereo pairs at
//!    44,100 Hz. The fork budgets pairs per `VBlank` at 59.923 Hz NTSC or
//!    49.701 Hz PAL, carrying the fraction; divide samples by 32,768. A
//!    short final block is padded with silence even on repeat, with
//!    position reset for the next block. The per-frame command latency,
//!    full gain and zero response are model choices \[1][2]
//!    (`mdp.hpp:16–17,96–108,168–204`, `everdrive-pro.cpp:1525–1528`,
//!    `README-CD32X.md:144–146`).
//! 6. **Divergence from Tower's MD transport.** Tower's existing transport
//!    has an additional command replace the pending one (PRO reference
//!    design K9, **official**, `crates/top-cart/src/lib.rs`); the fork keeps
//!    the first pending command, reads zero data and permits write-through
//!    (note 1). Tower's FIFO has different empty/status bits and an
//!    emulated-time timer; those ports alone provide neither this player
//!    nor the EDIO service (see [`super::edio`]).
//! 7. **Tests.** Use an authored mixed CUE with a dummy track 1 and short
//!    stereo tones. Submit play 2, stop and play 3 before `VBlank`; expect
//!    play 2 then silence, followed by continuation of 2 on resume. Verify
//!    busy across close/reopen, repeat padding, data-track silence and
//!    restore mid-command.
//!
//! # Known unknowns
//!
//! - [U-0822] — Firmware-specific MD+ behaviour (see [`super`]).
//! - [U-0821] — PRO byte lanes, window 0 disposition and contention at the
//!   overlay ports (see [`super`]).
//!
//! # References
//!
//! 1. `MicroNut99`, [ares_android at 9a7010074fad](https://github.com/MicroNut99/ares_android/tree/9a7010074fadf85f4297e5fb06b016402beb278e)
//!    (F): `cartridge/board/mdp.hpp` (M), `cartridge/board/everdrive-pro.cpp`
//!    (E), `cartridge/board/mega-32x.cpp` (X), `vdp/main.cpp`, and
//!    `desktop-ui/emulator/mega-cd-32x.cpp` (D). Single-source (F).
//! 2. `MicroNut99`, [`README-CD32X.md` at 9a7010074fad](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/README-CD32X.md)
//!    (R), line numbers.
//!
//! [U-0821]: archived source
//! [U-0822]: archived source

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_state::pod_struct;

use super::ProLoadError;

const SAMPLE_RATE: u64 = 44_100;
const MAX_FRAMES: usize = 512 * 1024 * 1024 / size_of::<[i16; 2]>();

/// A numbered CUE entry. Data tracks have an empty sample slice.
pub struct Track {
    pub number: u8,
    pub samples: Box<[[i16; 2]]>,
}

#[derive(Clone)]
pub struct MusicPack {
    tracks: Arc<[Track]>,
    identity: [u8; 32],
}

impl MusicPack {
    /// Prepare a unique numbered track table within the resident PCM budget.
    ///
    /// # Errors
    /// Refuses empty, duplicate, out-of-range or oversized track tables.
    pub fn new(mut tracks: Vec<Track>) -> Result<Self, ProLoadError> {
        tracks.sort_unstable_by_key(|t| t.number);
        if tracks.is_empty()
            || tracks.iter().any(|t| !(1..=99).contains(&t.number))
            || tracks.windows(2).any(|p| p[0].number == p[1].number)
            || tracks
                .iter()
                .fold(0_usize, |n, t| n.saturating_add(t.samples.len()))
                > MAX_FRAMES
        {
            return Err(ProLoadError::InvalidMusicPack);
        }
        let mut hash = Sha256::new();
        hash.update(b"32X PRO MD+ tracks v1");
        for track in &tracks {
            hash.update([track.number]);
            hash.update((track.samples.len() as u64).to_le_bytes());
            for pair in &track.samples {
                hash.update(pair[0].to_le_bytes());
                hash.update(pair[1].to_le_bytes());
            }
        }
        Ok(Self {
            tracks: tracks.into(),
            identity: hash.finalize().into(),
        })
    }

    #[must_use]
    pub const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    fn track(&self, number: u8) -> Option<&[[i16; 2]]> {
        self.tracks
            .iter()
            .find(|t| t.number == number && !t.samples.is_empty())
            .map(|t| &*t.samples)
    }
}

#[derive(Clone, Copy, Default)]
struct Cursor {
    track: u8,
    position: u32,
    repeat: bool,
}
pod_struct!(Cursor { 1 => track: u8, 2 => position: u32, 3 => repeat: bool });

#[derive(Clone, Copy, Default)]
struct Block {
    start: u64,
    track: u8,
    from: u32,
    count: u16,
}
pod_struct!(Block { 1 => start: u64, 2 => track: u8, 3 => from: u32, 4 => count: u16 });

#[derive(Clone, Copy, Default)]
pub struct State {
    open: bool,
    queue: [Option<u16>; 2],
    active: Option<Cursor>,
    paused: Option<Cursor>,
    block: Option<Block>,
    prior_block: Option<Block>,
    boundary: u64,
    fraction: u32,
}
pod_struct!(State {
    1 => open: bool, 2 => queue: [Option<u16>; 2], 3 => active: Option<Cursor>,
    4 => paused: Option<Cursor>, 5 => block: Option<Block>, 6 => fraction: u32,
    7 => prior_block: Option<Block>, 8 => boundary: u64,
});

impl State {
    /// # Panics
    /// Never: a missing pack returns early.
    #[must_use]
    pub fn valid(self, pack: Option<&MusicPack>) -> bool {
        if pack.is_none() {
            return !self.open
                && self.queue == [None; 2]
                && self.active.is_none()
                && self.paused.is_none()
                && self.block.is_none()
                && self.prior_block.is_none()
                && self.boundary == 0
                && self.fraction == 0;
        }
        let pack = pack.unwrap();
        self.fraction < 59_923
            && (self.queue[1].is_none() || self.queue[0].is_some())
            && [self.active, self.paused].into_iter().flatten().all(|c| {
                pack.track(c.track)
                    .is_some_and(|s| (c.position as usize) < s.len())
            })
            && self.block.is_none_or(|b| b.start == self.boundary)
            && self.prior_block.is_none_or(|b| b.start <= self.boundary)
            && [self.block, self.prior_block]
                .into_iter()
                .flatten()
                .all(|b| {
                    b.count <= 888
                        && pack
                            .track(b.track)
                            .is_some_and(|s| b.from as usize + usize::from(b.count) <= s.len())
                })
    }

    pub fn reset(&mut self) {
        *self = Self {
            paused: self.paused,
            ..Self::default()
        };
    }

    #[must_use]
    pub fn read(self, offset: u32) -> Option<u16> {
        if !self.open {
            return None;
        }
        match offset {
            0x03_f7f6 => Some(0x5241),
            0x03_f7f8 => Some(0x5445),
            0x03_f7fc | 0x03_f800..=0x03_fffe => Some(0),
            0x03_f7fe => Some(if self.queue[0].is_some() { 0xffff } else { 0 }),
            _ => None,
        }
    }

    pub fn write(&mut self, offset: u32, value: u16) {
        if offset == 0x03_f7fa {
            self.open = value == 0xcd54;
        } else if offset == 0x03_f7fe
            && self.open
            && let Some(slot) = self.queue.iter_mut().find(|v| v.is_none())
        {
            *slot = Some(value);
        }
    }

    /// # Panics
    /// Panics if the active cursor names a track that `pack` does not hold.
    pub fn vblank(&mut self, pack: &MusicPack, pal: bool, at: u64) {
        if let Some(command) = self.queue[0] {
            self.queue = [self.queue[1], None];
            let [op, track] = command.to_be_bytes();
            match op {
                0x11 | 0x12 => {
                    self.active = pack.track(track).map(|_| Cursor {
                        track,
                        position: 0,
                        repeat: op == 0x12,
                    });
                    if self.active.is_some() {
                        self.paused = None;
                    }
                }
                0x13 => self.paused = self.active.take(),
                0x14 => {
                    if let Some(paused) = self.paused.take() {
                        self.active = Some(paused);
                    }
                }
                _ => {}
            }
        }
        let frequency = if pal { 49_701 } else { 59_923 };
        let samples = 44_100_000 + self.fraction;
        let budget = samples / frequency;
        self.fraction = samples % frequency;
        self.prior_block = self.block.take();
        self.boundary = at;
        if let Some(mut cursor) = self.active {
            let from = cursor.position;
            let len = u32::try_from(pack.track(cursor.track).unwrap().len()).unwrap();
            let count = budget.min(len - from);
            self.block = Some(Block {
                start: at,
                track: cursor.track,
                from,
                count: u16::try_from(count).unwrap(),
            });
            cursor.position += count;
            self.active = if cursor.position != len {
                Some(cursor)
            } else if cursor.repeat {
                cursor.position = 0;
                Some(cursor)
            } else {
                None
            };
        }
    }

    /// # Panics
    /// Never on a 64-bit host: the sample index is bounded by the block length.
    #[must_use]
    pub fn sample(self, pack: &MusicPack, pal: bool, at: u64) -> [i16; 2] {
        let block = if at >= self.boundary {
            self.block
        } else {
            self.prior_block
        };
        let Some(block) = block else { return [0; 2] };
        let hz = top_time::md_ticks_per_second(pal);
        let sample = at.saturating_sub(block.start).saturating_mul(SAMPLE_RATE) / hz;
        if at < block.start || sample >= u64::from(block.count) {
            return [0; 2];
        }
        pack.track(block.track)
            .and_then(|pcm| pcm.get(block.from as usize + usize::try_from(sample).unwrap()))
            .copied()
            .unwrap_or([0; 2])
    }
}
