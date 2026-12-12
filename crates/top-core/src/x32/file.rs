// SPDX-License-Identifier: MPL-2.0
use super::{S32xConfig, S32xMachine, S32xProfile};
use crate::{Composition, MdMachine, System, TableKind};
use alloc::vec::Vec;
use sha2::{Digest, Sha256};
use top_state::file::{
    self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy, Medium,
    Schema, SessionChunk, Visitor,
};
use top_state::{Scratch, StateError, Stateful, pod_struct};
use top_time::{DomainId, Time};

// The board chunk excludes the MD and both SH CPU instances, which must use
// their own File visitors (including the MD CPUs' form-local addresses).
#[derive(Clone, Copy)]
struct LegacyBoardState {
    m: super::Endpoint<{ super::M_MASTERS }>,
    x: super::Endpoint<{ super::X_MASTERS }>,
    transfers: super::driver::Transfers,
    sdram_fixture: u32,
    map: super::map::Map,
    comm_cycle: top_bus::Transaction,
    pair_comm_cycle: top_bus::Transaction,
    sound_cart_end: Option<u64>,
    irq_edges: [Option<u64>; 3],
    fifo: super::dreq::Fifo,
    pwm: super::pwm::Pwm,
    integration: Option<super::pwm::Integration>,
    video: super::video::Registers,
}
pod_struct!(LegacyBoardState {
    2 => m: super::Endpoint<{ super::M_MASTERS }>,
    3 => x: super::Endpoint<{ super::X_MASTERS }>,
    4 => transfers: super::driver::Transfers, 5 => sdram_fixture: u32,
    7 => map: super::map::Map, 8 => comm_cycle: top_bus::Transaction,
    9 => pair_comm_cycle: top_bus::Transaction, 10 => sound_cart_end: Option<u64>,
    11 => irq_edges: [Option<u64>; 3], 12 => fifo: super::dreq::Fifo,
    13 => pwm: super::pwm::Pwm, 14 => integration: Option<super::pwm::Integration>,
    15 => video: super::video::Registers,
});

#[derive(Clone, Copy)]
struct BoardState {
    legacy: LegacyBoardState,
    receiver: super::input::State,
}
pod_struct!(BoardState {1 => legacy: LegacyBoardState, 16 => receiver: super::input::State});

#[derive(Clone, Copy)]
struct PeerBoardState {
    board: BoardState,
    turns: super::peer::Turns,
}
pod_struct!(PeerBoardState { 1 => board: BoardState, 17 => turns: super::peer::Turns });

#[derive(Clone, Copy)]
struct PlayBoardState {
    board: BoardState,
    cooperative: super::cooperative::State,
}
pod_struct!(PlayBoardState { 1 => board: BoardState, 18 => cooperative: super::cooperative::State });

// The v13 pin-integrator history is retained only for File migration.
#[derive(Clone, Copy)]
struct BoardStateV13 {
    m: super::Endpoint<{ super::M_MASTERS }>,
    x: super::Endpoint<{ super::X_MASTERS }>,
    transfers: super::driver::Transfers,
    sdram_fixture: u32,
    map: super::map::Map,
    comm_cycle: top_bus::Transaction,
    pair_comm_cycle: top_bus::Transaction,
    sound_cart_end: Option<u64>,
    irq_edges: [Option<u64>; 3],
    fifo: super::dreq::Fifo,
    pwm: super::pwm::Pwm,
    integration: Option<super::pwm::LegacyIntegration>,
    video: super::video::Registers,
}
pod_struct!(BoardStateV13 {
    2 => m: super::Endpoint<{ super::M_MASTERS }>,
    3 => x: super::Endpoint<{ super::X_MASTERS }>,
    4 => transfers: super::driver::Transfers, 5 => sdram_fixture: u32,
    7 => map: super::map::Map, 8 => comm_cycle: top_bus::Transaction,
    9 => pair_comm_cycle: top_bus::Transaction, 10 => sound_cart_end: Option<u64>,
    11 => irq_edges: [Option<u64>; 3], 12 => fifo: super::dreq::Fifo,
    13 => pwm: super::pwm::Pwm, 14 => integration: Option<super::pwm::LegacyIntegration>,
    15 => video: super::video::Registers,
});

impl<const LINK: bool, const GRID: bool, const PEER: bool> FileMachine
    for S32xMachine<LINK, GRID, PEER>
{
    fn validate_image(s: &Self::Scalars, config: &S32xConfig, cut: Time) -> Result<(), StateError> {
        if cut.domain != DomainId::Md || cut.edge != s.pair.edge() {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, config)?;
        MdMachine::validate_image(&s.md, &config.md, cut)
    }

    #[allow(clippy::too_many_lines)] // Keep the positional layouts and legacy migration in wire order.
    fn visit<V: Visitor>(s: &mut Self::Scalars, v: &mut V) -> Result<(), Error> {
        MdMachine::visit(&mut s.md, v)?;
        s.pair.visit_file(v)?;
        let mut board = LegacyBoardState {
            m: s.m,
            x: s.x,
            transfers: s.transfers,
            sdram_fixture: s.sdram_fixture,
            map: s.map,
            comm_cycle: s.comm_cycle,
            pair_comm_cycle: s.pair_comm_cycle,
            sound_cart_end: s.sound_cart_end,
            irq_edges: s.irq_edges,
            fifo: s.fifo,
            pwm: s.pwm,
            integration: s.integration,
            video: s.video,
        };
        if GRID {
            let mut current = BoardState {
                legacy: board,
                receiver: s.receiver,
            };
            let schema = Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            };
            if PEER {
                let mut peer = PeerBoardState {
                    board: current,
                    turns: s.turns,
                };
                v.instance(
                    *b"X32 ",
                    &Schema {
                        tag: Self::CHUNK,
                        version: 17,
                        previous: None,
                    },
                    &mut peer,
                )?;
                current = peer.board;
                s.turns = peer.turns;
            } else {
                let mut play = PlayBoardState {
                    board: current,
                    cooperative: s.cooperative,
                };
                v.instance(*b"X32 ", &schema, &mut play)?;
                s.cooperative = play.cooperative;
                current = play.board;
            }
            board = current.legacy;
            s.receiver = current.receiver;
        } else {
            v.instance(
                *b"X32 ",
                &Schema {
                    tag: Self::CHUNK,
                    version: Self::VERSION,
                    previous: Some(|prior, current: &mut LegacyBoardState| {
                        let mut old = BoardStateV13 {
                            m: current.m,
                            x: current.x,
                            transfers: current.transfers,
                            sdram_fixture: current.sdram_fixture,
                            map: current.map,
                            comm_cycle: current.comm_cycle,
                            pair_comm_cycle: current.pair_comm_cycle,
                            sound_cart_end: current.sound_cart_end,
                            irq_edges: current.irq_edges,
                            fifo: current.fifo,
                            pwm: current.pwm,
                            video: current.video,
                            integration: None,
                        };
                        prior.decode(
                            &Schema {
                                tag: *b"SERX",
                                version: 13,
                                previous: None,
                            },
                            &mut old,
                        )?;
                        current.m = old.m;
                        current.x = old.x;
                        current.transfers = old.transfers;
                        current.sdram_fixture = old.sdram_fixture;
                        current.map = old.map;
                        current.comm_cycle = old.comm_cycle;
                        current.pair_comm_cycle = old.pair_comm_cycle;
                        current.sound_cart_end = old.sound_cart_end;
                        current.irq_edges = old.irq_edges;
                        current.fifo = old.fifo;
                        current.pwm = old.pwm;
                        current.video = old.video;
                        current.integration = old.integration.map(|v| v.restart(old.pwm));
                        Ok(())
                    }),
                },
                &mut board,
            )?;
        }
        s.m = board.m;
        s.x = board.x;
        s.transfers = board.transfers;
        s.sdram_fixture = board.sdram_fixture;
        s.map = board.map;
        s.comm_cycle = board.comm_cycle;
        s.pair_comm_cycle = board.pair_comm_cycle;
        s.sound_cart_end = board.sound_cart_end;
        s.irq_edges = board.irq_edges;
        s.fifo = board.fifo;
        s.pwm = board.pwm;
        s.integration = board.integration;
        s.video = board.video;
        Ok(())
    }
}

pub(super) struct Configuration {
    media: [Medium; 3], // MD vector overlay, master boot, slave boot
    profile: [u8; 6],
    tables: [u8; 24],
    grid: bool,
    peer: bool,
}
impl Configuration {
    pub(super) fn new<const LINK: bool, const GRID: bool, const PEER: bool>(
        boot: [Medium; 2],
        overlay: &[u8],
        boot_profile: u8,
        wdt: bool,
        policy: super::map::BootPolicy,
    ) -> Self {
        let mut tables = [0; 24];
        for (out, kind) in
            tables
                .chunks_exact_mut(8)
                .zip([TableKind::Fast, TableKind::Exact, TableKind::Audit])
        {
            out.copy_from_slice(
                &S32xProfile::<LINK, GRID, PEER>::table(kind)
                    .fingerprint()
                    .to_be_bytes(),
            );
        }
        let [master, slave] = boot;
        Self {
            grid: GRID,
            peer: PEER,
            media: [
                Medium {
                    hash: Sha256::digest(overlay).into(),
                    len: overlay.len() as u64,
                },
                master,
                slave,
            ],
            profile: [
                boot_profile,
                u8::from(LINK),
                u8::from(wdt),
                u8::from(policy.comm),
                u8::from(policy.ren),
                u8::from(policy.strict),
            ],
            tables,
        }
    }
}
impl S32xConfig {
    fn with_identity<T>(
        &self,
        f: impl FnOnce(&Identity<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.md.with_file_identity(|id| {
            let mut fields: Vec<_> = id
                .fields
                .iter()
                .map(|field| IdentityField {
                    name: field.name,
                    bytes: field.bytes,
                })
                .collect();
            fields.extend([
                IdentityField {
                    name: "32X composition",
                    bytes: b"serial cartridge v2",
                },
                IdentityField {
                    name: "32X fixture/SCI/watchdog profile",
                    bytes: &self.file.profile[..3],
                },
                IdentityField {
                    name: "32X cold boot hypotheses",
                    bytes: &self.file.profile[3..],
                },
                IdentityField {
                    name: "32X table fingerprints",
                    bytes: &self.file.tables,
                },
            ]);
            if self.cooperative {
                fields.push(IdentityField {
                    name: "32X Play timing",
                    bytes: if self.fast_cartridge_rom {
                        b"cooperative/3;sh=scalar;md=14;peer=10;sh-md=50;fifo=8;cart-rom=fast"
                    } else {
                        b"cooperative/3;sh=scalar;md=14;peer=10;sh-md=50;fifo=8"
                    },
                });
            }
            if self.file.peer {
                fields.push(IdentityField {
                    name: "32X SH peer rule",
                    bytes: super::peer::IDENTITY,
                });
            }
            if self.file.grid {
                fields.push(IdentityField {
                    name: "32X CPU input receiver",
                    bytes: super::input::IDENTITY,
                });
            }
            let manifest: Vec<_> = id
                .manifest
                .iter()
                .chain(&self.file.media)
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .collect();
            f(&Identity {
                fields: &fields,
                manifest: &manifest,
                ..*id
            })
        })
    }

    pub(super) fn fingerprint(&self) -> [u8; 16] {
        self.with_identity(|id| {
            let mut h = Sha256::new();
            for field in id.fields {
                h.update((field.name.len() as u64).to_be_bytes());
                h.update(field.name.as_bytes());
                h.update((field.bytes.len() as u64).to_be_bytes());
                h.update(field.bytes);
            }
            for medium in id.manifest {
                h.update(medium.hash);
                h.update(medium.len.to_be_bytes());
            }
            Ok(h.finalize()[..16].try_into().unwrap())
        })
        .unwrap()
    }
}

/// Reusable File workspace for one compatible cartridge 32X configuration.
pub struct S32xFileTools<
    const LINK: bool = false,
    const GRID: bool = true,
    const PEER: bool = false,
> {
    scratch: Scratch<S32xMachine<LINK, GRID, PEER>>,
    directory: Directory,
    bound: usize,
}
impl<const LINK: bool, const GRID: bool, const PEER: bool> S32xFileTools<LINK, GRID, PEER> {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }

    /// Inspect validated container framing with the reusable directory.
    /// # Errors
    /// Refuses malformed framing or checksums.
    pub fn session_chunks<'a>(
        &'a mut self,
        input: &'a [u8],
    ) -> Result<impl Iterator<Item = SessionChunk<'a>> + use<'a, LINK, GRID, PEER>, Error> {
        file::session_chunks(input, &mut self.directory)
    }
}
impl<const LINK: bool, const GRID: bool, const PEER: bool> System<S32xProfile<LINK, GRID, PEER>> {
    /// Allocate the reusable scalar and directory storage for File operations.
    /// # Errors
    /// Refuses unrepresentable sizes.
    pub fn file_tools(
        &self,
        session_chunks: usize,
    ) -> Result<S32xFileTools<LINK, GRID, PEER>, Error> {
        let mut scratch = Scratch::new(S32xProfile::<LINK, GRID, PEER>::scalar_seed(
            &self.machine.sys,
        ));
        let (bound, chunks) = self
            .machine
            .sys
            .config
            .with_identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(S32xFileTools {
            scratch,
            bound,
            directory: Directory::try_new(
                chunks.checked_add(session_chunks).ok_or(Error::Capacity)?,
            )?,
        })
    }

    /// Encode the canonical cut. Persist only the returned prefix.
    /// # Errors
    /// Refuses short buffers, provisional cuts and unregistered layouts.
    pub fn save_file(
        &self,
        out: &mut [u8],
        tools: &mut S32xFileTools<LINK, GRID, PEER>,
    ) -> Result<usize, Error> {
        self.save_file_with_session(out, tools, &[])
    }

    /// Encode with caller-owned session metadata; add its encoded size to the buffer.
    /// # Errors
    /// Refuses invalid session keys, short buffers and provisional cuts.
    pub fn save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut S32xFileTools<LINK, GRID, PEER>,
        session: &[SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.machine.sys.config.with_identity(|id| {
            file::encode_with_session(&self.machine, id, out, &mut tools.scratch, session)
        })
    }

    /// Validate the complete image before replacing machine state and debug history.
    /// # Errors
    /// Refuses incompatible identities, media, continuations and damaged data.
    pub fn load_file(
        &mut self,
        input: &[u8],
        tools: &mut S32xFileTools<LINK, GRID, PEER>,
    ) -> Result<LoadReport, Error> {
        self.load_file_with_session(input, tools)
            .map(|(report, _)| report)
    }

    /// Load a canonical cut and borrow its validated session chunks.
    /// # Errors
    /// As for [`Self::load_file`].
    pub fn load_file_with_session<'a>(
        &mut self,
        input: &'a [u8],
        tools: &'a mut S32xFileTools<LINK, GRID, PEER>,
    ) -> Result<
        (
            LoadReport,
            impl Iterator<Item = SessionChunk<'a>> + use<'a, LINK, GRID, PEER>,
        ),
        Error,
    > {
        let config = self.machine.sys.config.clone();
        let loaded = config.with_identity(|id| {
            file::decode_with_session(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(loaded)
    }

    #[must_use]
    pub fn positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Encode the self-contained same-schema form at this cut.
    /// # Errors
    /// Refuses a short buffer or provisional cut.
    pub fn encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<S32xMachine<LINK, GRID, PEER>>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, top_state::Form::Positional, out, scratch)
    }

    /// Validate a compatible Positional image before replacing the cut.
    /// # Errors
    /// Refuses malformed data, mismatched identities and invalid continuations.
    pub fn decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<S32xMachine<LINK, GRID, PEER>>,
    ) -> Result<(), StateError> {
        top_state::decode_checked(
            &mut self.machine,
            top_state::Form::Positional,
            input,
            scratch,
            S32xMachine::<LINK, GRID, PEER>::validate_image,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn previous_board(s: &super::S32xScalars) -> Vec<u8> {
    use top_state::Pod;
    struct Bytes(Vec<u8>);
    impl top_state::Put for Bytes {
        fn put(&mut self, value: &[u8]) {
            self.0.extend_from_slice(value);
        }
    }
    assert_eq!(file::layout::<BoardStateV13>(), 0xd4dd_972a_6e09_ce39);
    let old = BoardStateV13 {
        m: s.m,
        x: s.x,
        transfers: s.transfers,
        sdram_fixture: s.sdram_fixture,
        map: s.map,
        comm_cycle: s.comm_cycle,
        pair_comm_cycle: s.pair_comm_cycle,
        sound_cart_end: s.sound_cart_end,
        irq_edges: s.irq_edges,
        fifo: s.fifo,
        pwm: s.pwm,
        video: s.video,
        integration: s
            .integration
            .map(|v| super::pwm::LegacyIntegration::at_grid(v.grid())),
    };
    let mut bytes = Bytes(Vec::new());
    old.put_file(&mut bytes);
    bytes.0
}
