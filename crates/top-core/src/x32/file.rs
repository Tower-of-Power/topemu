// SPDX-License-Identifier: MPL-2.0
use super::{S32xConfig, S32xMachine, S32xProfile, XLink, XScalars};
use crate::{Composition, MdMachine, System, TableKind};
use alloc::vec::Vec;
use sha2::{Digest, Sha256};
use top_state::file::{
    self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy, Medium,
    Schema, SessionChunk, Visitor,
};
use top_state::{Pod, Scratch, StateError, Stateful, pod_struct};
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
struct BoardState<B> {
    devices: B,
    receiver: super::input::State,
}
pod_struct!([B: Pod] BoardState<B> {1 => devices: B, 16 => receiver: super::input::State});

#[derive(Clone, Copy)]
struct PeerBoardState {
    board: BoardState<LegacyBoardState>,
    turns: super::peer::Turns,
}
pod_struct!(PeerBoardState {
    1 => board: BoardState<LegacyBoardState>, 17 => turns: super::peer::Turns,
});

#[derive(Clone, Copy)]
struct PlayBoardState<B> {
    board: BoardState<B>,
    cooperative: super::cooperative::State,
}
pod_struct!([B: Pod] PlayBoardState<B> {
    1 => board: BoardState<B>, 18 => cooperative: super::cooperative::State,
});

impl<B: Pod> PlayBoardState<B> {
    fn visit_file<V: Visitor>(&mut self, v: &mut V, version: u16) -> Result<(), Error> {
        v.instance(
            *b"X32 ",
            &Schema {
                tag: *b"SERX",
                version,
                previous: None,
            },
            self,
        )
    }
}

// Unlike cart SERX v23, 32X CD stores the physical adapter link in
// place of the standalone endpoint harness. Version the two separately.
const CD_BOARD_VERSION: u16 = 24;

#[derive(Clone, Copy)]
struct CdBoardState {
    link: XLink,
    fifo: super::dreq::Fifo,
    pwm: super::pwm::Pwm,
    integration: Option<super::pwm::Integration>,
    video: super::video::Registers,
}
pod_struct!(CdBoardState {
    1 => link: XLink, 12 => fifo: super::dreq::Fifo,
    13 => pwm: super::pwm::Pwm, 14 => integration: Option<super::pwm::Integration>,
    15 => video: super::video::Registers,
});

impl XScalars {
    pub(crate) fn visit_cd<V: Visitor>(
        &mut self,
        link: &mut XLink,
        v: &mut V,
    ) -> Result<(), Error> {
        self.pair.visit_file(v)?;
        let mut state = PlayBoardState {
            board: BoardState {
                devices: CdBoardState {
                    link: *link,
                    fifo: self.fifo,
                    pwm: self.pwm,
                    integration: self.integration,
                    video: self.video,
                },
                receiver: self.receiver,
            },
            cooperative: self.cooperative,
        };
        state.visit_file(v, CD_BOARD_VERSION)?;
        let devices = state.board.devices;
        *link = devices.link;
        self.fifo = devices.fifo;
        self.pwm = devices.pwm;
        self.integration = devices.integration;
        self.video = devices.video;
        self.receiver = state.board.receiver;
        self.cooperative = state.cooperative;
        Ok(())
    }
}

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
    fifo: super::dreq::LegacyFifo,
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
    11 => irq_edges: [Option<u64>; 3], 12 => fifo: super::dreq::LegacyFifo,
    13 => pwm: super::pwm::Pwm, 14 => integration: Option<super::pwm::LegacyIntegration>,
    15 => video: super::video::Registers,
});

fn migrate_v13(prior: file::Prior<'_>, current: &mut LegacyBoardState) -> Result<(), Error> {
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
        fifo: current.fifo.to_legacy(),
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
    let integration = old.integration.map(|v| v.restart(old.pwm)).transpose()?;
    current.m = old.m;
    current.x = old.x;
    current.transfers = old.transfers;
    current.sdram_fixture = old.sdram_fixture;
    current.map = old.map;
    current.comm_cycle = old.comm_cycle;
    current.pair_comm_cycle = old.pair_comm_cycle;
    current.sound_cart_end = old.sound_cart_end;
    current.irq_edges = old.irq_edges;
    current.fifo = old.fifo.into_current();
    current.pwm = old.pwm;
    current.video = old.video;
    current.integration = integration;
    Ok(())
}

// Migrations step one revision at a time. Versions 14-20 have no migration into
// v21; passing `current` fails the lock check if one of those versions is read,
// while v13 steps through to `migrate_v13`.
fn skip_unmigrated(
    prior: file::Prior<'_>,
    current: &mut LegacyBoardState,
    version: u16,
    previous: file::Migration<LegacyBoardState>,
) -> Result<(), Error> {
    prior.decode(
        &Schema {
            tag: *b"SERX",
            version,
            previous: Some(previous),
        },
        current,
    )
}
fn upgrade_v20(p: file::Prior<'_>, c: &mut LegacyBoardState) -> Result<(), Error> {
    skip_unmigrated(p, c, 20, upgrade_v19)
}
fn upgrade_v19(p: file::Prior<'_>, c: &mut LegacyBoardState) -> Result<(), Error> {
    skip_unmigrated(p, c, 19, upgrade_v18)
}
fn upgrade_v18(p: file::Prior<'_>, c: &mut LegacyBoardState) -> Result<(), Error> {
    skip_unmigrated(p, c, 18, upgrade_v17)
}
fn upgrade_v17(p: file::Prior<'_>, c: &mut LegacyBoardState) -> Result<(), Error> {
    skip_unmigrated(p, c, 17, upgrade_v16)
}
fn upgrade_v16(p: file::Prior<'_>, c: &mut LegacyBoardState) -> Result<(), Error> {
    skip_unmigrated(p, c, 16, upgrade_v15)
}
fn upgrade_v15(p: file::Prior<'_>, c: &mut LegacyBoardState) -> Result<(), Error> {
    skip_unmigrated(p, c, 15, upgrade_v14)
}
fn upgrade_v14(p: file::Prior<'_>, c: &mut LegacyBoardState) -> Result<(), Error> {
    skip_unmigrated(p, c, 14, migrate_v13)
}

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
                devices: board,
                receiver: s.receiver,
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
                        version: Self::VERSION,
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
                play.visit_file(v, Self::VERSION)?;
                s.cooperative = play.cooperative;
                current = play.board;
            }
            board = current.devices;
            s.receiver = current.receiver;
        } else {
            v.instance(
                *b"X32 ",
                &Schema {
                    tag: Self::CHUNK,
                    version: Self::VERSION,
                    previous: Some(upgrade_v20),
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
        if let Some(pro) = &mut s.pro {
            v.instance(
                super::pro::PATH,
                &Schema {
                    tag: super::pro::PATH,
                    version: super::pro::VERSION,
                    previous: None,
                },
                pro,
            )?;
            v.instance(
                *b"XPRL",
                &Schema {
                    tag: *b"XPRL",
                    version: 1,
                    previous: None,
                },
                &mut s.cart_read,
            )?;
        }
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
        strict: bool,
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
                // Former HACK-0018 and HACK-0019 switches, fixed at their
                // default so files saved with it still match.
                1,
                1,
                u8::from(strict),
            ],
            tables,
        }
    }

    /// The digests of the vector overlay and of the master and slave boot
    /// ROMs. `None` for a machine that a fixture started.
    pub(super) fn firmware(&self) -> Option<[[u8; 32]; 3]> {
        (self.profile[0] == 2).then(|| self.media.each_ref().map(|medium| medium.hash))
    }
}
impl S32xConfig {
    fn with_identity<T>(
        &self,
        f: impl FnOnce(&Identity<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.md.with_file_identity(|id| {
            // Both SH-2s can be at instruction boundaries, with zero
            // continuation keys. Bind their revisions even at those cuts.
            let sh = top_sh7604::CONTINUATION_REVISIONS.map(u16::to_be_bytes);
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
            let play_timing = (self.play_schedule == super::CartridgeSchedule::Cooperative)
                .then(|| self.main_service.play_identity(self.fast_cartridge_rom));
            if let Some(timing) = &play_timing {
                fields.push(IdentityField {
                    name: "32X Play timing",
                    bytes: timing.as_bytes(),
                });
            }
            if let Some(pro) = &self.pro {
                fields.extend([
                    IdentityField {
                        name: super::pro::SD_IDENTITY_FIELD,
                        bytes: &pro.sd_identity,
                    },
                    IdentityField {
                        name: "Mega EverDrive PRO configuration",
                        bytes: &pro.identity,
                    },
                ]);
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
            fields.push(IdentityField {
                name: "32X SH7604 revisions",
                bytes: sh.as_flattened(),
            });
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
        self.check_state_support()?;
        let mut scratch =
            Scratch::new(S32xProfile::<LINK, GRID, PEER>::scalar_seed(self.machine()));
        let (bound, chunks) = self
            .machine()
            .config
            .with_identity(|id| file::buffer_requirements(self.state(), id, &mut scratch))?;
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
        self.check_state_support()?;
        self.machine().config.with_identity(|id| {
            file::encode_with_session(self.state(), id, out, &mut tools.scratch, session)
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
        self.check_state_support()?;
        let config = self.machine().config.clone();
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

    #[must_use]
    pub fn positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    /// Encode the self-contained same-schema form at this cut.
    /// # Errors
    /// Refuses a short buffer or provisional cut.
    pub fn encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<S32xMachine<LINK, GRID, PEER>>,
    ) -> Result<(), StateError> {
        self.check_state_support()?;
        top_state::encode(self.state(), top_state::Form::Positional, out, scratch)
    }

    /// Validate a compatible Positional image before replacing the cut.
    /// # Errors
    /// Refuses malformed data, mismatched identities and invalid continuations.
    pub fn decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<S32xMachine<LINK, GRID, PEER>>,
    ) -> Result<(), StateError> {
        self.check_state_support()?;
        self.access(&crate::md::OWNER_KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                top_state::Form::Positional,
                input,
                scratch,
                S32xMachine::<LINK, GRID, PEER>::validate_image,
            )
        })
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
        fifo: s.fifo.to_legacy(),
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
