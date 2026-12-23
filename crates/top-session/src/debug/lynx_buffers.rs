// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free Atari Lynx `160 × 102` 4-bpp buffer viewer renderer and
//! frame-by-frame double-buffer flip tracker (`#419`, ADR-0027 §§11.3, 12.2).
//!
//! Every memory and register read in this module takes `&System<Lynx>` and
//! uses `top-core`'s side-effect-free debug peeks (`lynx_peek_dram_slice`,
//! `lynx_lcd`, `lynx_suzy_debug`, `lynx_map_debug`). Flip tracking
//! state lives directly inside the single non-generic
//! [`crate::debug::lynx::LynxSharedObserver`] so zero extra generic
//! `Observer` / `Inspect<...>` instantiations are added.

use alloc::{boxed::Box, collections::VecDeque, vec};

use top_core::{
    System, Time,
    lynx::{Lynx, LynxDebugExt, LynxRunExt},
};
use top_host_api::{
    LYNX_BUF_BYTES, LYNX_BUF_HEIGHT, LYNX_BUF_PIXELS, LYNX_BUF_STRIDE, LYNX_BUF_WIDTH,
    LYNX_COLLISION_PALETTE, LynxBufferFlipEvent, LynxBufferFlipLog, LynxBufferFollowMode,
    LynxBufferTrackState, LynxBufferView, LynxTrackedBuffer, MAX_LYNX_BUFFER_FLIPS, align_dispadr,
    expand_gbr_palette_rgb888,
};

const WIDTH_U32: u32 = 160;
const HEIGHT_U32: u32 = 102;
const STRIDE_U32: u32 = 80;

const _: () = {
    assert!(LYNX_BUF_WIDTH == 160 && WIDTH_U32 == 160);
    assert!(LYNX_BUF_HEIGHT == 102 && HEIGHT_U32 == 102);
    assert!(LYNX_BUF_STRIDE == 80 && STRIDE_U32 == 80);
    assert!(LYNX_BUF_BYTES == 8_160);
    assert!(LYNX_BUF_PIXELS == 16_320);
};

/// Effective and raw hardware buffer-base addresses sampled side-effect-free
/// from `&System<Lynx>`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LynxBufferAddresses {
    pub(crate) dispadr_raw: u16,
    pub(crate) dispadr: u16,
    pub(crate) latched_dispadr: u16,
    pub(crate) vidbas: u16,
    pub(crate) collbas: u16,
    pub(crate) dispctl_flip: bool,
    pub(crate) frame: u64,
}

/// Sample `DISPADR`, `VIDBAS`, `COLLBAS`, `DISPCTL.1`, and field counter without
/// mutating any hardware register, counter, or latch.
#[must_use]
pub(crate) fn read_addresses(system: &System<Lynx>) -> LynxBufferAddresses {
    let lcd = system.lynx_lcd();
    let suzy = system.lynx_suzy_debug();
    let map = system.lynx_map_debug();
    let dispadr_raw = lcd.dispadr();
    LynxBufferAddresses {
        dispadr_raw,
        dispadr: align_dispadr(dispadr_raw),
        latched_dispadr: lcd.latched_dispadr(),
        vidbas: u16::from_le_bytes([suzy.words[8], suzy.words[9]]),
        collbas: u16::from_le_bytes([suzy.words[10], suzy.words[11]]),
        dispctl_flip: lcd.flipped(),
        frame: map.fields,
    }
}

/// Decode a `160 × 102` 4-bpp Lynx buffer (`8,160` bytes) into row-major
/// RGBA8888 (`65,280` bytes) using pure integer palette lookup.
///
/// Per `crates/top-mikey/src/lib.rs` §3.5 and `crates/top-suzy/src/lib.rs` §4,
/// each byte packs two horizontal pixels: high nibble (`byte >> 4`) is the even
/// pixel (`x & 1 == 0`) and low nibble (`byte & 0x0F`) is the odd pixel
/// (`x & 1 == 1`).
#[must_use]
pub(crate) fn decode_4bpp_rgba(raw: &[u8], palette_rgb: &[[u8; 3]; 16]) -> Box<[u8]> {
    let mut rgba = vec![0u8; LYNX_BUF_PIXELS * 4];
    for (byte_idx, &byte) in raw.iter().take(LYNX_BUF_BYTES).enumerate() {
        let [even_r, even_g, even_b] = palette_rgb[usize::from(byte >> 4)];
        let [odd_r, odd_g, odd_b] = palette_rgb[usize::from(byte & 0x0f)];
        let dst = byte_idx * 8;
        rgba[dst] = even_r;
        rgba[dst + 1] = even_g;
        rgba[dst + 2] = even_b;
        rgba[dst + 3] = 0xff;
        rgba[dst + 4] = odd_r;
        rgba[dst + 5] = odd_g;
        rgba[dst + 6] = odd_b;
        rgba[dst + 7] = 0xff;
    }
    rgba.into_boxed_slice()
}

/// Bounded frame-by-frame double-buffer flip tracker owned by
/// [`crate::debug::lynx::LynxSharedObserver`].
#[derive(Clone, Debug)]
pub(crate) struct LynxBufferFlipTracker {
    dispadr: LynxBufferTrackState,
    vidbas: LynxBufferTrackState,
    collbas: LynxBufferTrackState,
    events: VecDeque<LynxBufferFlipEvent>,
    dropped: u64,
    epoch: u64,
}

impl LynxBufferFlipTracker {
    #[must_use]
    pub(crate) fn new(epoch: u64, initial: Option<LynxBufferAddresses>) -> Self {
        let seed = |base| LynxBufferTrackState {
            current_base: base,
            previous_base: None,
            last_flip_frame: None,
            flipped_last_frame: false,
            flip_count: 0,
        };
        Self {
            dispadr: seed(initial.map(|a| a.dispadr)),
            vidbas: seed(initial.map(|a| a.vidbas)),
            collbas: seed(initial.map(|a| a.collbas)),
            events: VecDeque::new(),
            dropped: 0,
            epoch,
        }
    }

    /// Record effective buffer bases at the end of a completed retained frame.
    pub(crate) fn record_frame(&mut self, at: Time, addresses: LynxBufferAddresses) {
        self.record_slot(
            LynxTrackedBuffer::DispAdr,
            addresses.dispadr,
            addresses.frame,
            at,
        );
        self.record_slot(
            LynxTrackedBuffer::VidBas,
            addresses.vidbas,
            addresses.frame,
            at,
        );
        self.record_slot(
            LynxTrackedBuffer::CollBas,
            addresses.collbas,
            addresses.frame,
            at,
        );
    }

    fn record_slot(&mut self, buffer: LynxTrackedBuffer, new_base: u16, frame: u64, at: Time) {
        let slot = match buffer {
            LynxTrackedBuffer::DispAdr => &mut self.dispadr,
            LynxTrackedBuffer::VidBas => &mut self.vidbas,
            LynxTrackedBuffer::CollBas => &mut self.collbas,
        };
        let flip = if let Some(prev) = slot.current_base {
            slot.previous_base = Some(prev);
            if prev == new_base {
                slot.flipped_last_frame = false;
                None
            } else {
                slot.current_base = Some(new_base);
                slot.last_flip_frame = Some(frame);
                slot.flipped_last_frame = true;
                slot.flip_count = slot.flip_count.saturating_add(1);
                Some(prev)
            }
        } else {
            slot.current_base = Some(new_base);
            slot.previous_base = None;
            slot.flipped_last_frame = false;
            None
        };
        if let Some(previous_base) = flip {
            if self.events.len() >= MAX_LYNX_BUFFER_FLIPS {
                let _ = self.events.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.events.push_back(LynxBufferFlipEvent {
                buffer,
                previous_base,
                new_base,
                frame,
                at,
            });
        }
    }

    #[must_use]
    pub(crate) const fn state_for(&self, buffer: LynxTrackedBuffer) -> LynxBufferTrackState {
        match buffer {
            LynxTrackedBuffer::DispAdr => self.dispadr,
            LynxTrackedBuffer::VidBas => self.vidbas,
            LynxTrackedBuffer::CollBas => self.collbas,
        }
    }

    /// Build an owned host-API snapshot of the flip history and per-register summaries.
    #[must_use]
    pub(crate) fn log(&self) -> LynxBufferFlipLog {
        LynxBufferFlipLog {
            enabled: true,
            epoch: self.epoch,
            dispadr: self.dispadr,
            vidbas: self.vidbas,
            collbas: self.collbas,
            events: self.events.iter().copied().collect(),
            dropped: self.dropped,
        }
    }

    /// Clear recorded events and flip counters while keeping the current baseline
    /// so the very next swap is still detected.
    pub(crate) fn clear(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.events.clear();
        self.dropped = 0;
        for slot in [&mut self.dispadr, &mut self.vidbas, &mut self.collbas] {
            slot.previous_base = None;
            slot.last_flip_frame = None;
            slot.flipped_last_frame = false;
            slot.flip_count = 0;
        }
    }

    /// Reset all tracking state across a timeline discontinuity (reset, load, rewind).
    pub(crate) fn on_timeline_change(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.events.clear();
        self.dropped = 0;
        self.dispadr = LynxBufferTrackState::default();
        self.vidbas = LynxBufferTrackState::default();
        self.collbas = LynxBufferTrackState::default();
    }
}

/// Capture a side-effect-free `160 × 102` 4-bpp buffer view from `&System<Lynx>`,
/// wrapping cleanly modulo `$10000` across the 64 KiB physical DRAM space.
#[must_use]
pub(crate) fn snapshot(
    system: &System<Lynx>,
    follow: LynxBufferFollowMode,
    tracker: Option<&LynxBufferFlipTracker>,
) -> LynxBufferView {
    let addresses = read_addresses(system);
    let (base, raw_base) = match follow {
        LynxBufferFollowMode::Custom(addr) => (addr, addr),
        LynxBufferFollowMode::DispAdr => (addresses.dispadr, addresses.dispadr_raw),
        LynxBufferFollowMode::VidBas => (addresses.vidbas, addresses.vidbas),
        LynxBufferFollowMode::CollBas => (addresses.collbas, addresses.collbas),
    };
    let is_collision = follow.is_collision();

    let lcd = system.lynx_lcd();
    let palette_gbr: [u16; 16] =
        core::array::from_fn(|pen| lcd.palette_gbr(u8::try_from(pen).unwrap_or(0)));
    let palette_rgb = if is_collision {
        LYNX_COLLISION_PALETTE
    } else {
        expand_gbr_palette_rgb888(&palette_gbr)
    };

    let mut raw = vec![0u8; LYNX_BUF_BYTES].into_boxed_slice();
    system.lynx_peek_dram_slice(base, &mut raw);
    let pixels_rgba = decode_4bpp_rgba(&raw, &palette_rgb);

    let (flipped, previous_base) = match (follow.tracked(), tracker) {
        (Some(kind), Some(tracker)) => {
            let state = tracker.state_for(kind);
            if state.current_base.is_some_and(|prev| prev != base) {
                (true, state.current_base)
            } else {
                (state.flipped_last_frame, state.previous_base)
            }
        }
        _ => (false, None),
    };

    LynxBufferView {
        width: WIDTH_U32,
        height: HEIGHT_U32,
        stride: STRIDE_U32,
        base,
        raw_base,
        latched_dispadr: addresses.latched_dispadr,
        follow,
        is_collision,
        dispctl_flip: addresses.dispctl_flip,
        frame: addresses.frame,
        flipped,
        previous_base,
        palette_gbr,
        palette_rgb,
        raw,
        pixels_rgba,
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;

    use top_core::{
        cartridge::lynx::{ResolveOptions, resolve},
        lynx::LynxConfig,
    };
    use top_host_api::{
        AudioSink, CoreSession, DebugError, Effect, EffectSink, EnhancementClass, ExecutionPhase,
        FrameOutputs, LYNX_BUF_BYTES, LYNX_BUF_HEIGHT, LYNX_BUF_PIXELS, LYNX_BUF_STRIDE,
        LYNX_BUF_WIDTH, LYNX_COLLISION_PALETTE, LynxBufferFollowMode, LynxTrackedBuffer, PcmBatch,
        ResetKind, RunControl, RunOutcome, VideoOut, align_dispadr, collision_id_rgb888,
        expand_gbr_rgb888,
    };

    use crate::{IntegrityClaim, LynxInitialSaves, LynxSession};

    #[derive(Default)]
    struct DiscardAudio;

    impl AudioSink for DiscardAudio {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    struct DiscardEffects;

    impl EffectSink for DiscardEffects {
        fn stage(&mut self, _: Effect) {}
    }

    const CONTROL: RunControl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };

    fn bll(code: &[u8]) -> Vec<u8> {
        let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
        let mut image = vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
        image.extend_from_slice(code);
        image
    }

    fn boot_bll(code: &[u8]) -> LynxSession {
        let image = bll(code);
        let cart = resolve(&image, ResolveOptions::default()).unwrap();
        LynxSession::boot(
            &cart,
            LynxConfig::default(),
            None,
            LynxInitialSaves::default(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn run_one_frame(session: &mut LynxSession) {
        let mut audio = DiscardAudio;
        let mut effects = DiscardEffects;
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        assert_eq!(session.run_frame(CONTROL, &mut out), RunOutcome::FrameDone);
    }

    fn emit_store(code: &mut Vec<u8>, address: u16, value: u8) {
        let [lo, hi] = address.to_le_bytes();
        code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
    }

    fn emit_rel_branch(code: &mut Vec<u8>, opcode: u8, target: usize) {
        let branch_end = isize::try_from(code.len() + 2).unwrap();
        let delta = i8::try_from(isize::try_from(target).unwrap() - branch_end).unwrap();
        code.extend_from_slice(&[opcode, delta.to_le_bytes()[0]]);
    }

    /// Synthetic 65SC02 double-buffering program: on every Timer 2 `VBlank` edge
    /// (`INTRST` bit 2), alternates `DISPADR`, `VIDBAS`, and `COLLBAS` between
    /// two banks:
    /// - Phase 0: `DISPADR = $2003` (aligns to `$2000`), `VIDBAS = $4000`, `COLLBAS = $6000`
    /// - Phase 1: `DISPADR = $4002` (aligns to `$4000`), `VIDBAS = $2000`, `COLLBAS = $8000`
    fn double_buffer_program() -> Vec<u8> {
        let mut code = Vec::new();
        // Set Pen 1 = pure green ($0F00) and Pen 2 = pure red ($000F), clear toggle $10.
        emit_store(&mut code, 0xfda1, 0x0f);
        emit_store(&mut code, 0xfdb1, 0x00);
        emit_store(&mut code, 0xfda2, 0x00);
        emit_store(&mut code, 0xfdb2, 0x0f);
        code.extend_from_slice(&[0x64, 0x10]); // STZ $10

        let wait_vblank = code.len();
        code.extend_from_slice(&[
            0xad, 0x80, 0xfd, // LDA $FD80 (INTRST)
            0x29, 0x04, // AND #$04  (Timer 2 VBlank latch)
        ]);
        emit_rel_branch(&mut code, 0xf0, wait_vblank); // BEQ wait_vblank
        code.extend_from_slice(&[
            0x8d, 0x80, 0xfd, // STA $FD80 (clear Timer 2 pending bit)
            0xa5, 0x10, // LDA $10   (toggle)
        ]);
        let bne_patch = code.len();
        code.extend_from_slice(&[0xd0, 0x00]); // BNE buf_b (patched below)

        // Phase 0: DISPADR = $2003 (& $FFFC = $2000), VIDBAS = $4000, COLLBAS = $6000.
        emit_store(&mut code, 0xfd94, 0x03);
        emit_store(&mut code, 0xfd95, 0x20);
        emit_store(&mut code, 0xfc08, 0x00);
        emit_store(&mut code, 0xfc09, 0x40);
        emit_store(&mut code, 0xfc0a, 0x00);
        emit_store(&mut code, 0xfc0b, 0x60);
        code.extend_from_slice(&[0xa9, 0x01, 0x85, 0x10]); // LDA #$01; STA $10
        emit_rel_branch(&mut code, 0x80, wait_vblank); // BRA wait_vblank

        let buf_b = code.len();
        let bne_delta =
            i8::try_from(isize::try_from(buf_b).unwrap() - isize::try_from(bne_patch + 2).unwrap())
                .unwrap();
        code[bne_patch + 1] = bne_delta.to_le_bytes()[0];

        // Phase 1: DISPADR = $4002 (& $FFFC = $4000), VIDBAS = $2000, COLLBAS = $8000.
        emit_store(&mut code, 0xfd94, 0x02);
        emit_store(&mut code, 0xfd95, 0x40);
        emit_store(&mut code, 0xfc08, 0x00);
        emit_store(&mut code, 0xfc09, 0x20);
        emit_store(&mut code, 0xfc0a, 0x00);
        emit_store(&mut code, 0xfc0b, 0x80);
        code.extend_from_slice(&[0x64, 0x10]); // STZ $10
        emit_rel_branch(&mut code, 0x80, wait_vblank); // BRA wait_vblank
        code
    }

    #[test]
    fn lynx_buffer_palette_and_collision_ramp_pure_integer() {
        assert_eq!(LYNX_BUF_WIDTH, 160);
        assert_eq!(LYNX_BUF_HEIGHT, 102);
        assert_eq!(LYNX_BUF_STRIDE, 80);
        assert_eq!(LYNX_BUF_BYTES, 8_160);
        assert_eq!(LYNX_BUF_PIXELS, 16_320);

        assert_eq!(align_dispadr(0x2000), 0x2000);
        assert_eq!(align_dispadr(0x2003), 0x2000);
        assert_eq!(align_dispadr(0xffff), 0xfffc);

        assert_eq!(expand_gbr_rgb888(0x0000), [0, 0, 0]);
        assert_eq!(expand_gbr_rgb888(0x0fff), [255, 255, 255]);
        assert_eq!(expand_gbr_rgb888(0x000f), [255, 0, 0]);
        assert_eq!(expand_gbr_rgb888(0x0f00), [0, 255, 0]);
        assert_eq!(expand_gbr_rgb888(0x00f0), [0, 0, 255]);
        assert_eq!(expand_gbr_rgb888(0x0a53), [51, 170, 85]);

        // All 16 collision IDs have pairwise-distinct RGB888 colours.
        for (i, colour_a) in LYNX_COLLISION_PALETTE.iter().enumerate() {
            for colour_b in &LYNX_COLLISION_PALETTE[i + 1..] {
                assert_ne!(colour_a, colour_b);
            }
        }
        for id in 0..=255u8 {
            assert_eq!(
                collision_id_rgb888(id),
                LYNX_COLLISION_PALETTE[usize::from(id & 0x0f)]
            );
        }
    }

    #[test]
    fn lynx_buffer_4bpp_nibble_packing_collision_and_wraparound() {
        let mut code = Vec::new();
        // Pen 3 = G:$0A (170), B:$05 (85), R:$0C (204) -> [204, 170, 85].
        emit_store(&mut code, 0xfda3, 0x0a);
        emit_store(&mut code, 0xfdb3, 0x5c);
        // Pen 12 = G:$02 (34), B:$0E (238), R:$07 (119) -> [119, 34, 238].
        emit_store(&mut code, 0xfdac, 0x02);
        emit_store(&mut code, 0xfdbc, 0xe7);
        // DISPADR = $2003 (aligns to $2000), VIDBAS = $4000, COLLBAS = $6000.
        emit_store(&mut code, 0xfd94, 0x03);
        emit_store(&mut code, 0xfd95, 0x20);
        emit_store(&mut code, 0xfc08, 0x00);
        emit_store(&mut code, 0xfc09, 0x40);
        emit_store(&mut code, 0xfc0a, 0x00);
        emit_store(&mut code, 0xfc0b, 0x60);
        code.extend_from_slice(&[0x80, 0xfe]); // BRA *

        let mut session = boot_bll(&code);
        run_one_frame(&mut session);

        // High nibble = even pixel (x = 0), low nibble = odd pixel (x = 1).
        session.debug_write_dram(0x2000, 0x3c).unwrap();
        session.debug_write_dram(0x2050, 0xc3).unwrap();
        session.debug_write_dram(0x6000, 0x1f).unwrap();
        // Wrap-around test bytes near $FFFF -> $0000 for Custom($FF80):
        // offset 0 = $FF80 (row 0, x=0..1), offset 127 = $FFFF (row 1, x=94..95),
        // offset 128 = $0000 (row 1, x=96..97).
        session.debug_write_dram(0xff80, 0x3c).unwrap();
        session.debug_write_dram(0xffff, 0xc3).unwrap();
        session.debug_write_dram(0x0000, 0x3c).unwrap();

        let hash_before = session.state_hash().unwrap();

        let disp = session
            .lynx_buffer_view(LynxBufferFollowMode::DispAdr)
            .unwrap();
        assert_eq!(disp.base, 0x2000);
        assert_eq!(disp.raw_base, 0x2003);
        assert!(!disp.is_collision);
        assert_eq!(disp.raw.len(), LYNX_BUF_BYTES);
        assert_eq!(disp.pixels_rgba.len(), LYNX_BUF_PIXELS * 4);
        assert_eq!(disp.index_at(0, 0), Some(0x3));
        assert_eq!(disp.index_at(1, 0), Some(0xc));
        assert_eq!(disp.pixel_rgb(0, 0), Some([204, 170, 85]));
        assert_eq!(disp.pixel_rgb(1, 0), Some([119, 34, 238]));
        assert_eq!(disp.pixel_rgba(0, 0), Some([204, 170, 85, 0xff]));
        assert_eq!(disp.index_at(0, 1), Some(0xc));
        assert_eq!(disp.index_at(1, 1), Some(0x3));
        assert_eq!(disp.index_at(LYNX_BUF_WIDTH, 0), None);
        assert_eq!(disp.index_at(0, LYNX_BUF_HEIGHT), None);

        let coll = session
            .lynx_buffer_view(LynxBufferFollowMode::CollBas)
            .unwrap();
        assert_eq!(coll.base, 0x6000);
        assert!(coll.is_collision);
        assert_eq!(coll.index_at(0, 0), Some(0x1));
        assert_eq!(coll.index_at(1, 0), Some(0xf));
        assert_eq!(coll.pixel_rgb(0, 0), Some(collision_id_rgb888(1)));
        assert_eq!(coll.pixel_rgb(1, 0), Some(collision_id_rgb888(15)));
        assert_eq!(coll.pixel_rgb(2, 0), Some(collision_id_rgb888(0)));

        let wrapped = session
            .lynx_buffer_view(LynxBufferFollowMode::Custom(0xff80))
            .unwrap();
        assert_eq!(wrapped.base, 0xff80);
        assert_eq!(wrapped.raw_base, 0xff80);
        assert!(!wrapped.is_collision);
        assert_eq!(wrapped.raw.len(), LYNX_BUF_BYTES);
        assert_eq!(wrapped.pixels_rgba.len(), LYNX_BUF_PIXELS * 4);
        assert_eq!(wrapped.index_at(0, 0), Some(0x3));
        assert_eq!(wrapped.index_at(1, 0), Some(0xc));
        assert_eq!(wrapped.index_at(94, 1), Some(0xc));
        assert_eq!(wrapped.index_at(95, 1), Some(0x3));
        assert_eq!(wrapped.index_at(96, 1), Some(0x3));
        assert_eq!(wrapped.index_at(97, 1), Some(0xc));
        assert_eq!(wrapped.pixel_rgb(94, 1), Some([119, 34, 238]));
        assert_eq!(wrapped.pixel_rgb(96, 1), Some([204, 170, 85]));

        // Strictly side-effect-free: machine state hash is unchanged after all peeks.
        assert_eq!(session.state_hash().unwrap(), hash_before);
    }

    #[derive(Clone, Copy)]
    struct ExpectedFlipFrame {
        disp: u16,
        disp_prev: u16,
        disp_raw: u16,
        vid: u16,
        vid_prev: u16,
        coll: u16,
        coll_prev: u16,
        pen0: u8,
        coll0: u8,
    }

    fn assert_tracked_frame(tracked: &LynxSession, frame: u64, exp: ExpectedFlipFrame) {
        let disp = tracked
            .lynx_buffer_view(LynxBufferFollowMode::DispAdr)
            .unwrap();
        assert_eq!(
            (disp.base, disp.raw_base, disp.latched_dispadr),
            (exp.disp, exp.disp_raw, exp.disp)
        );
        assert_eq!(
            (disp.frame, disp.flipped, disp.previous_base),
            (frame, true, Some(exp.disp_prev))
        );
        assert_eq!(disp.index_at(0, 0), Some(exp.pen0));

        let vid = tracked
            .lynx_buffer_view(LynxBufferFollowMode::VidBas)
            .unwrap();
        assert_eq!(
            (vid.base, vid.frame, vid.flipped, vid.previous_base),
            (exp.vid, frame, true, Some(exp.vid_prev))
        );

        let coll = tracked
            .lynx_buffer_view(LynxBufferFollowMode::CollBas)
            .unwrap();
        assert!(coll.is_collision);
        assert_eq!(
            (coll.base, coll.frame, coll.flipped, coll.previous_base),
            (exp.coll, frame, true, Some(exp.coll_prev))
        );
        assert_eq!(coll.pixel_rgb(0, 0), Some(collision_id_rgb888(exp.coll0)));
    }

    const EXPECTED_FLIPS: [ExpectedFlipFrame; 4] = [
        ExpectedFlipFrame {
            disp: 0x2000,
            disp_prev: 0x0000,
            disp_raw: 0x2003,
            vid: 0x4000,
            vid_prev: 0x0000,
            coll: 0x6000,
            coll_prev: 0x0000,
            pen0: 0x1,
            coll0: 0x3,
        },
        ExpectedFlipFrame {
            disp: 0x4000,
            disp_prev: 0x2000,
            disp_raw: 0x4002,
            vid: 0x2000,
            vid_prev: 0x4000,
            coll: 0x8000,
            coll_prev: 0x6000,
            pen0: 0x2,
            coll0: 0x5,
        },
        ExpectedFlipFrame {
            disp: 0x2000,
            disp_prev: 0x4000,
            disp_raw: 0x2003,
            vid: 0x4000,
            vid_prev: 0x2000,
            coll: 0x6000,
            coll_prev: 0x8000,
            pen0: 0x1,
            coll0: 0x3,
        },
        ExpectedFlipFrame {
            disp: 0x4000,
            disp_prev: 0x2000,
            disp_raw: 0x4002,
            vid: 0x2000,
            vid_prev: 0x4000,
            coll: 0x8000,
            coll_prev: 0x6000,
            pen0: 0x2,
            coll0: 0x5,
        },
    ];

    #[test]
    fn lynx_double_buffer_auto_follow_tracks_frame_by_frame_flips() {
        let code = double_buffer_program();
        let mut baseline = boot_bll(&code);
        let mut tracked = boot_bll(&code);

        // Seed distinct pixel patterns into both video buffers and both collision buffers.
        for seat in [&mut baseline, &mut tracked] {
            seat.debug_write_dram(0x2000, 0x12).unwrap();
            seat.debug_write_dram(0x4000, 0x21).unwrap();
            seat.debug_write_dram(0x6000, 0x34).unwrap();
            seat.debug_write_dram(0x8000, 0x56).unwrap();
        }

        // Complete the cold power-on lead-in frame so the tracked loop starts on the
        // first aligned VBlank edge (where Timer 2 sets INTRST.2 and fields increments 0 -> 1).
        run_one_frame(&mut baseline);
        run_one_frame(&mut tracked);
        tracked.set_lynx_buffer_flip_tracking(true).unwrap();
        assert!(tracked.lynx_buffer_flip_tracking());

        for (step_idx, exp) in EXPECTED_FLIPS.into_iter().enumerate() {
            run_one_frame(&mut baseline);
            run_one_frame(&mut tracked);
            assert_eq!(tracked.cut(), baseline.cut());
            assert_eq!(tracked.digests(), baseline.digests());
            let hash_before = tracked.state_hash().unwrap();
            assert_eq!(hash_before, baseline.state_hash().unwrap());
            assert_tracked_frame(&tracked, u64::try_from(step_idx + 1).unwrap(), exp);
            assert_eq!(tracked.state_hash().unwrap(), hash_before);
        }

        let log = tracked.lynx_buffer_flips().unwrap();
        assert!(log.enabled);
        assert_eq!(
            (
                log.dispadr.flip_count,
                log.vidbas.flip_count,
                log.collbas.flip_count
            ),
            (4, 4, 4)
        );
        assert_eq!((log.events.len(), log.dropped), (12, 0));
        assert_eq!(log.events[3].buffer, LynxTrackedBuffer::DispAdr);
        assert_eq!(
            (
                log.events[3].previous_base,
                log.events[3].new_base,
                log.events[3].frame
            ),
            (0x2000, 0x4000, 2)
        );
        assert_eq!(log.events[4].buffer, LynxTrackedBuffer::VidBas);
        assert_eq!(
            (log.events[4].previous_base, log.events[4].new_base),
            (0x4000, 0x2000)
        );
        assert_eq!(log.events[5].buffer, LynxTrackedBuffer::CollBas);
        assert_eq!(
            (log.events[5].previous_base, log.events[5].new_base),
            (0x6000, 0x8000)
        );
    }

    #[test]
    fn lynx_buffer_viewer_integrity_gate_and_lifecycle() {
        let code = double_buffer_program();
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let mut session = boot_bll(&code);
            session.enter_claim_for_test(claim);

            assert_eq!(
                session.lynx_buffer_view(LynxBufferFollowMode::DispAdr),
                Err(DebugError::Refused)
            );
            assert_eq!(
                session.lynx_buffer_view(LynxBufferFollowMode::CollBas),
                Err(DebugError::Refused)
            );
            assert_eq!(
                session.lynx_buffer_view(LynxBufferFollowMode::Custom(0x2000)),
                Err(DebugError::Refused)
            );
            assert_eq!(
                session.set_lynx_buffer_flip_tracking(true),
                Err(DebugError::Refused)
            );
            assert_eq!(session.lynx_buffer_flips(), Err(DebugError::Refused));
            assert_eq!(session.active_integrity_claim(), Some(claim));

            // Opening the buffer viewer cleanly leaves claims mode and marks
            // informed presentation (ADR-0027 §11.3).
            session.open_lynx_buffer_viewer_leaving_claim(true).unwrap();
            assert_eq!(session.active_integrity_claim(), None);
            assert!(
                session
                    .integrity()
                    .enhancements
                    .contains(&EnhancementClass::InformedPresentation)
            );
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(DebugError::IntegrityRequiresColdBoot)
            );

            // Probe trait surface mirrors inherent methods.
            {
                let probe = session.probe().unwrap();
                assert!(probe.lynx_buffers_supported());
                assert_eq!(probe.lynx_buffer_flip_tracking(), Some(true));
                let view = probe
                    .lynx_buffer_view(LynxBufferFollowMode::DispAdr)
                    .unwrap();
                assert_eq!(view.width, 160);
                assert_eq!(view.height, 102);
                let log = probe.lynx_buffer_flips().unwrap();
                assert!(log.enabled);
                let epoch_before = log.epoch;
                probe.clear_lynx_buffer_flips().unwrap();
                let cleared = probe.lynx_buffer_flips().unwrap();
                assert!(cleared.events.is_empty());
                assert_ne!(cleared.epoch, epoch_before);
            }

            // Timeline discontinuity (power-on reset) clears flips and bumps epoch.
            run_one_frame(&mut session);
            run_one_frame(&mut session);
            let before_reset = session.lynx_buffer_flips().unwrap();
            assert!(!before_reset.events.is_empty());
            session.reset(ResetKind::PowerOn).unwrap();
            let after_reset = session.lynx_buffer_flips().unwrap();
            assert!(after_reset.events.is_empty());
            assert_ne!(after_reset.epoch, before_reset.epoch);

            // Disabling tracking releases the tracker cleanly.
            session.set_lynx_buffer_flip_tracking(false).unwrap();
            assert!(!session.lynx_buffer_flip_tracking());
            assert_eq!(session.lynx_buffer_flips(), Err(DebugError::Unavailable));
        }
    }
}
