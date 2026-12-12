// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};

use top_cart::sms::PayloadIdentity;
use top_state::{
    Form, Scratch,
    file::{
        self, CpuFile, CpuImage, Directory, Error, FileMachine, FillProfile, Identity,
        IdentityField, Key, LoadReport, MediaPolicy, Medium, PowerOn, Schema, SessionChunk,
        Visitor,
    },
};

use super::{
    AudioScalars, BoardConfig, BusScalars, BusState, DomainId, HOST_SLOTS, InputKind, Latches,
    Receiving, RecordPhase, SG_COLD_PRESET, SG_STATE_TAG, ScIo, SgBusState, Sms, SmsBoard,
    SmsMachine, SmsScalars, StateError, Stateful, System, TABLE, Time, Transaction, Z80,
    io::{HostChangeV1, HostChangeV2, HostChangeV3, HostChangeV4, IoV1, IoV2, IoV4},
    pair::{
        self, GgPair, GgPairMachine, GgPairManifest, GgPairScalars, GgPairSeatIdentity,
        GgPairState, GgSeat,
    },
    pod_struct,
};

#[derive(Clone, Copy)]
struct BoardScalars<B> {
    bus: B,
    mapper: Latches,
    audio: AudioScalars,
}

pod_struct!([B: top_state::Pod] BoardScalars<B> { 1 => bus: B, 2 => mapper: Latches, 3 => audio: AudioScalars });

#[derive(Clone, Copy)]
struct BusV1 {
    io: IoV1,
    irq: Receiving<0>,
    transaction: Transaction,
    host: [Option<HostChangeV1>; HOST_SLOTS],
    reset_at: u64,
}

pod_struct!(BusV1 {
    1 => io: IoV1, 3 => irq: Receiving<0>, 4 => transaction: Transaction,
    5 => host: [Option<HostChangeV1>; HOST_SLOTS], 6 => reset_at: u64,
});

#[derive(Clone, Copy)]
struct BoardV1 {
    bus: BusV1,
    mapper: Latches,
    audio: AudioScalars,
}

pod_struct!(BoardV1 { 1 => bus: BusV1, 2 => mapper: Latches, 3 => audio: AudioScalars });

#[derive(Clone, Copy)]
struct BusV2 {
    io: IoV2,
    irq: Receiving<0>,
    transaction: Transaction,
    host: [Option<HostChangeV2>; HOST_SLOTS],
    reset_at: u64,
}

pod_struct!(BusV2 {
    1 => io: IoV2, 3 => irq: Receiving<0>, 4 => transaction: Transaction,
    5 => host: [Option<HostChangeV2>; HOST_SLOTS], 6 => reset_at: u64,
});

#[derive(Clone, Copy)]
struct BoardV2 {
    bus: BusV2,
    mapper: Latches,
    audio: AudioScalars,
}

pod_struct!(BoardV2 { 1 => bus: BusV2, 2 => mapper: Latches, 3 => audio: AudioScalars });

const BOARD_V2: Schema<BoardV2> = Schema {
    tag: SmsMachine::CHUNK,
    version: 2,
    previous: Some(|prior, current| {
        let mut old = BoardV1 {
            bus: BusV1 {
                io: IoV1::default(),
                irq: current.bus.irq,
                transaction: current.bus.transaction,
                host: [None; HOST_SLOTS],
                reset_at: 0,
            },
            mapper: current.mapper,
            audio: current.audio,
        };
        prior.decode(
            &Schema {
                tag: SmsMachine::CHUNK,
                version: 1,
                previous: None,
            },
            &mut old,
        )?;
        *current = BoardV2 {
            bus: BusV2 {
                io: old.bus.io.into(),
                irq: old.bus.irq,
                transaction: old.bus.transaction,
                host: old.bus.host.map(|change| change.map(Into::into)),
                reset_at: old.bus.reset_at,
            },
            mapper: old.mapper,
            audio: old.audio,
        };
        Ok(())
    }),
};

#[derive(Clone, Copy)]
struct BusV3 {
    io: IoV2,
    irq: Receiving<0>,
    transaction: Transaction,
    host: [Option<HostChangeV3>; HOST_SLOTS],
    reset_at: u64,
}

pod_struct!(BusV3 {
    1 => io: IoV2, 3 => irq: Receiving<0>, 4 => transaction: Transaction,
    5 => host: [Option<HostChangeV3>; HOST_SLOTS], 6 => reset_at: u64,
});

#[derive(Clone, Copy)]
struct BoardV3 {
    bus: BusV3,
    mapper: Latches,
    audio: AudioScalars,
}

pod_struct!(BoardV3 { 1 => bus: BusV3, 2 => mapper: Latches, 3 => audio: AudioScalars });

// Main's debugger added queued colour writes in v3. Its I/O still used
// the v2 layout, with no peripheral latches.
const BOARD_V3: Schema<BoardV3> = Schema {
    tag: SmsMachine::CHUNK,
    version: 3,
    previous: Some(|prior, current| {
        let mut old = BoardV2 {
            bus: BusV2 {
                io: current.bus.io,
                irq: current.bus.irq,
                transaction: current.bus.transaction,
                host: [None; HOST_SLOTS],
                reset_at: 0,
            },
            mapper: current.mapper,
            audio: current.audio,
        };
        prior.decode(&BOARD_V2, &mut old)?;
        *current = BoardV3 {
            bus: BusV3 {
                io: old.bus.io,
                irq: old.bus.irq,
                transaction: old.bus.transaction,
                host: old.bus.host.map(|change| change.map(Into::into)),
                reset_at: old.bus.reset_at,
            },
            mapper: old.mapper,
            audio: old.audio,
        };
        Ok(())
    }),
};

type BoardState = BoardScalars<BusState>;
type BoardV4 = BoardScalars<BusScalars<IoV4, HostChangeV4>>;

const BOARD_V4: Schema<BoardV4> = Schema {
    tag: SmsMachine::CHUNK,
    version: 4,
    previous: Some(|prior, current| {
        let mut old = BoardV3 {
            bus: BusV3 {
                io: IoV1::default().into(),
                irq: current.bus.irq,
                transaction: current.bus.transaction,
                host: [None; HOST_SLOTS],
                reset_at: 0,
            },
            mapper: current.mapper,
            audio: current.audio,
        };
        prior.decode(&BOARD_V3, &mut old)?;
        *current = BoardV4 {
            bus: BusScalars {
                io: old.bus.io.into(),
                irq: old.bus.irq,
                transaction: old.bus.transaction,
                host: old.bus.host.map(|change| change.map(Into::into)),
                reset_at: old.bus.reset_at,
            },
            mapper: old.mapper,
            audio: old.audio,
        };
        Ok(())
    }),
};

impl FileMachine for SmsMachine {
    fn visit<V: Visitor>(s: &mut SmsScalars, v: &mut V) -> Result<(), Error> {
        if let Some(ti) = &mut s.ti {
            return visit_discrete(&mut s.base, ti, &mut s.sc, v);
        }
        let enhanced = &mut s.enhanced;
        let s = &mut s.base;
        s.cpu.visit_file(*b"SZ80", v)?;
        let mut board = BoardState {
            bus: s.bus,
            mapper: s.mapper,
            audio: s.audio,
        };
        v.instance(
            *b"SMS ",
            &Schema {
                tag: Self::CHUNK,
                version: 5,
                previous: Some(|prior, current: &mut BoardState| {
                    let mut old = BoardV4 {
                        bus: BusScalars {
                            io: IoV2::from(IoV1::default()).into(),
                            irq: current.bus.irq,
                            transaction: current.bus.transaction,
                            host: [None; HOST_SLOTS],
                            reset_at: 0,
                        },
                        mapper: current.mapper,
                        audio: current.audio,
                    };
                    prior.decode(&BOARD_V4, &mut old)?;
                    *current = BoardState {
                        bus: BusState {
                            io: old.bus.io.into(),
                            irq: old.bus.irq,
                            transaction: old.bus.transaction,
                            host: old.bus.host.map(|change| change.map(Into::into)),
                            reset_at: old.bus.reset_at,
                        },
                        mapper: old.mapper,
                        audio: old.audio,
                    };
                    Ok(())
                }),
            },
            &mut board,
        )?;
        s.bus = board.bus;
        s.mapper = board.mapper;
        s.audio = board.audio;
        if let Some(fm) = &mut s.fm {
            v.instance(
                *b"SOPL",
                &Schema {
                    tag: *b"SOPL",
                    version: 1,
                    previous: None,
                },
                fm,
            )?;
        }
        if let Some(effects) = enhanced {
            v.instance(
                [0; 4],
                &Schema {
                    tag: super::enhanced_psg::TAG,
                    version: super::enhanced_psg::VERSION,
                    previous: None,
                },
                effects,
            )?;
        }
        s.vdp.visit_file(v)
    }

    fn validate_image(s: &SmsScalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        validate_common_cut(&s.base, config.0, cut)?;
        if let (Some(ti), Some(config)) = (s.ti, config.3) {
            if !ti.valid_at_cut(cut.edge - s.base.bus.reset_at, config) {
                return Err(StateError::InvalidScalar);
            }
            Ok(())
        } else {
            validate_board_cut(&s.base, cut)
        }
    }
}

fn visit_discrete<V: Visitor>(
    base: &mut super::BaseScalars,
    ti: &mut top_vdp::ti::Scalars,
    sc: &mut Option<ScIo>,
    v: &mut V,
) -> Result<(), Error> {
    base.cpu.visit_file(*b"SZ80", v)?;
    let mut board = BoardScalars::<SgBusState> {
        bus: base.bus.into(),
        mapper: base.mapper,
        audio: base.audio,
    };
    v.instance(
        SG_STATE_TAG,
        &Schema {
            tag: SG_STATE_TAG,
            version: 1,
            previous: None,
        },
        &mut board,
    )?;
    base.bus = board.bus.into();
    base.mapper = board.mapper;
    base.audio = board.audio;
    if let Some(sc) = sc {
        const PPI: [u8; 4] = *b"SPPI";
        v.instance(
            PPI,
            &Schema::<ScIo> {
                tag: PPI,
                version: 1,
                previous: None,
            },
            sc,
        )?;
    }
    ti.visit_file(v)
}

fn validate_board_cut(s: &super::BaseScalars, cut: Time) -> Result<(), StateError> {
    if s.vdp.next_deadline()
        != (cut.edge - s.bus.reset_at)
            .div_ceil(super::DOT_TICKS)
            .saturating_mul(super::DOT_TICKS)
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

fn validate_common_cut(
    s: &super::BaseScalars,
    board: SmsBoard,
    cut: Time,
) -> Result<(), StateError> {
    let tx = &s.bus.transaction;
    let cpu = Z80::validate_transaction(&s.cpu, tx, 0)?;
    let period = board.cpu_period();
    if cut.domain != DomainId::Md
        || !board.valid_cut(cut.edge)
        || s.bus.reset_at > cut.edge
        || s.audio.at() != cut.edge.saturating_sub(1)
        || s.bus.host[0].is_some_and(|change| change.at < cut.edge)
        || s.bus
            .host
            .iter()
            .flatten()
            .any(|change| matches!(change.kind, InputKind::WarmReset) && change.at != cut.edge)
        || cpu < cut.edge
        || cpu > cut.edge.saturating_add(6 * period)
        || (cpu - s.bus.reset_at) % period != 0
        || tx.phase() != RecordPhase::Idle
            && (tx.timing().grant >= cut.edge
                || tx.pending_effect().is_some_and(|effect| effect < cut.edge))
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

fn identity<T>(
    config: BoardConfig,
    payload: PayloadIdentity,
    bios: Option<[u8; 32]>,
    f: impl FnOnce(&Identity<'_>) -> T,
) -> T {
    let (board, wiring, enhanced, ti) = config;
    if let Some(ti) = ti {
        return discrete_identity(board, wiring, ti, payload, f);
    }
    let profile: &[u8] = match board {
        SmsBoard::Sms2ExportNtsc => b"SMS2 export NTSC 315-5237/315-5246",
        SmsBoard::GameGear3155378Ntsc => b"GG export NTSC 315-5378/315-5377",
        SmsBoard::Sms1ExportNtsc => b"SMS1 export NTSC 315-5216/315-5124",
        SmsBoard::SmsJapanNtsc => b"SMS Japan NTSC 315-5297/315-5124",
        SmsBoard::Mark3Ntsc => b"Mark III NTSC 315-5124",
        SmsBoard::Sms1ExportPal => b"SMS1 export PAL 315-5216/315-5124",
        SmsBoard::Sms2ExportPal => b"SMS2 export PAL 315-5237/315-5246",
        _ => unreachable!("SG/SC File identity above"),
    };
    let clock = board.ticks_per_second().to_be_bytes();
    let schedule = TABLE.fingerprint().to_be_bytes();
    let wiring = wiring.identity_bytes();
    let fields = [
        ("system family", b"SMS/GG".as_slice()),
        ("board profile", profile),
        (
            "boot",
            bios.as_ref().map_or(
                b"ADR-0015 direct cartridge boot v1".as_slice(),
                <[u8; 32]>::as_slice,
            ),
        ),
        ("Md ticks per second", &clock),
        ("resource table", &schedule),
        ("cartridge wiring and SRAM", &wiring),
        (
            "sound model",
            if board.has_fm() {
                b"Sega VDP PSG, YM2413, Japanese routing, 48 kHz v1".as_slice()
            } else {
                b"Sega VDP PSG, board routing, no FM, 48 kHz v1".as_slice()
            },
        ),
        ("peripherals", b"ADR-0015 profile pads v1"),
        ("Enhanced PSG", super::enhanced_psg::IDENTITY),
    ]
    .map(|(name, bytes)| IdentityField { name, bytes });
    f(&Identity {
        major: 0,
        release: 1,
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
        fields: &fields[..fields.len() - usize::from(!enhanced)],
        manifest: &[Medium {
            hash: payload.sha256,
            len: payload.bytes,
        }],
    })
}

fn discrete_identity<T>(
    board: SmsBoard,
    wiring: top_cart::sms::Board,
    ti: top_vdp::ti::Config,
    payload: PayloadIdentity,
    f: impl FnOnce(&Identity<'_>) -> T,
) -> T {
    let clock = board.ticks_per_second().to_be_bytes();
    let vdp_period = ti.input_ticks.get().to_be_bytes();
    let cpu_psg_period = board.cpu_config().period.get().to_be_bytes();
    let hacks = ti.hacks.bits().to_be_bytes();
    let wiring = wiring.identity_bytes();
    let fields = [
        (
            "system family",
            if board.is_sc() {
                b"SC".as_slice()
            } else {
                b"SG".as_slice()
            },
        ),
        ("board profile", board.key().as_bytes()),
        ("boot", SG_COLD_PRESET),
        (
            "silicon",
            if matches!(board, SmsBoard::Sc3000Pal) {
                b"Z80 NMOS / TMS9929A / SN76489AN".as_slice()
            } else {
                b"Z80 NMOS / TMS9918A / SN76489AN".as_slice()
            },
        ),
        ("Md ticks per second", &clock),
        ("VDP input period", &vdp_period),
        ("CPU/PSG input period", &cpu_psg_period),
        (
            "phase policy",
            b"common zero origin / exclusive cut".as_slice(),
        ),
        ("cartridge wiring and RAM", &wiring),
        (
            "peripherals",
            if board.is_sc() {
                b"8255A / keyboard / pads / unplugged tape and printer".as_slice()
            } else {
                b"pads / Pause".as_slice()
            },
        ),
        ("hardware hypotheses", &hacks),
    ]
    .map(|(name, bytes)| IdentityField { name, bytes });
    f(&Identity {
        major: 0,
        release: 1,
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
        fields: &fields,
        manifest: &[Medium {
            hash: payload.sha256,
            len: payload.bytes,
        }],
    })
}

// Fixed native board, clock, direct boot preset, pad, and sound policies
// for the v1 pair. Seat-specific overrides follow in A, B order.
const PAIR_MANIFEST_TAG: &[u8] = b"GGPR / GG export NTSC 315-5378/315-5377 / v1";

impl GgPairSeatIdentity {
    fn config_bytes(self) -> [u8; 38] {
        let mut bytes = [0; 38];
        bytes[..2].copy_from_slice(&self.wiring.identity_bytes());
        if let Some(revision) = self.enhanced_psg {
            bytes[2] = 1;
            bytes[3..5].copy_from_slice(&revision.to_be_bytes());
        }
        if let Some(firmware) = self.firmware {
            bytes[5] = 1;
            bytes[6..].copy_from_slice(&firmware);
        }
        bytes
    }
}

impl GgPairManifest {
    fn cable_bytes(self) -> [u8; 4] {
        let [msb, lsb] = self.cable_revision.to_be_bytes();
        [
            msb,
            lsb,
            u8::from(self.link_options.cable_model),
            self.link_options.rx_error_clear as u8,
        ]
    }

    /// SHA-256 of the composition tag, cable settings, and each seat's
    /// configuration, payload length (big-endian), and full payload hash.
    #[must_use]
    pub fn content_hash(self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(PAIR_MANIFEST_TAG);
        digest.update(self.cable_bytes());
        for seat in self.seats {
            digest.update(seat.config_bytes());
            digest.update(seat.payload.bytes.to_be_bytes());
            digest.update(seat.payload.sha256);
        }
        digest.finalize().into()
    }

    fn with_file_identity<T>(self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let [a, b] = self.seats.map(GgPairSeatIdentity::config_bytes);
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: PAIR_MANIFEST_TAG,
                },
                IdentityField {
                    name: "cable model and options",
                    bytes: &self.cable_bytes(),
                },
                IdentityField {
                    name: "seat A configuration",
                    bytes: &a,
                },
                IdentityField {
                    name: "seat B configuration",
                    bytes: &b,
                },
            ],
            manifest: &self.seats.map(|seat| Medium {
                hash: seat.payload.sha256,
                len: seat.payload.bytes,
            }),
        })
    }
}

#[derive(Clone, Copy)]
struct GgPairFileSeat {
    cpu: CpuImage<top_z80::Z80State>,
    board: BoardState,
    vdp: top_vdp::sms::Scalars,
    enhanced: Option<super::enhanced_psg::EnhancedPsg>,
}

pod_struct!(GgPairFileSeat {
    1 => cpu: CpuImage<top_z80::Z80State>, 2 => board: BoardState,
    3 => vdp: top_vdp::sms::Scalars, 4 => enhanced: Option<super::enhanced_psg::EnhancedPsg>,
});

#[derive(Clone, Copy)]
struct GgPairFileState {
    pair: GgPairState,
    a: GgPairFileSeat,
    b: GgPairFileSeat,
}

pod_struct!(GgPairFileState { 1 => pair: GgPairState, 2 => a: GgPairFileSeat, 3 => b: GgPairFileSeat });

fn pair_cpu_key(seat: GgSeat) -> Key {
    Key {
        tag: Z80::CHUNK,
        path: seat.paths().board,
        kind: 1,
    }
}

impl GgPairFileSeat {
    fn capture(s: &SmsScalars, seat: GgSeat, reading: bool) -> Result<Self, Error> {
        let base = &s.base;
        Ok(Self {
            cpu: base.cpu.cpu_image(pair_cpu_key(seat), reading)?,
            board: BoardState {
                bus: base.bus,
                mapper: base.mapper,
                audio: base.audio,
            },
            vdp: base.vdp,
            enhanced: s.enhanced,
        })
    }

    fn resume<V: Visitor>(self, seat: GgSeat, v: &mut V) -> Result<SmsScalars, Error> {
        Ok(SmsScalars {
            base: super::BaseScalars {
                cpu: top_z80::Z80State::resume_image(self.cpu, pair_cpu_key(seat), v)?,
                bus: self.board.bus,
                mapper: self.board.mapper,
                vdp: self.vdp,
                audio: self.board.audio,
                fm: None,
            },
            enhanced: self.enhanced,
            ti: None,
            sc: None,
        })
    }
}

impl FileMachine for GgPairMachine {
    fn visit<V: Visitor>(s: &mut GgPairScalars, v: &mut V) -> Result<(), Error> {
        let mut image = GgPairFileState {
            pair: s.pair,
            a: GgPairFileSeat::capture(&s.boards[0], GgSeat::A, v.reading())?,
            b: GgPairFileSeat::capture(&s.boards[1], GgSeat::B, v.reading())?,
        };
        v.instance(
            [0; 4],
            &Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            },
            &mut image,
        )?;
        if v.reading() {
            s.pair = image.pair;
            s.boards[0] = image.a.resume(GgSeat::A, v)?;
            s.boards[1] = image.b.resume(GgSeat::B, v)?;
        }
        Ok(())
    }

    fn validate_image(
        s: &GgPairScalars,
        config: &Self::Config,
        cut: Time,
    ) -> Result<(), StateError> {
        Self::validate(s, config)?;
        if !s.pair.cable.valid_at_cut(cut.edge) {
            return Err(StateError::InvalidScalar);
        }
        for (board, endpoint) in s.boards.iter().zip(&s.pair.cable.endpoints) {
            validate_common_cut(&board.base, SmsBoard::GameGear3155378Ntsc, cut)?;
            validate_board_cut(&board.base, cut)?;
            let ([_, _, sampled], accepted) = board.base.cpu.sampled_inputs();
            if sampled.edge_id > endpoint.nmi.edge_id
                || sampled.since > endpoint.nmi.since
                || accepted > endpoint.nmi.edge_id
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}

/// Reusable File allocations for a native Game Gear pair.
pub struct GgPairFileTools {
    scratch: Scratch<GgPairMachine>,
    directory: Directory,
    bound: usize,
}

impl GgPairFileTools {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }
}

impl System<GgPair> {
    /// # Errors
    /// Refuses unrepresentable state buffer sizes or invalid CPU continuations.
    pub fn gg_pair_file_tools(&self) -> Result<GgPairFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) =
            self.machine.sys.manifest().with_file_identity(|id| {
                file::buffer_requirements(&self.machine, id, &mut scratch)
            })?;
        Ok(GgPairFileTools {
            scratch,
            directory: Directory::try_new(chunks.max(32))?,
            bound,
        })
    }

    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn gg_pair_save_file(
        &self,
        out: &mut [u8],
        tools: &mut GgPairFileTools,
    ) -> Result<usize, Error> {
        self.gg_pair_save_file_with_session(out, tools, &[])
    }

    /// Encode the pair and host metadata in one File image.
    ///
    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn gg_pair_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut GgPairFileTools,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.machine.sys.manifest().with_file_identity(|id| {
            file::encode_with_session(&self.machine, id, out, &mut tools.scratch, chunks)
        })
    }

    /// # Errors
    /// Refuses incompatible or invalid Files before committing either seat.
    pub fn gg_pair_load_file(
        &mut self,
        input: &[u8],
        tools: &mut GgPairFileTools,
    ) -> Result<LoadReport, Error> {
        if file::image_epoch(input)? != pair::BEHAVIOUR_EPOCH {
            return Err(Error::Identity("Game Gear pair behaviour epoch"));
        }
        let report = self.machine.sys.manifest().with_file_identity(|id| {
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

    #[must_use]
    pub const fn gg_pair_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Save a Positional recovery image, including for Netplay.
    ///
    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn gg_pair_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GgPairMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Restore a Positional recovery image, including for Netplay.
    ///
    /// # Errors
    /// Refuses incompatible or invalid images before committing either seat.
    pub fn gg_pair_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<GgPairMachine>,
    ) -> Result<(), StateError> {
        if input.len() != self.gg_pair_positional_len() {
            return Err(StateError::Layout);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            input,
            scratch,
            GgPairMachine::validate_image,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}

/// Allocations shared by File and Positional loads for one SMS/GG configuration.
pub struct SmsFileTools {
    scratch: Scratch<SmsMachine>,
    directory: Directory,
    bound: usize,
}

impl SmsFileTools {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }
}

impl System<Sms> {
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn sms_file_tools(&self) -> Result<SmsFileTools, Error> {
        let mut scratch = self.state_scratch();
        let sys = &self.machine.sys;
        let (bound, chunks) = identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(super::SmsBios::sha256),
            |id| file::buffer_requirements(&self.machine, id, &mut scratch),
        )?;
        Ok(SmsFileTools {
            scratch,
            directory: Directory::try_new(chunks.max(32))?,
            bound,
        })
    }

    /// # Errors
    /// Refuses provisional cuts, unregistered schemas and short output buffers.
    pub fn sms_save_file(&self, out: &mut [u8], tools: &mut SmsFileTools) -> Result<usize, Error> {
        self.sms_save_file_with_session(out, tools, &[])
    }

    /// # Errors
    /// Refuses invalid session metadata or an unencodable core state.
    pub fn sms_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut SmsFileTools,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, Error> {
        let sys = &self.machine.sys;
        identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(super::SmsBios::sha256),
            |id| file::encode_with_session(&self.machine, id, out, &mut tools.scratch, chunks),
        )
    }

    #[must_use]
    pub fn sms_content_hash(&self) -> [u8; 32] {
        self.machine.sys.cartridge.identity().sha256
    }

    /// # Errors
    /// Refuses an incompatible, invalid or unsupported File before committing.
    pub fn sms_load_file(
        &mut self,
        input: &[u8],
        tools: &mut SmsFileTools,
    ) -> Result<LoadReport, Error> {
        let sys = &self.machine.sys;
        if file::image_epoch(input).is_ok_and(|epoch| self.incompatible_enhancement(epoch)) {
            return Err(Error::Identity("Enhanced PSG"));
        }
        let report = identity(
            sys.config,
            sys.cartridge.identity(),
            sys.bios.as_ref().map(super::SmsBios::sha256),
            |id| {
                file::decode(
                    &mut self.machine,
                    id,
                    input,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            },
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }

    fn incompatible_enhancement(&self, epoch: u32) -> bool {
        // Epochs 13 and 14 distinguish the PSG options before the VDP blanking change.
        matches!(
            (self.machine.sys.config.2, epoch),
            (false, 14 | super::ENHANCED_PSG_EPOCH) | (true, 13 | super::BEHAVIOUR_EPOCH)
        )
    }

    #[must_use]
    pub const fn sms_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    pub fn sms_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses an incompatible or invalid Positional image before committing.
    pub fn sms_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError> {
        if top_state::positional_epoch(input)
            .is_ok_and(|epoch| self.incompatible_enhancement(epoch))
        {
            return Err(StateError::IncompatibleOption("Enhanced PSG"));
        }
        if input.len() != self.sms_positional_len() {
            return Err(StateError::Layout);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            input,
            scratch,
            SmsMachine::validate_image,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gg_pair_content_hash_covers_order_and_each_identity_field() {
        #[cfg(test)]
        use top_cart::sms::Board;
        use top_cart::sms::PayloadIdentity;
        let manifest = GgPairManifest {
            seats: [0x12, 0x34].map(|value| GgPairSeatIdentity {
                payload: PayloadIdentity {
                    bytes: u64::from(value),
                    sha256: [value; 32],
                },
                firmware: Some([value; 32]),
                wiring: Board::LINEAR,
                enhanced_psg: Some(1),
            }),
            cable_revision: 1,
            link_options: super::super::GgLinkOptions::DEFAULT,
        };
        let expected = manifest.content_hash();
        for update in [
            (|m: &mut GgPairManifest| m.seats.swap(0, 1)) as fn(&mut GgPairManifest),
            |m| m.cable_revision += 1,
            |m| m.link_options.cable_model = false,
            |m| m.link_options.rx_error_clear = super::super::GgRxErrorClear::Retain,
        ] {
            let mut changed = manifest;
            update(&mut changed);
            assert_ne!(changed.content_hash(), expected);
        }
        for i in 0..2 {
            for update in [
                (|s: &mut GgPairSeatIdentity| s.payload.bytes += 1) as fn(&mut GgPairSeatIdentity),
                |s| s.payload.sha256[31] ^= 0x80,
                |s| s.firmware = None,
                |s| s.firmware.as_mut().unwrap()[31] ^= 0x80,
                |s| s.wiring = Board::codemasters(true),
                |s| s.enhanced_psg = None,
                |s| s.enhanced_psg = Some(2),
            ] {
                let mut changed = manifest;
                update(&mut changed.seats[i]);
                assert_ne!(changed.content_hash(), expected);
            }
        }
        let mut equal = manifest;
        equal.seats[1] = manifest.seats[0];
        assert_ne!(equal.content_hash(), expected);
    }

    #[test]
    fn gg_pair_file_layout_is_locked() {
        assert_eq!(file::layout::<GgPairFileState>(), 0x91fb_ec20_8d40_7d38);
    }

    #[test]
    fn sg_file_layouts_are_locked() {
        assert_eq!(
            (
                file::layout::<BoardScalars<SgBusState>>(),
                file::layout::<ScIo>()
            ),
            (0x35fa_9e51_21e5_8da6, 0xf127_e8d6_9631_0a8d)
        );
    }

    #[test]
    fn sms_file_layouts_are_locked() {
        assert_eq!(
            (
                file::layout::<BoardV1>(),
                file::layout::<BoardV2>(),
                file::layout::<BoardV3>(),
                file::layout::<BoardV4>(),
                file::layout::<BoardState>(),
                file::layout::<super::super::Fm>(),
                file::layout::<top_vdp::sms::Scalars>(),
            ),
            (
                0x5ef8_4b6f_e58e_bd18,
                0x4f2e_e754_2b52_2d51,
                0xfc8b_bc73_e7dd_9a34,
                0x757f_7d0e_78be_0ba2,
                0xda68_cfdd_4c84_8fee,
                0x3043_68b9_f994_e787,
                0x0618_e751_57c1_9177
            )
        );
    }
    #[test]
    fn epoch_seven_and_v4_files_migrate_with_pending_inputs() {
        use super::super::{SmsInput, SmsPort, SmsPortInput};

        // Saved by 03848d53 (epoch 7, SMS v1 and SVDP v1) and by
        // c01ed434 (SMS v4 and SVDP v2). Both use a one-byte HALT program.
        let fixtures = [
            (
                &include_bytes!("../../tests/fixtures/sms-file-epoch-7.topstate")[..],
                false,
            ),
            (
                &include_bytes!("../../tests/fixtures/sms-file-v4.topstate")[..],
                true,
            ),
        ];
        for (fixture, paddle) in fixtures {
            let boot = || {
                System::sms_direct_boot(
                    SmsBoard::Sms2ExportNtsc,
                    alloc::boxed::Box::from([0x76]),
                    core::num::NonZeroU64::MIN,
                )
                .unwrap()
            };
            let mut expected = boot();
            expected
                .submit_input(Time::md(1000), SmsInput::PadA(1))
                .unwrap();
            if paddle {
                expected
                    .submit_input(
                        Time::md(0),
                        SmsInput::Peripheral {
                            port: SmsPort::One,
                            input: SmsPortInput::Paddle {
                                position: 192,
                                fire: true,
                            },
                        },
                    )
                    .unwrap();
            }
            let mut restored = boot();
            let mut tools = restored.sms_file_tools().unwrap();
            let report = restored.sms_load_file(fixture, &mut tools).unwrap();
            assert_eq!(report.compatibility, file::Compatibility::Migrated);
            assert_eq!(
                super::super::tests::hash(&mut restored),
                super::super::tests::hash(&mut expected)
            );
        }
    }
}
