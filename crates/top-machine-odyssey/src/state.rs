// SPDX-License-Identifier: MPL-2.0
//! Saved state of the Odyssey: launch identity, one scalar instance per unit
//! on the paths of ADR-0047 §3, and their validation.
//!
//! The console has no memory, so there are no blocks. The lengths of the
//! size one-shots are not saved: they follow from the board run and the
//! card.

use sha2::{Digest, Sha256};
use top_odyssey::{
    MACHINE_TAG,
    ball::BallDrive,
    board::Position,
    card::LinkSet,
    controls::{ConsolePanel, PlayerUnit},
    logic::{Crowbar, FlipFlop},
    rifle::Rifle,
    timing::{Beam, TICKS_PER_SECOND},
    video::LineVideo,
};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Identity, IdentityField, Schema, Visitor},
};
use top_time::Time;

use crate::{BEHAVIOUR_EPOCH, Config, machine::Machine, run::valid_cut};

pub(crate) const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
const CARD_PATH: [u8; 4] = [1, 0, 0, 0];
const PLAYER_1_PATH: [u8; 4] = [2, 1, 0, 0];
const PLAYER_2_PATH: [u8; 4] = [2, 2, 0, 0];
const PANEL_PATH: [u8; 4] = [3, 0, 0, 0];
const JACK_PATH: [u8; 4] = [4, 0, 0, 0];

const BOARD_CHUNK: [u8; 4] = *b"ODBD";
const JACK_CHUNK: [u8; 4] = *b"ODRF";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] =
    b"Magnavox Odyssey 1TL200; card slot, two player units, console panel, accessory jack";

/// The links of a card in one fixed form: the canonical nets as big-endian pin
/// masks (ADR-0066 §3.1).
#[must_use]
pub fn card_bytes(links: &LinkSet) -> [u8; 64] {
    let mut out = [0; 64];
    for (bytes, net) in out.chunks_exact_mut(8).zip(links.canonical().nets()) {
        bytes.copy_from_slice(&net.to_be_bytes());
    }
    out
}

/// The links that [`card_bytes`] gave. `None` for bytes that are no card.
#[must_use]
pub fn card_from_bytes(bytes: &[u8]) -> Option<LinkSet> {
    let bytes: &[u8; 64] = bytes.try_into().ok()?;
    let mut nets = [0; 8];
    for (net, bytes) in nets.iter_mut().zip(bytes.chunks_exact(8)) {
        *net = u64::from_be_bytes(bytes.try_into().ok()?);
    }
    LinkSet::from_nets(nets).map(LinkSet::canonical)
}

/// What identifies a card as content: it holds no bytes, so this stands for the
/// hash of a file (ADR-0066 §3.1, scheme 2).
#[must_use]
pub fn card_digest(links: &LinkSet) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"topemu/odyssey-card/v1\0");
    hash.update(card_bytes(links));
    hash.finalize().into()
}

/// Launch inputs a state must agree with.
#[derive(Clone, Copy)]
pub struct Parameters {
    config: Config,
    /// Board run, vertical profile, rifle.
    geometry: [u8; 3],
    /// The nets of the card as big-endian pin masks.
    links: [u8; 64],
    tables: u64,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(config: Config) -> Self {
        let geometry = [config.run as u8, config.lock as u8, u8::from(config.rifle)];
        let links = card_bytes(&config.links);
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(geometry);
        hash.update(links);
        hash.update(tables.to_be_bytes());
        hash.update(TICKS_PER_SECOND.to_be_bytes());
        hash.update([config.power.profile as u8]);
        hash.update(config.power.seed.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            config,
            geometry,
            links,
            tables,
            fingerprint,
        }
    }

    pub(crate) const fn launch(&self) -> &Config {
        &self.config
    }

    /// Pass the launch identity to the state file codec.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: self.config.power,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "geometry",
                    bytes: &self.geometry,
                },
                IdentityField {
                    name: "card links",
                    bytes: &self.links,
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &[],
        })
    }
}

/// Control voltages of one spot generator on the last line evaluated.
#[derive(Clone, Copy, Eq, PartialEq, Pod)]
struct SpotScalars {
    #[id(1)]
    horizontal_mv: u16,
    #[id(2)]
    vertical_mv: u16,
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    beam: Beam,
    #[id(2)]
    spots: [SpotScalars; 4],
    #[id(3)]
    ball: BallDrive,
    #[id(4)]
    english: FlipFlop,
    #[id(5)]
    ball_flip_flop: FlipFlop,
    #[id(6)]
    crowbar: Crowbar,
    #[id(7)]
    positions: [Position; 2],
    /// The line in progress, which a cut can divide.
    #[id(8)]
    video: LineVideo,
    #[id(9)]
    touching: u8,
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    card: LinkSet,
    #[id(3)]
    player_1: PlayerUnit,
    #[id(4)]
    player_2: PlayerUnit,
    #[id(5)]
    panel: ConsolePanel,
    #[id(6)]
    jack: Rifle,
}

/// The jack before the rifle had a trigger and a pump to hold.
#[derive(Clone, Copy, Pod)]
struct JackV1 {
    #[id(1)]
    connected: bool,
    #[id(2)]
    threshold: u16,
}

/// Nobody held the rifle in a state of version 1.
fn jack_from_v1(prior: file::Prior<'_>, jack: &mut Rifle) -> Result<(), file::Error> {
    let schema = Schema::<JackV1> {
        tag: JACK_CHUNK,
        version: 1,
        previous: None,
    };
    let mut old = JackV1 {
        connected: false,
        threshold: 0,
    };
    prior.decode(&schema, &mut old)?;
    *jack = Rifle {
        connected: old.connected,
        threshold: old.threshold,
        ..Rifle::DETACHED
    };
    Ok(())
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(
            board,
            BoardScalars,
            BOARD_PATH,
            BOARD_CHUNK,
            BOARD_VERSION,
            None
        );
        $visit!(card, LinkSet, CARD_PATH, *b"ODSL", 1_u16, None);
        $visit!(player_1, PlayerUnit, PLAYER_1_PATH, *b"ODPU", 1_u16, None);
        $visit!(player_2, PlayerUnit, PLAYER_2_PATH, *b"ODPU", 1_u16, None);
        $visit!(panel, ConsolePanel, PANEL_PATH, *b"ODPN", 1_u16, None);
        $visit!(
            jack,
            Rifle,
            JACK_PATH,
            JACK_CHUNK,
            2_u16,
            Some(jack_from_v1)
        );
    };
}

impl Machine {
    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.params.tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// Capture every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let board = &self.board;
        let [player_1, player_2] = board.players;
        Scalars {
            board: BoardScalars {
                beam: board.beam,
                spots: board.spots.map(|spot| SpotScalars {
                    horizontal_mv: spot.h_control_mv,
                    vertical_mv: spot.v_control_mv,
                }),
                ball: board.ball,
                english: board.english,
                ball_flip_flop: board.ball_flip_flop,
                crowbar: board.crowbar,
                positions: board.positions,
                video: self.video,
                touching: self.touching,
            },
            card: board.links,
            player_1,
            player_2,
            panel: board.panel,
            jack: board.rifle,
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        let board = &mut self.board;
        board.beam = s.board.beam;
        for (spot, saved) in board.spots.iter_mut().zip(s.board.spots) {
            spot.h_control_mv = saved.horizontal_mv;
            spot.v_control_mv = saved.vertical_mv;
        }
        board.ball = s.board.ball;
        board.english = s.board.english;
        board.ball_flip_flop = s.board.ball_flip_flop;
        board.crowbar = s.board.crowbar;
        board.positions = s.board.positions;
        board.links = s.card;
        board.players = [s.player_1, s.player_2];
        board.panel = s.panel;
        board.rifle = s.jack;
        board.size_spots();
        self.video = s.board.video;
        self.touching = s.board.touching;
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let board = &s.board;
        let lags = board
            .positions
            .iter()
            .flat_map(|unit| [unit.horizontal, unit.vertical])
            .chain([board.ball.horizontal, board.ball.vertical]);
        if s.card != params.config.links
            || s.jack.connected != params.config.rifle
            || !lags.into_iter().all(top_odyssey::ball::Lag::is_plausible)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let config = &params.config;
        let timing = config
            .run
            .timing(config.lock)
            .ok_or(StateError::InvalidScalar)?;
        let board = &s.board;
        let next = board.beam.line_start;
        // The next line starts at the cut or less than a line after it.
        let reached = if cut.edge == 0 {
            next == 0
        } else {
            next.checked_sub(cut.edge)
                .is_some_and(|ahead| ahead < timing.line_ticks)
        };
        let signal = next != 0 && s.card.wiring().powered;
        let video = if signal {
            board.video.is_valid(timing.line_ticks)
        } else {
            board.video == LineVideo::NO_SIGNAL && board.touching == 0
        };
        if !valid_cut(cut) || !reached || board.beam != Beam::at(next, &timing) || !video {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr, $previous:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(describe);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr, $previous:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr, $previous:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: $previous,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
