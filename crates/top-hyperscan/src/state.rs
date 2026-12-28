// SPDX-License-Identifier: MPL-2.0
//! Portable `Pod` state snapshots and validation for the `HyperScan` K4386
//! board (`HSBD` v1) and optical drive (`HSCD` v1), registered in
//! `schemas/hyperscan.lock`.

use alloc::vec::Vec;

use top_disc::{DiscSet, Lid};
use top_score7::{Kind, RequestState, Score7};
use top_spg290::cd::DriveStatus;
use top_spg290::video::PPU;
use top_spg290::{CdRequestState, PpuRequestState, Spg290, SpuRequestState, TICKS_PER_SECOND};
use top_state::{Pod, StateError};

use crate::{
    AUDIO_PERIOD, Arbiter, CD_SECTOR_1X_TICKS, CDDA_SAMPLE_TICKS, CdDrive, DrivePhase, Grant,
    HyperScan, Master, SEEK_MAX_TICKS, SPIN_UP_TICKS, StereoResampler,
};

const MAX_LEAD_OUT_FRAMES: u32 = 450_000;
const MAX_HEAD_POS: u32 = 7_500 + MAX_LEAD_OUT_FRAMES + 6_750;

/// Active CD-DA sector buffer size in bytes (`588` stereo pairs × 4 bytes).
pub const CDDA_BYTES: usize = 588 * 4;

/// `Pod` encoding of an active arbiter bus grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GrantState {
    #[id(1)]
    master: u8,
    #[id(2)]
    request: RequestState,
    #[id(3)]
    waits: u8,
    #[id(4)]
    picture: Option<PpuRequestState>,
    #[id(5)]
    audio: Option<SpuRequestState>,
    #[id(6)]
    cd: Option<CdRequestState>,
}

#[allow(clippy::derivable_impls)]
impl Default for GrantState {
    fn default() -> Self {
        Self {
            master: 0,
            request: RequestState::default(),
            waits: 0,
            picture: None,
            audio: None,
            cd: None,
        }
    }
}

/// Scalar board state (`HSBD` v1): cut, arbiter and 48 kHz stereo resampler.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardState {
    #[id(1)]
    pub now: u64,
    #[id(2)]
    extra_waits: u8,
    #[id(3)]
    held: Option<GrantState>,
    #[id(4)]
    queued: Option<RequestState>,
    #[id(5)]
    next: u8,
    #[id(6)]
    audio_index: u64,
    #[id(7)]
    audio_at: u64,
    #[id(8)]
    audio_sum: [i64; 2],
    #[id(9)]
    audio_held: [i16; 2],
}

/// Scalar optical drive state (`HSCD` v1): lid, mechanical phase, head cursor
/// and CD-DA playback cursor (paired with the 2,352-byte CD-DA sector block).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct DriveState {
    #[id(1)]
    pub lid_open: bool,
    #[id(2)]
    pub lid_disc: Option<u8>,
    #[id(3)]
    phase_tag: u8,
    #[id(4)]
    seek_target: u32,
    #[id(5)]
    phase_remaining: u64,
    #[id(6)]
    speed: u8,
    #[id(7)]
    head_pos: u32,
    #[id(8)]
    sector_remaining: u64,
    #[id(9)]
    cdda_len: u16,
    #[id(10)]
    cdda_cursor: u16,
    #[id(11)]
    cdda_remaining: u64,
    #[id(12)]
    cdda_held: [i16; 2],
}

const fn encode_master(master: Master) -> u8 {
    match master {
        Master::Cpu => 0,
        Master::Dma => 1,
        Master::Ppu => 2,
        Master::Spu => 3,
        Master::Cd => 4,
        Master::Tv => 5,
    }
}

const fn decode_master(raw: u8) -> Result<Master, StateError> {
    match raw {
        0 => Ok(Master::Cpu),
        1 => Ok(Master::Dma),
        2 => Ok(Master::Ppu),
        3 => Ok(Master::Spu),
        4 => Ok(Master::Cd),
        5 => Ok(Master::Tv),
        _ => Err(StateError::InvalidScalar),
    }
}

fn encode_grant(g: Grant) -> GrantState {
    GrantState {
        master: encode_master(g.master),
        request: RequestState::from_request(g.request),
        waits: g.waits,
        picture: g.picture.map(PpuRequestState::from_request),
        audio: g.audio.map(SpuRequestState::from_request),
        cd: g.cd.map(CdRequestState::from_request),
    }
}

fn decode_grant(s: GrantState) -> Result<Grant, StateError> {
    let master = decode_master(s.master)?;
    let request = s.request.to_request()?;
    if s.picture.is_some() != (master == Master::Ppu)
        || s.audio.is_some() != (master == Master::Spu)
        || s.cd.is_some() != (master == Master::Cd)
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(Grant {
        master,
        request,
        waits: s.waits,
        picture: s.picture.map(PpuRequestState::to_request),
        audio: s.audio.map(SpuRequestState::to_request).transpose()?,
        cd: s.cd.map(CdRequestState::to_request).transpose()?,
    })
}

fn validate_board(b: &BoardState) -> Result<(), StateError> {
    let Some(lo) = b.audio_index.checked_mul(AUDIO_PERIOD) else {
        return Err(StateError::InvalidScalar);
    };
    let Some(hi) = b
        .audio_index
        .checked_add(1)
        .and_then(|n| n.checked_mul(AUDIO_PERIOD))
    else {
        return Err(StateError::InvalidScalar);
    };
    if b.now >= u64::MAX - TICKS_PER_SECOND
        || b.next >= 5
        || b.audio_at != b.now
        || b.now < lo
        || b.now >= hi
    {
        return Err(StateError::InvalidScalar);
    }
    let max_area = 32_768_u64.saturating_mul(b.now - lo);
    if b.audio_sum.iter().any(|&a| a.unsigned_abs() > max_area) {
        return Err(StateError::InvalidScalar);
    }
    if let Some(g) = b.held {
        let _ = decode_grant(g)?;
    }
    if let Some(q) = b.queued {
        let req = q.to_request()?;
        if req.kind == Kind::Fetch
            || (req.address >= 0x0100_0000 && !(PPU + 0x1000..PPU + 0x2000).contains(&req.address))
        {
            return Err(StateError::InvalidScalar);
        }
    }
    Ok(())
}

fn decode_drive_phase(d: &DriveState) -> Result<DrivePhase, StateError> {
    let phase = match d.phase_tag {
        0 => DrivePhase::LidOpen,
        1 => DrivePhase::NoDisc,
        2 => DrivePhase::SpinUp {
            remaining: d.phase_remaining,
        },
        3 => DrivePhase::Tracking,
        4 => DrivePhase::Seeking {
            target: d.seek_target,
            remaining: d.phase_remaining,
        },
        _ => return Err(StateError::InvalidScalar),
    };
    let lid_ok = match phase {
        DrivePhase::LidOpen => d.lid_open,
        DrivePhase::NoDisc => !d.lid_open && d.lid_disc.is_none(),
        DrivePhase::SpinUp { .. } | DrivePhase::Tracking | DrivePhase::Seeking { .. } => {
            !d.lid_open && d.lid_disc.is_some()
        }
    };
    if !lid_ok {
        return Err(StateError::InvalidScalar);
    }
    Ok(phase)
}

const fn phase_to_status(phase: DrivePhase) -> DriveStatus {
    match phase {
        DrivePhase::LidOpen => DriveStatus::LidOpen,
        DrivePhase::NoDisc => DriveStatus::NoDisc,
        DrivePhase::SpinUp { .. } => DriveStatus::SpinningUp,
        DrivePhase::Seeking { .. } => DriveStatus::Seeking,
        DrivePhase::Tracking => DriveStatus::Ready,
    }
}

fn validate_drive(d: &DriveState, disc_count: usize) -> Result<DrivePhase, StateError> {
    if !matches!(d.speed, 1 | 2 | 4 | 8)
        || d.head_pos >= MAX_HEAD_POS
        || d.seek_target >= MAX_LEAD_OUT_FRAMES
        || d.phase_remaining > SPIN_UP_TICKS + SEEK_MAX_TICKS
        || d.sector_remaining > CD_SECTOR_1X_TICKS
        || d.cdda_remaining > CDDA_SAMPLE_TICKS
        || d.cdda_len > 588
        || d.cdda_cursor > d.cdda_len
        || d.lid_disc.is_some_and(|idx| usize::from(idx) >= disc_count)
    {
        return Err(StateError::InvalidScalar);
    }
    decode_drive_phase(d)
}

impl HyperScan {
    /// Capture scalar board state (`HSBD` v1).
    #[must_use]
    pub fn board_state(&self) -> BoardState {
        BoardState {
            now: self.now,
            extra_waits: self.arbiter.extra_waits,
            held: self.arbiter.held.map(encode_grant),
            queued: self.arbiter.queued.map(RequestState::from_request),
            next: u8::try_from(self.arbiter.next).unwrap_or(0),
            audio_index: self.audio.index,
            audio_at: self.audio.at,
            audio_sum: self.audio.sum,
            audio_held: self.audio.held,
        }
    }

    /// Capture scalar optical drive state (`HSCD` v1).
    #[must_use]
    pub fn drive_state(&self) -> DriveState {
        let (phase_tag, seek_target, phase_remaining) = match self.cd.phase {
            DrivePhase::LidOpen => (0, 0, 0),
            DrivePhase::NoDisc => (1, 0, 0),
            DrivePhase::SpinUp { remaining } => (2, 0, remaining),
            DrivePhase::Tracking => (3, 0, 0),
            DrivePhase::Seeking { target, remaining } => (4, target, remaining),
        };
        DriveState {
            lid_open: self.cd.lid.is_open(),
            lid_disc: self.cd.lid.disc(),
            phase_tag,
            seek_target,
            phase_remaining,
            speed: self.cd.speed,
            head_pos: self.cd.head_pos,
            sector_remaining: self.cd.sector_remaining,
            cdda_len: u16::try_from(self.cd.cdda_samples.len()).unwrap_or(0),
            cdda_cursor: self.cd.cdda_cursor,
            cdda_remaining: self.cd.cdda_remaining,
            cdda_held: self.cd.cdda_held,
        }
    }

    /// Export active CD-DA sector samples as little-endian `[i16; 2]` pairs,
    /// zero-padded to [`CDDA_BYTES`].
    pub fn write_cdda_buf(&self, out: &mut [u8; CDDA_BYTES]) {
        out.fill(0);
        let mut off = 0;
        for &[l, r] in self.cd.cdda_samples.iter().take(588) {
            out[off..off + 2].copy_from_slice(&l.to_le_bytes());
            out[off + 2..off + 4].copy_from_slice(&r.to_le_bytes());
            off += 4;
        }
    }

    /// Validate board, CPU, SPG290A and drive scalars together against a launch's
    /// disc count before mutating any live state.
    ///
    /// # Errors
    /// Rejects any invalid scalar or cross-chip inconsistency.
    pub fn validate_state(
        board: &BoardState,
        cpu: &top_score7::Snapshot,
        soc: &top_spg290::Snapshot,
        drive: &DriveState,
        disc_count: usize,
    ) -> Result<(), StateError> {
        validate_board(board)?;
        Score7::validate_snapshot(cpu)?;
        Spg290::validate_snapshot(soc)?;
        let phase = validate_drive(drive, disc_count)?;
        if soc.cd_drive_status()? != phase_to_status(phase) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Reconstruct a live [`HyperScan`] board from validated scalars, internal
    /// memory blocks and the host [`DiscSet`].
    ///
    /// # Errors
    /// Rejects invalid scalars, mismatched block sizes or an out-of-range disc
    /// index.
    #[allow(clippy::too_many_arguments)]
    pub fn from_state(
        board: &BoardState,
        cpu_snap: &top_score7::Snapshot,
        soc_snap: &top_spg290::Snapshot,
        drive: &DriveState,
        discs: &DiscSet,
        icache: &[u8],
        dcache: &[u8],
        ppu_ram: &[u8],
        ppu_frame: &[u8],
        cd_dsp_ram: &[u8],
        cd_staged: &[u8],
        cdda_buf: &[u8],
    ) -> Result<Self, StateError> {
        let cdda_buf: &[u8; CDDA_BYTES] = cdda_buf.try_into().map_err(|_| StateError::Layout)?;
        Self::validate_state(board, cpu_snap, soc_snap, drive, discs.discs().len())?;
        let cpu = Score7::from_snapshot(cpu_snap, icache, dcache)?;
        let soc = Spg290::from_snapshot(soc_snap, ppu_ram, ppu_frame, cd_dsp_ram, cd_staged)?;
        let phase = decode_drive_phase(drive)?;
        let lid = Lid::from_parts(discs, drive.lid_open, drive.lid_disc)
            .ok_or(StateError::InvalidScalar)?;
        let mut cdda_samples = Vec::with_capacity(usize::from(drive.cdda_len));
        for i in 0..usize::from(drive.cdda_len) {
            let off = i * 4;
            let l = i16::from_le_bytes([cdda_buf[off], cdda_buf[off + 1]]);
            let r = i16::from_le_bytes([cdda_buf[off + 2], cdda_buf[off + 3]]);
            cdda_samples.push([l, r]);
        }
        let cd = CdDrive {
            lid,
            phase,
            speed: drive.speed,
            head_pos: drive.head_pos,
            sector_remaining: drive.sector_remaining,
            cdda_samples,
            cdda_cursor: drive.cdda_cursor,
            cdda_remaining: drive.cdda_remaining,
            cdda_held: drive.cdda_held,
        };
        let arbiter = Arbiter {
            extra_waits: board.extra_waits,
            held: board.held.map(decode_grant).transpose()?,
            queued: board.queued.map(RequestState::to_request).transpose()?,
            next: usize::from(board.next),
        };
        let audio = StereoResampler {
            index: board.audio_index,
            at: board.audio_at,
            sum: board.audio_sum,
            held: board.audio_held,
        };
        Ok(Self {
            cpu,
            soc,
            arbiter,
            cd,
            now: board.now,
            audio,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Memory;

    #[test]
    fn hostile_board_drive_scalars_and_mismatched_cpu_grant_are_safe() {
        let board = HyperScan::default();
        let base_board = board.board_state();
        let base_cpu = board.cpu().snapshot();
        let base_soc = board.soc.snapshot();
        let base_drive = board.drive_state();
        assert!(
            HyperScan::validate_state(&base_board, &base_cpu, &base_soc, &base_drive, 0).is_ok()
        );

        let mut bad_sum = base_board;
        bad_sum.audio_sum = [i64::MAX, 0];
        assert_eq!(
            HyperScan::validate_state(&bad_sum, &base_cpu, &base_soc, &base_drive, 0),
            Err(StateError::InvalidScalar)
        );

        let mut bad_head = base_drive;
        bad_head.head_pos = u32::MAX;
        assert_eq!(
            HyperScan::validate_state(&base_board, &base_cpu, &base_soc, &bad_head, 0),
            Err(StateError::InvalidScalar)
        );

        let mut bad_seek = base_drive;
        bad_seek.seek_target = MAX_LEAD_OUT_FRAMES;
        assert_eq!(
            HyperScan::validate_state(&base_board, &base_cpu, &base_soc, &bad_seek, 0),
            Err(StateError::InvalidScalar)
        );

        let mut bad_phase = base_drive;
        bad_phase.phase_remaining = SPIN_UP_TICKS + SEEK_MAX_TICKS + 1;
        assert_eq!(
            HyperScan::validate_state(&base_board, &base_cpu, &base_soc, &bad_phase, 0),
            Err(StateError::InvalidScalar)
        );

        // Crafted Cpu held grant whose request does not match CPU's next request must not panic.
        let mut crafted = base_board;
        crafted.held = Some(GrantState {
            master: 0,
            request: RequestState::from_request(top_score7::Request {
                kind: Kind::Load,
                address: 0x8000_0123,
                data: 0,
                mask: u32::MAX,
            }),
            waits: 0,
            picture: None,
            audio: None,
            cd: None,
        });
        assert!(HyperScan::validate_state(&crafted, &base_cpu, &base_soc, &base_drive, 0).is_ok());

        let icache = [0_u8; top_score7::CACHE_BYTES];
        let dcache = [0_u8; top_score7::CACHE_BYTES];
        let ppu_ram = alloc::vec![0_u8; top_spg290::PPU_RAM_BYTES];
        let ppu_frame = alloc::vec![0_u8; top_spg290::PPU_FRAME_BYTES];
        let cd_dsp = alloc::vec![0_u8; top_spg290::CD_DSP_RAM_BYTES];
        let cd_staged = alloc::vec![0_u8; top_spg290::CD_STAGED_BYTES];
        let cdda = [0_u8; CDDA_BYTES];
        let mut live = HyperScan::from_state(
            &crafted,
            &base_cpu,
            &base_soc,
            &base_drive,
            &DiscSet::default(),
            &icache,
            &dcache,
            &ppu_ram,
            &ppu_frame,
            &cd_dsp,
            &cd_staged,
            &cdda,
        )
        .unwrap();
        let mut ram = [0_u8; 64];
        let rom = [0_u8; 64];
        let mut mem = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        for _ in 0..5_000 {
            let _ = live.tick(&mut mem);
        }
    }
}
