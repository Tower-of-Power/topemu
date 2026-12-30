// SPDX-License-Identifier: MPL-2.0
//! Savestate file framing, configuration identity, and mounted-media digests
//! for `System<Md>`.
//!
//! [`System::mounted_media`] reports every mounted medium and firmware image in
//! a stable order: console-slot cartridge, fitted pass-through cartridge, Power
//! Base Converter card, TMSS boot ROM, SVP internal ROM. The underlying
//! `Configuration.media` vector keeps its historical insertion order for
//! savestate identity and [`System::content_hash`].
use super::{Board, Md, MdIsland, MdMachine, MdScalars, System, chips, pbc};
use crate::md::{BUSREQ, MAIN_CLOCK, MAIN_CONFIG, SOUND_CLOCK, scheduler::Mode};
use alloc::{sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_bus::{RecordPhase, SampleAt};
use top_state::file::{
    self, Directory, Error, FileMachine, FillProfile, Identity, IdentityField, LoadReport,
    MediaPolicy, Medium, PowerOn, Schema, SessionChunk, Visitor,
};
use top_state::{Pod, Put, Scratch, StateError, Stateful};
use top_time::{DomainId, Time};

use crate::{Composition, TableKind};

pub(super) const TABLE_REVISION: u64 = 2;

#[derive(Default)]
struct ConfigBytes(Vec<u8>);
impl Put for ConfigBytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Role of a mounted medium or firmware image in a Mega Drive machine.
///
/// Variants are ordered in the canonical order returned by
/// [`System::mounted_media`]: console-slot cartridge, fitted pass-through
/// cartridge, Power Base Converter card, TMSS boot ROM, SVP internal ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum MdMediumRole {
    /// Cartridge in the console slot (also the base ROM of an XBAND or lock-on
    /// unit, and an SMS cartridge in the Power Base Converter).
    Cartridge,
    /// Cartridge fitted to the pass-through edge of the console-slot unit
    /// (an XBAND game or a lock-on top cartridge).
    FittedCartridge,
    /// Sega Card mounted in the Power Base Converter card slot.
    Card,
    /// Console TMSS boot ROM firmware.
    Tmss,
    /// SVP coprocessor internal ROM firmware.
    Svp,
}

/// Digest and byte length of one mounted medium or firmware image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdMedium {
    pub role: MdMediumRole,
    pub sha256: [u8; 32],
    pub len: u64,
}

pub(super) struct Configuration {
    board: ConfigBytes,
    pcb: ConfigBytes,
    strict_video: [u8; 1],
    video_hacks: Option<[u8; 2]>,
    tables: [u8; 32],
    svp_clock: Option<[u8; 1]>,
    main_clock: Option<[u8; 1]>,
    media: Vec<Medium>,
    media_roles: Vec<MdMediumRole>,
    pbc: Option<PbcIdentity>,
    fitted: Option<Fitted>,
}

/// The cartridge on the edge of the one in the console slot.
struct Fitted {
    kind: &'static FittedKind,
    config: ConfigBytes,
}

/// Frozen names in the identity of a machine with two cartridges.
struct FittedKind {
    field: &'static str,
    fingerprint: &'static [u8],
    content: &'static [u8],
}

const XBAND_GAME: FittedKind = FittedKind {
    field: "XBAND pass-through board and offline policy",
    fingerprint: b"MD/XBAND offline v2",
    content: b"MD/XBAND pair",
};
const LOCK_ON_TOP: FittedKind = FittedKind {
    field: "lock-on top cartridge board",
    fingerprint: b"MD/lock-on v1",
    content: b"MD/lock-on pair",
};

struct PbcIdentity {
    ticks: [u8; 8],
    policies: [u8; 3],
    patches: Vec<u8>,
}

// This revision binds the original converter and its single-medium,
// released-overlay entry preset. Machine-affecting policy changes use a
// new behaviour epoch.
const PBC_PROFILE: &[u8] = b"MD/PBC original: single-medium handoff v1";
const PBC_CLOCK: [u8; 4] = *b"PCLK";
const PBC_IO: [u8; 4] = *b"PIO ";
const PBC_PSG: [u8; 4] = *b"PPSG";
const PBC_VDP: [u8; 4] = *b"PVDP";
// Before the expansion FIR, native MD and cartridge 32X were one
// revision ahead of the other profiles, with the same board filter.
pub(super) const BOARD_CLOCK_VERSION: u16 = 8;
const NATIVE_CLOCK_FILE_VERSION: u16 = 9;
// The last two revisions without the board output filter: 6 everywhere, and
// 7 on native MD and 32X with the same payload.
const FILTERLESS_CLOCK_VERSION: u16 = 6;

fn table_fingerprints() -> [u8; 32] {
    let mut tables = [0; 32];
    for (dest, value) in tables.chunks_exact_mut(8).zip([
        TABLE_REVISION,
        Md::table(TableKind::Fast).fingerprint(),
        Md::table(TableKind::Exact).fingerprint(),
        Md::table(TableKind::Audit).fingerprint(),
    ]) {
        dest.copy_from_slice(&value.to_be_bytes());
    }
    tables
}

impl Configuration {
    pub(super) fn new(
        board: Board,
        pcb: top_cart::Board,
        options: super::MdOptions,
        rom: &[u8],
        tmss: &[u8],
        irom: &[u8],
    ) -> Self {
        let mut media = Vec::new();
        let mut media_roles = Vec::new();
        for (role, image) in [
            (MdMediumRole::Cartridge, Some(rom)),
            (MdMediumRole::Tmss, (!tmss.is_empty()).then_some(tmss)),
            (MdMediumRole::Svp, (!irom.is_empty()).then_some(irom)),
        ] {
            if let Some(bytes) = image {
                media.push(Medium {
                    hash: Sha256::digest(bytes).into(),
                    len: bytes.len() as u64,
                });
                media_roles.push(role);
            }
        }
        let mut straps = ConfigBytes::default();
        board.put(&mut straps);
        let mut cartridge = ConfigBytes::default();
        pcb.describe_identity(&mut cartridge);
        Self {
            svp_clock: (pcb.mapper == top_cart::Mapper::Svp
                && options.svp_clock() != super::SvpClockMultiplier::Hardware)
                .then_some([options.svp_clock() as u8]),
            main_clock: match options.effective_main_clock() {
                super::MainClock::Stock => None,
                clock => Some([clock as u8]),
            },
            board: straps,
            pcb: cartridge,
            strict_video: [u8::from(options.strict_video)],
            video_hacks: options
                .custom_hacks(false)
                .map(|hacks| hacks.legacy_bits().to_be_bytes()),
            tables: table_fingerprints(),
            media,
            media_roles,
            pbc: None,
            fitted: None,
        }
    }

    pub(super) fn pbc(board: Board, options: super::MdOptions, mounted: &pbc::Mounted) -> Self {
        let mut straps = ConfigBytes::default();
        board.put(&mut straps);
        let payload = mounted.media.cart.identity();
        let role = if mounted.is_card {
            MdMediumRole::Card
        } else {
            MdMediumRole::Cartridge
        };
        Self {
            svp_clock: None,
            main_clock: None,
            board: straps,
            pcb: ConfigBytes(mounted.board.identity_bytes().to_vec()),
            strict_video: [u8::from(options.strict_video)],
            video_hacks: options
                .custom_hacks(true)
                .map(|hacks| hacks.legacy_bits().to_be_bytes()),
            tables: table_fingerprints(),
            media: alloc::vec![Medium {
                hash: payload.sha256,
                len: payload.bytes
            }],
            media_roles: alloc::vec![role],
            fitted: None,
            pbc: Some(PbcIdentity {
                ticks: chips::ticks_per_second(board.pal).to_be_bytes(),
                // The middle byte bound the pad chosen at launch. The pad is
                // port state now and changes through a recorded attachment
                // event, so every converter binds the Master System pad's
                // former value here: the identity keeps its layout and the
                // states of machines launched with that pad keep loading.
                policies: [
                    u8::from(mounted.is_card),
                    0,
                    u8::from(pbc::WARM_RESET_Z80_ONLY),
                ],
                patches: mounted.patches.as_flattened().to_vec(),
            }),
        }
    }

    pub(super) fn add_xband_game(&mut self, pcb: top_cart::Board, rom: &[u8], offline: bool) {
        let mut config = ConfigBytes::default();
        pcb.describe_identity(&mut config);
        config.put(&[u8::from(offline)]);
        self.fit(&XBAND_GAME, config, rom);
    }

    pub(super) fn add_lock_on_top(&mut self, pcb: top_cart::Board, rom: &[u8]) {
        let mut config = ConfigBytes::default();
        pcb.describe_identity(&mut config);
        self.fit(&LOCK_ON_TOP, config, rom);
    }

    fn fit(&mut self, kind: &'static FittedKind, config: ConfigBytes, rom: &[u8]) {
        self.fitted = Some(Fitted { kind, config });
        self.media.push(Medium {
            hash: Sha256::digest(rom).into(),
            len: rom.len() as u64,
        });
        self.media_roles.push(MdMediumRole::FittedCartridge);
    }

    pub(super) fn mounted_media(&self) -> Vec<MdMedium> {
        let mut list: Vec<MdMedium> = self
            .media_roles
            .iter()
            .zip(&self.media)
            .map(|(&role, medium)| MdMedium {
                role,
                sha256: medium.hash,
                len: medium.len,
            })
            .collect();
        list.sort_by_key(|medium| medium.role);
        list
    }

    /// Fingerprint of a machine with a cartridge on the edge of another.
    pub(super) fn fitted_fingerprint(&self) -> [u8; 16] {
        let fitted = self.fitted.as_ref().expect("a fitted cartridge");
        self.fingerprint(fitted.kind.fingerprint)
    }

    pub(super) fn pbc_fingerprint(&self) -> [u8; 16] {
        self.fingerprint(&pbc::PROFILE_EPOCH.to_be_bytes())
    }

    fn fingerprint(&self, domain: &[u8]) -> [u8; 16] {
        self.with_identity(|id| {
            let mut digest = Sha256::new().chain_update(domain);
            for field in id.fields {
                digest.update(field.name.as_bytes());
                digest.update((field.bytes.len() as u64).to_be_bytes());
                digest.update(field.bytes);
            }
            for medium in id.manifest {
                digest.update(medium.hash);
                digest.update(medium.len.to_be_bytes());
            }
            digest.finalize()[..16].try_into().unwrap()
        })
    }

    pub(super) fn content_hash(&self) -> [u8; 32] {
        let slot = self.media[0].hash;
        if let Some(fitted) = &self.fitted {
            let game = self.media.last().expect("fitted cartridge medium").hash;
            Sha256::new()
                .chain_update(fitted.kind.content)
                .chain_update(slot)
                .chain_update(game)
                .finalize()
                .into()
        } else {
            slot
        }
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let capacity = super::board::HOST_CAPACITY.to_be_bytes();
        let pbc = self.pbc.as_ref();
        let mut fields = [
            ("MD board", self.board.0.as_slice()),
            ("cartridge board", &self.pcb.0),
            ("strict video", &self.strict_video),
            ("table fingerprint", &self.tables),
            ("host-event capacity", &capacity),
            (
                "video hacks",
                self.video_hacks.as_ref().map_or(&[], |hacks| &hacks[..]),
            ),
            ("profile", pbc.map_or(&[][..], |_| PBC_PROFILE)),
            ("regional clock", pbc.map_or(&[], |id| &id.ticks[..])),
            ("PBC policies", pbc.map_or(&[], |id| &id.policies[..])),
            ("patch SHA-256 chain", pbc.map_or(&[], |id| &id.patches[..])),
        ];
        let count = if pbc.is_some() {
            if self.video_hacks.is_none() {
                fields[5..].rotate_left(1);
            }
            fields.len()
        } else {
            6
        } - usize::from(self.video_hacks.is_none());
        let mut fields: Vec<_> = fields[..count]
            .iter()
            .map(|&(name, bytes)| IdentityField { name, bytes })
            .collect();
        if let Some(clock) = &self.svp_clock {
            fields.push(IdentityField {
                name: "SVP clock multiplier (HACK-0021)",
                bytes: clock,
            });
        }
        if let Some(clock) = &self.main_clock {
            fields.push(IdentityField {
                name: "M68000 clock multiplier",
                bytes: clock,
            });
        }
        if let Some(fitted) = &self.fitted {
            fields.push(IdentityField {
                name: fitted.kind.field,
                bytes: &fitted.config.0,
            });
        }
        f(&Identity {
            // The MD composition owns the pre-1.0, release 0.1.0 contract.
            major: 0,
            release: 1,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
            fields: &fields,
            manifest: &self.media,
        })
    }
}

impl super::MachineConfig {
    pub(crate) fn with_file_identity<T>(
        &self,
        f: impl FnOnce(&Identity<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.file().with_identity(f)
    }

    pub(super) fn file(&self) -> &Arc<Configuration> {
        match &self.media {
            super::MediaConfig::Native { file, .. } | super::MediaConfig::Pbc { file, .. } => file,
        }
    }
}

fn upgrade_clock(
    prior: file::Prior<'_>,
    current: &mut chips::TimingState,
    native: bool,
) -> Result<(), Error> {
    let mut v5 = chips::TimingStateV5::from(*current);
    prior.decode(
        &Schema {
            tag: MdMachine::CHUNK,
            version: 5,
            previous: Some(if native {
                upgrade_native_raw_clock
            } else {
                upgrade_pbc_raw_clock
            }),
        },
        &mut v5,
    )?;
    // A missing reconstruction identifies the pre-v5 raw-slot contract.
    let raw = v5.fm_history_missing();
    *current = v5.into();
    if raw {
        *current = chips::TimingStateV4::from(*current).into();
    }
    Ok(())
}

fn upgrade_raw_clock(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV5,
    native: bool,
) -> Result<(), Error> {
    let mut old = chips::TimingStateV4::from(chips::TimingState::from(*current));
    prior.decode(
        &Schema {
            tag: MdMachine::CHUNK,
            version: 4,
            previous: native.then_some(legacy_clock),
        },
        &mut old,
    )?;
    *current = chips::TimingStateV5::from(chips::TimingState::from(old));
    Ok(())
}
fn upgrade_native_raw_clock(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV5,
) -> Result<(), Error> {
    upgrade_raw_clock(prior, current, true)
}
fn upgrade_pbc_raw_clock(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV5,
) -> Result<(), Error> {
    upgrade_raw_clock(prior, current, false)
}

/// MACH v10 for machines with one 44.1 kHz source. The first field is
/// the complete v8/v9 clock. Older Files have no FIR history to recover.
#[derive(Clone, Copy)]
pub(super) struct ExpansionClock {
    pub(super) timing: chips::TimingState,
    pub(super) audio: chips::ExpansionAudio,
}
top_state::pod_struct!(ExpansionClock {
    1 => timing: chips::TimingState, 2 => audio: chips::ExpansionAudio,
});

fn upgrade_expansion_clock(
    prior: file::Prior<'_>,
    current: &mut ExpansionClock,
) -> Result<(), Error> {
    current.audio = chips::ExpansionAudio::SILENT;
    prior.decode(
        &Schema {
            tag: MdMachine::CHUNK,
            version: NATIVE_CLOCK_FILE_VERSION,
            previous: Some(upgrade_native_timing),
        },
        &mut current.timing,
    )
}

#[test]
fn expansion_clock_schema_is_registered() {
    file::assert_locked_layout(
        MdMachine::CHUNK,
        MdMachine::VERSION,
        file::layout::<ExpansionClock>(),
    );
}

fn upgrade_native_timing(
    prior: file::Prior<'_>,
    current: &mut chips::TimingState,
) -> Result<(), Error> {
    prior.decode(
        &Schema {
            tag: MdMachine::CHUNK,
            version: BOARD_CLOCK_VERSION,
            previous: Some(upgrade_native_filterless),
        },
        current,
    )
}

/// Revisions 7 and 6 hold the timing block without the board output filter.
/// They load with the bypass, so a File goes on with the sound it was saved
/// with. Migrations step one revision at a time, so every chain passes
/// through 7 even where no machine wrote it.
fn upgrade_filterless(
    prior: file::Prior<'_>,
    current: &mut chips::TimingState,
    native: bool,
) -> Result<(), Error> {
    let mut old = chips::TimingStateV6::from(*current);
    prior.decode(
        &Schema {
            tag: MdMachine::CHUNK,
            version: FILTERLESS_CLOCK_VERSION + 1,
            previous: Some(if native {
                upgrade_native_filterless_base
            } else {
                upgrade_pbc_filterless_base
            }),
        },
        &mut old,
    )?;
    *current = old.into();
    Ok(())
}
fn upgrade_native_filterless(
    prior: file::Prior<'_>,
    current: &mut chips::TimingState,
) -> Result<(), Error> {
    upgrade_filterless(prior, current, true)
}
fn upgrade_pbc_filterless(
    prior: file::Prior<'_>,
    current: &mut chips::TimingState,
) -> Result<(), Error> {
    upgrade_filterless(prior, current, false)
}

fn upgrade_filterless_base(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV6,
    native: bool,
) -> Result<(), Error> {
    prior.decode(
        &Schema {
            tag: MdMachine::CHUNK,
            version: FILTERLESS_CLOCK_VERSION,
            previous: Some(if native {
                upgrade_native_reconstructed_clock
            } else {
                upgrade_pbc_reconstructed_clock
            }),
        },
        current,
    )
}
fn upgrade_native_filterless_base(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV6,
) -> Result<(), Error> {
    upgrade_filterless_base(prior, current, true)
}
fn upgrade_pbc_filterless_base(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV6,
) -> Result<(), Error> {
    upgrade_filterless_base(prior, current, false)
}

/// Revision 5 and older, through the current representation: `upgrade_clock`
/// leaves the projection of the File's own revision in it.
fn upgrade_reconstructed_clock(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV6,
    native: bool,
) -> Result<(), Error> {
    let mut state = chips::TimingState::from(*current);
    upgrade_clock(prior, &mut state, native)?;
    *current = state.into();
    Ok(())
}
fn upgrade_native_reconstructed_clock(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV6,
) -> Result<(), Error> {
    upgrade_reconstructed_clock(prior, current, true)
}
fn upgrade_pbc_reconstructed_clock(
    prior: file::Prior<'_>,
    current: &mut chips::TimingStateV6,
) -> Result<(), Error> {
    upgrade_reconstructed_clock(prior, current, false)
}

fn legacy_clock(prior: file::Prior<'_>, current: &mut chips::TimingStateV4) -> Result<(), Error> {
    let mut v3 = chips::TimingStateV3::from(*current);
    prior.decode(
        &Schema {
            tag: MdMachine::CHUNK,
            version: 3,
            previous: Some(|prior, current| {
                let mut v2 = chips::TimingStateV2::from(*current);
                prior.decode(
                    &Schema {
                        tag: MdMachine::CHUNK,
                        version: 2,
                        previous: Some(|prior, current| {
                            let mut old = chips::TimingStateV1::from(*current);
                            prior.decode(
                                &Schema {
                                    tag: MdMachine::CHUNK,
                                    version: 1,
                                    previous: None,
                                },
                                &mut old,
                            )?;
                            *current = old.into();
                            Ok(())
                        }),
                    },
                    &mut v2,
                )?;
                *current = v2.into();
                Ok(())
            }),
        },
        &mut v3,
    )?;
    *current = v3.into();
    Ok(())
}

fn instance<S: Stateful<Scalars: top_state::Pod>>(
    v: &mut impl Visitor,
    path: [u8; 4],
    value: &mut S::Scalars,
) -> Result<(), Error> {
    v.instance(
        path,
        &Schema {
            tag: S::CHUNK,
            version: S::VERSION,
            previous: None,
        },
        value,
    )
}

fn validate_cpu_cut(
    board: &super::board::Scalars<3>,
    i: usize,
    now: u64,
    cut: u64,
) -> Result<(), StateError> {
    let tx = &board.transactions[i];
    let timing = tx.timing();
    let live = tx.phase() != RecordPhase::Idle && !tx.is_abandoned();
    let mode_ok = match board.mode[i] {
        Mode::Running => now >= cut || live,
        Mode::Waiting => live,
        Mode::Dormant => !live,
    };
    let period = [MAIN_CLOCK, SOUND_CLOCK][i].period.get();
    let last = cut.saturating_sub(1) / period * period;
    // A CPU can have charged through the end of one cycle. The longest
    // 68000 response is an 18-clock E-synchronised IACK. A Z80 timing
    // row can also pay three bridge clocks and the board's refresh
    // wait (at most three MD CPU clocks, rounded up to Z80 clocks).
    let lead = if i == 0 {
        18
    } else {
        top_z80::TIMINGS
            .iter()
            .map(|t| u64::from(t.t))
            .max()
            .unwrap_or(0)
            + 3
            + (3 * MAIN_CLOCK.period.get()).div_ceil(period)
    };
    let latest = cut.saturating_add(lead * period);
    let granted = matches!(tx.phase(), RecordPhase::Granted | RecordPhase::Effected);
    if !mode_ok
        || board.reset[i].tap_edge != last
        || now % period != 0
        || granted && (timing.grant >= cut || timing.grant % period != 0)
        || i == 0 && timing.sample != SampleAt::None
        || now > latest
        || timing.end.is_some_and(|end| end > latest)
        || tx.phase() != RecordPhase::Idle && tx.req().request.edge % period != 0
        || board.mode[i] == Mode::Dormant && cut.saturating_sub(now) > 4 * period
        || tx.phase() != RecordPhase::Idle && tx.req().request.edge > cut
        || tx.pending_effect().is_some_and(|edge| edge < cut)
        || tx.phase() == RecordPhase::Effected && timing.effect.is_none_or(|edge| edge >= cut)
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

impl FileMachine for MdMachine {
    fn validate_image(s: &MdScalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        if cut.domain != DomainId::Md
            || cut.edge != s.timing.audio.at()
            || s.xband_game
                .as_ref()
                .and_then(|image| image.0.eeprom_deadline())
                .is_some_and(|edge| edge < cut.edge)
            // A deadline of the main cartridge's EEPROM, serial or parallel,
            // is a change edge of the slot: every one before the cut has
            // already run, so only a forged image holds one (the edge at the
            // cut itself is still pending).
            || s.cart.eeprom_deadline().is_some_and(|edge| edge < cut.edge)
            || s.cart.megasd_deadline().is_some_and(|edge| edge < cut.edge)
            || s.cart.megasd_pcm_at().is_some_and(|edge| edge > cut.edge)
        {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, config)?;
        let board = &s.island.board;
        let clocks = [
            top_m68000::M68000::validate_transaction(
                &s.island.main,
                MAIN_CONFIG,
                &board.transactions[0],
                board.decided[0],
            )?,
            top_z80::Z80::validate_transaction(
                &s.island.sound,
                &board.transactions[1],
                board.decided[1],
            )?,
        ];
        for (i, now) in clocks.into_iter().enumerate() {
            validate_cpu_cut(board, i, now, cut.edge)?;
        }
        // A writer settles the wake latches nothing reads again, and a CPU
        // out of reset awaits no release: its exit phase cleared the wait
        // (reference 251).
        let mut settled = *board;
        settled.settle_latches(clocks, [board.mode[0], board.mode[1]]);
        let held = [s.island.main.in_reset(), s.island.sound.in_reset()];
        if (settled.main_wake, settled.sound_wake) != (board.main_wake, board.sound_wake)
            || (0..2).any(|i| board.awaiting_release[i] && !held[i])
        {
            return Err(StateError::InvalidScalar);
        }
        s.timing
            .validate_sources(board, &s.vdp, cut, config.is_pbc())?;
        // The board drives the Z80's acknowledge onto its line, at once or
        // at a scheduled edge.
        let (acknowledged, acknowledged_at) = if board.ack_pending.at == u64::MAX {
            (board.busack.level != 0, board.busack.changed_at.edge)
        } else {
            (board.ack_pending.asserted, board.ack_pending.at)
        };
        // The 68000's TAS locks the main bus from its read's grant to its
        // write's grant, and the sound bus too when the read went there.
        let lock = top_m68000::M68000::holds_bus_lock(&s.island.main, &board.transactions[0]);
        if board.reservations[0].rmw() != lock || (board.reservations[1].rmw() && !lock) {
            return Err(StateError::InvalidScalar);
        }
        // An open wait on the VDP data port is readied at the first dot
        // that finds the port ready, so at a cut the port is not ready. A
        // write whose effect is scheduled was readied with a free entry,
        // and nothing else fills the FIFO or locks the port before that
        // effect. A DMA slot in between can still make the DMA
        // unsupported, which the write does not wait for.
        for i in 0..2 {
            let record = &board.transactions[i];
            let write = record.req().kind.is_write();
            if record.phase() == RecordPhase::Granted
                && board.route(i).target == crate::md::decode::Target::VdpData
                && if record.timing().end.is_none() {
                    s.vdp.data_ready(write)
                } else {
                    write && !s.vdp.accepts_data_write()
                }
            {
                return Err(StateError::InvalidScalar);
            }
        }
        let sound = &s.island.sound;
        let dormant = board.mode[1] == Mode::Dormant;
        let ([busreq, int, nmi], nmi_accepted) = sound.sampled_inputs();
        let (io_next, io_reached) = s.io.times();
        if acknowledged != sound.busack()
            // A dormant Z80 stays stopped until a wake that is scheduled,
            // or a reset offer or release the board computes from its lines.
            || (dormant && !sound.dormant_position())
            // Holding the bus, a dormant Z80's clock moved only to the cut
            // since it acknowledged.
            || (dormant && sound.busack() && clocks[1] > acknowledged_at.max(cut.edge))
            || (dormant
                && board.sound_wake.is_none()
                && !sound.stays_dormant(board.busreq.level != 0, s.timing.z80_int() != 0))
            // Bus request and INT are direct lines. PBC NMI is validated
            // against its Pause source in the staged converter block.
            || [busreq, int].iter().any(|seen| seen.level > 1 || (seen.since, seen.edge_id) != (0, 0))
            || (!config.is_pbc() && (nmi != top_bus::Received::default() || nmi_accepted != 0))
            || !board.busreq.direct_valid(&BUSREQ, 1)
            || !board.busack.direct_valid(&BUSREQ, 1)
            || io_next < cut.edge
            || io_reached > cut.edge
            || board
                .reset
                .iter()
                .map(|line| line.changed_at)
                .chain([board.busreq.changed_at, board.busack.changed_at])
                .any(|at| at.domain != cut.domain || at.edge > cut.edge)
        {
            return Err(StateError::InvalidScalar);
        }
        if s.timing.next_dot < cut.edge
            || board.host[0].at < cut.edge
            || board.ack_pending.at < cut.edge
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn visit<V: Visitor>(s: &mut MdScalars, v: &mut V) -> Result<(), Error> {
        Self::visit_profile(s, v, false, NATIVE_CLOCK_FILE_VERSION)
    }

    fn visit_configured<V: Visitor>(&self, s: &mut MdScalars, v: &mut V) -> Result<(), Error> {
        if self.config.is_pbc() {
            Self::visit_profile(s, v, true, BOARD_CLOCK_VERSION)
        } else if self.config.megasd_pcm {
            Self::visit_profile(s, v, false, Self::VERSION)
        } else {
            Self::visit(s, v)
        }
    }

    fn needs_block_wire(&self, id: top_state::MemId) -> bool {
        id == super::overclock::REMAINDER
            || self.config.is_pbc() && (id == pbc::STATE || id == top_vdp::Ports::PBC_STATE)
    }
}

impl MdMachine {
    /// The PAC replaces the CD-DA slot with its own routed stems.
    pub(crate) fn visit_pac<V: Visitor>(s: &mut MdScalars, v: &mut V) -> Result<(), Error> {
        Self::visit_profile(s, v, false, BOARD_CLOCK_VERSION)
    }

    /// The common MD subtree on the Mega CD timing layout, including 32X CD.
    pub(crate) fn visit_cd<V: Visitor>(s: &mut MdScalars, v: &mut V) -> Result<(), Error> {
        Self::visit_profile(s, v, false, Self::VERSION)
    }

    fn visit_profile<V: Visitor>(
        s: &mut MdScalars,
        v: &mut V,
        pbc: bool,
        clock_version: u16,
    ) -> Result<(), Error> {
        v.instance(
            [0; 4],
            &Schema {
                tag: MdIsland::<3>::CHUNK,
                version: MdIsland::<3>::VERSION,
                previous: Some(|prior, current| {
                    let mut old = super::super::board::ScalarsV3::from(*current);
                    prior.decode(
                        &Schema {
                            tag: MdIsland::<3>::CHUNK,
                            version: 3,
                            previous: None,
                        },
                        &mut old,
                    )?;
                    *current = old.into();
                    Ok(())
                }),
            },
            &mut s.island.board,
        )?;
        s.island.main.visit_file([0, 0, 0, 1], v)?;
        s.island.sound.visit_file([0, 0, 0, 2], v)?;
        if clock_version == Self::VERSION {
            let mut clock = ExpansionClock {
                timing: s.timing,
                audio: s.expansion_audio,
            };
            v.instance(
                *b"CLK ",
                &Schema {
                    tag: Self::CHUNK,
                    version: clock_version,
                    previous: Some(upgrade_expansion_clock),
                },
                &mut clock,
            )?;
            s.timing = clock.timing;
            s.expansion_audio = clock.audio;
        } else {
            s.expansion_audio = chips::ExpansionAudio::SILENT;
            v.instance(
                if pbc { PBC_CLOCK } else { *b"CLK " },
                &Schema {
                    tag: Self::CHUNK,
                    version: clock_version,
                    previous: Some(if clock_version == NATIVE_CLOCK_FILE_VERSION {
                        upgrade_native_timing
                    } else if pbc {
                        upgrade_pbc_filterless
                    } else {
                        upgrade_native_filterless
                    }),
                },
                &mut s.timing,
            )?;
        }
        if v.reading() && s.timing.missing_fm_history() {
            v.migrated();
        }
        if pbc {
            instance::<top_opn2::Opn2>(v, chips::FM_PATH, &mut s.fm)?;
            s.io.visit_file(PBC_IO, v)?;
            instance::<top_psg::Psg>(v, PBC_PSG, &mut s.psg)?;
            return s.vdp.visit_file(PBC_VDP, v);
        }
        s.cart.visit_file(chips::CART_PATH, v)?;
        if let Some(game) = &mut s.xband_game {
            game.0.visit_file(top_cart::XBAND_GAME_PATH, v)?;
        }
        instance::<top_opn2::Opn2>(v, chips::FM_PATH, &mut s.fm)?;
        s.io.visit_file(chips::IO_PATH, v)?;
        instance::<top_psg::Psg>(v, chips::PSG_PATH, &mut s.psg)?;
        if let Some(svp) = &mut s.svp {
            instance::<top_svp::Svp>(v, chips::SVP_PATH, &mut svp.0)?;
        }
        s.vdp.visit_file(chips::VDP_PATH, v)
    }
}

/// Reusable storage for File operations on an MD with the same configuration.
pub struct MdFileTools {
    scratch: Scratch<MdMachine>,
    directory: Directory,
    bound: usize,
}

impl MdFileTools {
    /// Inspect session metadata with this configuration's reusable directory.
    /// # Errors
    /// Returns the strict container reader's framing and checksum errors.
    pub fn session_chunks<'a>(
        &'a mut self,
        input: &'a [u8],
    ) -> Result<impl Iterator<Item = SessionChunk<'a>> + use<'a>, Error> {
        file::session_chunks(input, &mut self.directory)
    }

    /// Maximum output buffer length, including a fully dirty cartridge.
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }
}

impl System<Md> {
    /// Cartridge SHA-256, or a digest of both component hashes for XBAND.
    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.machine().content_hash()
    }

    /// Mounted media and firmware images in stable order: console-slot
    /// cartridge, fitted pass-through cartridge, Power Base Converter card,
    /// TMSS boot ROM, SVP internal ROM.
    ///
    /// Does not change [`Self::content_hash`] or any savestate identity.
    #[must_use]
    pub fn mounted_media(&self) -> Vec<MdMedium> {
        self.machine().mounted_media()
    }

    /// Allocate once per configuration. Reserve extra directory entries only
    /// for host-defined session chunks that may accompany the core chunks.
    /// # Errors
    /// Refuses unrepresentable sizes.
    pub fn file_tools(&self, session_chunks: usize) -> Result<MdFileTools, Error> {
        let mut scratch = Scratch::new(self.machine().seed());
        let (bound, chunks) = self
            .machine()
            .config
            .file()
            .with_identity(|id| file::buffer_requirements(self.state(), id, &mut scratch))?;
        Ok(MdFileTools {
            scratch,
            directory: Directory::try_new(
                chunks.checked_add(session_chunks).ok_or(Error::Capacity)?,
            )?,
            bound,
        })
    }

    /// Encode the canonical cut. Persist only the returned prefix of `out`.
    /// # Errors
    /// Refuses provisional cuts, unregistered layouts and short output buffers.
    pub fn save_file(&self, out: &mut [u8], tools: &mut MdFileTools) -> Result<usize, Error> {
        self.save_file_with_session(out, tools, &[])
    }

    /// Encode the canonical cut with caller-owned session chunks.
    /// Reserve their encoded lengths in addition to the core size bound.
    ///
    /// # Errors
    /// Refuses invalid or duplicate chunk keys, short output and provisional cuts.
    pub fn save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut MdFileTools,
        session: &[SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.machine().config.file().with_identity(|id| {
            file::encode_with_session(self.state(), id, out, &mut tools.scratch, session)
        })
    }

    /// Validate the complete image before replacing the current cut. Pass the
    /// compatibility report to the session before admitting verified replay.
    /// # Errors
    /// Refuses malformed files, incompatible configurations, media or continuations.
    pub fn load_file(
        &mut self,
        input: &[u8],
        tools: &mut MdFileTools,
    ) -> Result<LoadReport, Error> {
        self.load_file_with_session(input, tools)
            .map(|(report, _)| report)
    }

    /// Load the machine cut and borrow the validated session chunks.
    /// Reserve their directory entries when calling [`Self::file_tools`].
    ///
    /// # Errors
    /// As for [`Self::load_file`]. Session payload interpretation is the caller's job.
    pub fn load_file_with_session<'a>(
        &mut self,
        input: &'a [u8],
        tools: &'a mut MdFileTools,
    ) -> Result<(LoadReport, impl Iterator<Item = SessionChunk<'a>> + use<'a>), Error> {
        if self.is_pbc() {
            let epoch = file::image_epoch(input)?;
            if epoch != pbc::BEHAVIOUR_EPOCH
                && epoch != pbc::PROFILE_EPOCH
                && !pbc::PRIOR_EPOCHS.contains(&epoch)
            {
                return Err(Error::Identity("MD/PBC behaviour epoch"));
            }
        }
        let config = Arc::clone(self.machine().config.file());
        self.access(&crate::md::OWNER_KEY).replace_state(|machine| {
            config.with_identity(|id| {
                file::decode_with_session(
                    machine,
                    id,
                    input,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            })
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/support/file_validation.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/support/file_robustness.rs"]
mod robustness;
