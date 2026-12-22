// SPDX-License-Identifier: MPL-2.0
//! `Stateful`, `FileMachine`, and savestate identity for `System<Tdo>` (ADR-0026).

use sha2::{Digest as _, Sha256};

use top_arm::armv3::{Arm60, Arm60State};
use top_clio::{self, ClioState};
use top_dspp::{self, DsppState};
use top_madam::{
    self, AUDIO_INTER_BURST_B_TICKS, MAX_CEL_DELAY_B_TICKS, MAX_MATRIX_DELAY_B_TICKS, MadamState,
    MatrixPhase,
};
use top_state::{
    Form, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_tdo::audio::{AUDIO_CHUNK, AUDIO_VERSION, TdoAudioState};
use top_tdo::pbus_chain::{PBUS_CHUNK, PBUS_VERSION, TdoPbusState};
use top_time::{TdoStandard, TdoTimebase, Time};

use super::{
    bus::{self, TdoBoardState},
    config::{ROM_LEN, TdoConfig, TdoFirmware},
    machine::{BEHAVIOUR_EPOCH, POLICY, Tdo, TdoMachine},
    xbus::{
        DRIVE_CHUNK, DRIVE_VERSION, MeiDriveState, TdoDisc, XBUS_CHUNK, XBUS_VERSION,
        XbusFabricState,
    },
};
use crate::System;

/// Board chunk tag (`TDOB`, path `[0, 0, 0, 0]`).
pub const BOARD_CHUNK: [u8; 4] = *b"TDOB";
/// Board chunk version.
pub const BOARD_VERSION: u16 = 2;
/// ARM60 chunk tag (`ARM6`, path `[1, 0, 0, 0]`).
pub const ARM_CHUNK: [u8; 4] = *b"ARM6";
/// ARM60 chunk version.
pub const ARM_VERSION: u16 = 1;

const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
const ARM_PATH: [u8; 4] = [1, 0, 0, 0];
const MADAM_PATH: [u8; 4] = [2, 0, 0, 0];
const CLIO_PATH: [u8; 4] = [3, 0, 0, 0];
const DSPP_PATH: [u8; 4] = [4, 0, 0, 0];
const XBUS_PATH: [u8; 4] = [5, 0, 0, 0];
const DRIVE_PATH: [u8; 4] = [5, 1, 0, 0];
const PBUS_PATH: [u8; 4] = [6, 0, 0, 0];
const AUDIO_PATH: [u8; 4] = [7, 0, 0, 0];
const MAX_CPU_B_TICKS: u64 = 4 * (0x1F + 2);

/// Construction-bound machine identity parameters for `TdoMachine`.
pub struct TdoParameters {
    pub(super) config: TdoConfig,
    pub(super) has_disc: bool,
    pub(super) disc_lead_out: u32,
    media: [Medium; 3],
    media_len: usize,
    identity_bytes: [u8; 113],
}

impl TdoParameters {
    #[must_use]
    pub(super) fn new(config: TdoConfig, firmware: &TdoFirmware, disc: Option<&TdoDisc>) -> Self {
        let timebase = TdoTimebase::new(config.profile.standard());
        let standard_tag = match config.profile.standard() {
            TdoStandard::Ntsc => 0,
            TdoStandard::Pal => 1,
        };
        let (has_disc, disc_lead_out, disc_hash) = match disc {
            Some(mounted) => (true, mounted.lead_out(), mounted.manifest_digest()),
            None => (false, 0, [0; 32]),
        };
        let mut identity_bytes = [0u8; 113];
        identity_bytes[0] = config.profile as u8;
        identity_bytes[1] = config.profile.asic() as u8;
        identity_bytes[2] = standard_tag;
        identity_bytes[3] = config.multiplier as u8;
        identity_bytes[4] = firmware.class() as u8;
        identity_bytes[5] = u8::from(firmware.rom2_sha256().is_some());
        identity_bytes[6..14].copy_from_slice(&timebase.ticks_per_second().to_le_bytes());
        identity_bytes[14..46].copy_from_slice(&firmware.rom1_sha256());
        let rom2_hash = firmware.rom2_sha256().unwrap_or([0; 32]);
        identity_bytes[46..78].copy_from_slice(&rom2_hash);
        // Machine-affecting enhancement policies bound into identity (ADR-0026 / ADR-0005).
        identity_bytes[78] = config.cd_speed as u8;
        identity_bytes[79] = config.cel_speed as u8;
        identity_bytes[80] = u8::from(has_disc);
        identity_bytes[81..113].copy_from_slice(&disc_hash);

        let mut media = core::array::from_fn(|_| Medium {
            hash: [0; 32],
            len: 0,
        });
        let mut media_len = 0;
        media[media_len] = Medium {
            hash: firmware.rom1_sha256(),
            len: ROM_LEN as u64,
        };
        media_len += 1;
        if let Some(hash) = firmware.rom2_sha256() {
            media[media_len] = Medium {
                hash,
                len: ROM_LEN as u64,
            };
            media_len += 1;
        }
        if has_disc {
            media[media_len] = Medium {
                hash: disc_hash,
                len: u64::from(disc_lead_out).saturating_mul(2352),
            };
            media_len += 1;
        }

        Self {
            config,
            has_disc,
            disc_lead_out,
            media,
            media_len,
            identity_bytes,
        }
    }

    #[must_use]
    pub(super) fn fingerprint(&self) -> [u8; 16] {
        let mut digest = Sha256::new();
        digest.update(b"tdo");
        digest.update(POLICY);
        digest.update(BEHAVIOUR_EPOCH.to_le_bytes());
        digest.update(self.config.seed.to_le_bytes());
        digest.update(self.identity_bytes);
        let mut fingerprint = [0u8; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        fingerprint
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn {
                seed: self.config.seed,
                ..PowerOn::default()
            },
            fields: &[
                IdentityField {
                    name: "machine",
                    bytes: b"tdo",
                },
                IdentityField {
                    name: "composition",
                    bytes: POLICY,
                },
                IdentityField {
                    name: "profile, asic, clock, firmware",
                    bytes: &self.identity_bytes,
                },
            ],
            manifest: &self.media[..self.media_len],
        })
    }
}

/// Complete scalar snapshot of a [`TdoMachine`], covering all nine
/// ADR-0026 chunks (`TDOB`, `ARM6`, `MADA`, `CLIO`, `DSPP`, `TXBS`, `TDRV`, `TPBS`, `TAUD`).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TdoScalars {
    #[id(1)]
    pub board: TdoBoardState,
    #[id(2)]
    pub arm: Arm60State,
    #[id(3)]
    pub madam: MadamState,
    #[id(4)]
    pub clio: ClioState,
    #[id(5)]
    pub xbus: XbusFabricState,
    #[id(6)]
    pub drive: MeiDriveState,
    /// Control-port link and joypad latches.
    #[id(7)]
    pub pbus: TdoPbusState,
    /// Embedded DSPP state, memories, FIFOs, and DAC latches.
    #[id(8)]
    pub dspp: DsppState,
    /// Exact `147/160` 48 kHz audio resampler and audio-clock frontiers.
    #[id(9)]
    pub audio: TdoAudioState,
}

impl TdoMachine {
    #[must_use]
    pub(super) fn scalars(&self) -> TdoScalars {
        TdoScalars {
            board: self.bus.board,
            arm: *self.arm.state(),
            madam: *self.bus.madam.state(),
            clio: *self.bus.clio.state(),
            xbus: *self.bus.xbus.state(),
            drive: *self.bus.drive.state(),
            pbus: self.bus.pbus,
            dspp: *self.bus.dspp.state(),
            audio: self.bus.audio,
        }
    }
}

impl Stateful for TdoMachine {
    type Scalars = TdoScalars;
    type Config = TdoParameters;
    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &TdoParameters {
        &self.parameters
    }

    fn save_scalars(&self, out: &mut TdoScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &TdoScalars) {
        self.bus.board = src.board;
        self.bus.pbus = src.pbus;
        self.bus.audio = src.audio;
        self.bus.pcm.sync_index(src.audio.output_index);
        self.arm.load_scalars(&src.arm);
        self.bus
            .madam
            .load_state(src.madam)
            .expect("validated MADAM state");
        self.bus
            .clio
            .load_state(src.clio)
            .expect("validated CLIO state");
        self.bus
            .dspp
            .load_state(&src.dspp)
            .expect("validated DSPP state");
        self.bus
            .xbus
            .load_state(src.xbus)
            .expect("validated XBUS fabric state");
        self.bus
            .drive
            .load_state(src.drive)
            .expect("validated MEI drive state");
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<TdoBoardState>(w, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        describe::<Arm60State>(w, ARM_PATH, ARM_CHUNK, ARM_VERSION);
        describe::<MadamState>(w, MADAM_PATH, top_madam::CHUNK, top_madam::VERSION);
        describe::<ClioState>(w, CLIO_PATH, top_clio::CHUNK, top_clio::VERSION);
        describe::<DsppState>(w, DSPP_PATH, top_dspp::CHUNK, top_dspp::VERSION);
        describe::<XbusFabricState>(w, XBUS_PATH, XBUS_CHUNK, XBUS_VERSION);
        describe::<MeiDriveState>(w, DRIVE_PATH, DRIVE_CHUNK, DRIVE_VERSION);
        describe::<TdoPbusState>(w, PBUS_PATH, PBUS_CHUNK, PBUS_VERSION);
        describe::<TdoAudioState>(w, AUDIO_PATH, AUDIO_CHUNK, AUDIO_VERSION);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &TdoScalars, mut f: F) {
        hash(&mut f, BOARD_PATH, BOARD_CHUNK, &s.board);
        hash(&mut f, ARM_PATH, ARM_CHUNK, &s.arm);
        hash(&mut f, MADAM_PATH, top_madam::CHUNK, &s.madam);
        hash(&mut f, CLIO_PATH, top_clio::CHUNK, &s.clio);
        hash(&mut f, DSPP_PATH, top_dspp::CHUNK, &s.dspp);
        hash(&mut f, XBUS_PATH, XBUS_CHUNK, &s.xbus);
        hash(&mut f, DRIVE_PATH, DRIVE_CHUNK, &s.drive);
        hash(&mut f, PBUS_PATH, PBUS_CHUNK, &s.pbus);
        hash(&mut f, AUDIO_PATH, AUDIO_CHUNK, &s.audio);
    }

    fn validate(s: &TdoScalars, config: &TdoParameters) -> Result<(), StateError> {
        s.board.validate()?;
        Arm60::validate(&s.arm, &Self::arm_config())?;
        s.madam.validate()?;
        s.clio.validate()?;
        s.dspp.validate()?;
        s.xbus.validate()?;
        s.drive
            .validate_with_disc(config.has_disc, config.disc_lead_out)?;
        s.pbus
            .validate(TdoTimebase::new(config.config.profile.standard()))?;
        s.audio.validate()?;
        let grant = s.madam.active_dma_effect();
        if (s.pbus.frame_open() && !s.madam.pbus_requested())
            || (s.madam.pbus_effect().is_some() && s.pbus.next_edge().is_some())
            || (grant.is_some() && (s.board.in_flight_active || s.board.arm_swap_locked))
            || (s.board.arm_retry_at.is_some() && s.board.arm_retry_at != grant)
            || ((s.board.in_flight_active || s.board.arm_swap_locked)
                && s.board.arm_swap_locked != matches!(s.board.in_flight_kind, 6 | 7))
            || (s.xbus.dma_active
                && !s.xbus.dma_write
                && s.xbus.dma_generation != s.drive.media_generation)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &TdoScalars, config: &TdoParameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let timebase = TdoTimebase::new(config.config.profile.standard());
        if !timebase.is_live(cut) {
            return Err(StateError::InvalidScalar);
        }
        let (_, bus_period) = config.config.multiplier.arm_bus_periods(timebase);
        let dma_duration = s.madam.active_dma_ticks(
            u64::from(bus_period),
            config.config.cel_speed.madam_policy(),
        );
        let gap_duration = AUDIO_INTER_BURST_B_TICKS.saturating_mul(u64::from(bus_period));
        let cel_delay_bound = MAX_CEL_DELAY_B_TICKS.saturating_mul(u64::from(bus_period));
        let matrix_delay_bound = MAX_MATRIX_DELAY_B_TICKS.saturating_mul(u64::from(bus_period));
        let matrix_phase = s.madam.matrix_phase();
        let bad_matrix_cut = match matrix_phase {
            MatrixPhase::Idle => false,
            MatrixPhase::Running => {
                s.madam.matrix_early_at() < cut.edge
                    || s.madam.matrix_ready_at() < cut.edge
                    || s.madam.matrix_early_at() > cut.edge.saturating_add(matrix_delay_bound)
                    || s.madam.matrix_ready_at() > cut.edge.saturating_add(matrix_delay_bound)
            }
            MatrixPhase::Finishing => {
                s.madam.matrix_early_at() > cut.edge
                    || s.madam.matrix_ready_at() < cut.edge
                    || s.madam.matrix_ready_at() > cut.edge.saturating_add(matrix_delay_bound)
            }
        };
        if s.madam.active_dma_effect().is_some_and(|effect| {
            effect < cut.edge
                || effect - cut.edge > dma_duration
                || effect
                    .checked_sub(dma_duration)
                    .is_none_or(|grant| grant < s.board.in_flight_end)
        }) || s.madam.audio_gap_until() > cut.edge.saturating_add(gap_duration)
            || s.madam.cel_ready_at() > cut.edge.saturating_add(cel_delay_bound)
            || bad_matrix_cut
            || s.board.in_flight_end
                > cut
                    .edge
                    .saturating_add(MAX_CPU_B_TICKS * u64::from(bus_period))
        {
            return Err(StateError::InvalidScalar);
        }
        s.board.validate_cut(cut.edge)?;
        s.pbus.validate_cut(cut.edge, u64::from(timebase.dspp()))?;
        s.audio.validate_cut(cut.edge, timebase)
    }

    top_state::ordered_blocks!(
        bus.dram => bus::DRAM_ID,
        bus.vram => bus::VRAM_ID,
        bus.nvram => bus::NVRAM_ID,
        bus.sam => bus::SAM_ID,
        bus.drive_buf => bus::DRIVE_BUF_ID,
    );
}

impl FileMachine for TdoMachine {
    fn visit<V: Visitor>(s: &mut TdoScalars, v: &mut V) -> Result<(), Error> {
        visit(v, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION, &mut s.board)?;
        visit(v, ARM_PATH, ARM_CHUNK, ARM_VERSION, &mut s.arm)?;
        visit(
            v,
            MADAM_PATH,
            top_madam::CHUNK,
            top_madam::VERSION,
            &mut s.madam,
        )?;
        visit(
            v,
            CLIO_PATH,
            top_clio::CHUNK,
            top_clio::VERSION,
            &mut s.clio,
        )?;
        visit(
            v,
            DSPP_PATH,
            top_dspp::CHUNK,
            top_dspp::VERSION,
            &mut s.dspp,
        )?;
        visit(v, XBUS_PATH, XBUS_CHUNK, XBUS_VERSION, &mut s.xbus)?;
        visit(v, DRIVE_PATH, DRIVE_CHUNK, DRIVE_VERSION, &mut s.drive)?;
        visit(v, PBUS_PATH, PBUS_CHUNK, PBUS_VERSION, &mut s.pbus)?;
        visit(v, AUDIO_PATH, AUDIO_CHUNK, AUDIO_VERSION, &mut s.audio)
    }
}

fn describe<T: Pod>(w: &mut impl Put, path: [u8; 4], tag: [u8; 4], version: u16) {
    w.put(&path);
    w.put(&tag);
    version.put(w);
    T::describe(w);
}

fn hash<T: Pod>(f: &mut impl FnMut([u8; 4], [u8; 4], u64), path: [u8; 4], tag: [u8; 4], value: &T) {
    f(path, tag, top_state::scalar_hash(path, tag, value));
}

fn visit<T: Pod>(
    v: &mut impl Visitor,
    path: [u8; 4],
    tag: [u8; 4],
    version: u16,
    value: &mut T,
) -> Result<(), Error> {
    v.instance(
        path,
        &Schema {
            tag,
            version,
            previous: None,
        },
        value,
    )
}

/// Reusable File serializer and decode staging area for [`System<Tdo>`].
pub struct TdoFileTools {
    scratch: Scratch<TdoMachine>,
    directory: Directory,
    /// Upper bound in bytes required for `tdo_save_file`.
    pub bound: usize,
}

impl System<Tdo> {
    /// Upper bound in bytes required for `tdo_save_positional`.
    #[must_use]
    pub const fn tdo_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Encodes a bounded `Positional` snapshot of the current cut into `out`.
    ///
    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn tdo_save_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Decodes and validates a `Positional` snapshot before committing live state.
    ///
    /// # Errors
    /// Refuses incompatible identity or invalid input without mutating live state.
    pub fn tdo_load_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, input, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Allocates reusable scratch and chunk-directory buffers for File save/load.
    ///
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn tdo_file_tools(&self) -> Result<TdoFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .parameters
            .with_identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(TdoFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// Encodes a versioned `File` savestate into `out` and returns bytes written.
    ///
    /// # Errors
    /// Refuses a provisional cut, unregistered schema, or short buffer.
    pub fn tdo_save_file(&self, out: &mut [u8], tools: &mut TdoFileTools) -> Result<usize, Error> {
        self.machine
            .sys
            .parameters
            .with_identity(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// Validates and restores a versioned `File` savestate atomically.
    ///
    /// # Errors
    /// Refuses mismatched identity, unknown schema, or invalid state without
    /// mutating live state.
    pub fn tdo_load_file(
        &mut self,
        input: &[u8],
        tools: &mut TdoFileTools,
    ) -> Result<LoadReport, Error> {
        let params = &self.machine.sys.parameters;
        let identity_copy = TdoParameters {
            config: params.config,
            has_disc: params.has_disc,
            disc_lead_out: params.disc_lead_out,
            media: params.media.each_ref().map(|medium| Medium {
                hash: medium.hash,
                len: medium.len,
            }),
            media_len: params.media_len,
            identity_bytes: params.identity_bytes,
        };
        let report = identity_copy.with_identity(|id| {
            file::decode(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}
