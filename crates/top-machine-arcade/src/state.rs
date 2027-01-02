// SPDX-License-Identifier: MPL-2.0
//! ADR-0075 §2. ARC0 retains its original bank and tick. The active
//! driver owns its additional banks, state and chip continuations.

use crate::CabinetInput;
use crate::drivers::{
    atarisy2, atomiswave, frogger, irem_m52, midway, naomi, test_board, zn1_capcom,
};
use crate::{ArcadeMachine, BoardId, DriverInfo, LoadedRegions, MACHINE_TAG};
use sha2::{Digest, Sha256};
use top_arcade_atarisy2 as sys2;
use top_arcade_cps1::{Board, Config, Scalars as CpsState};
use top_arcade_cps2::{Board as Cps2Board, Scalars as Cps2State};
use top_arcade_cps3::{
    Board as Cps3Board, Config as Cps3Config, DiscScalars, Scalars as Cps3State,
};
use top_arcade_frogger::Board as FroggerBoard;
use top_arcade_irem_m52::Board as IremM52Board;
use top_arcade_midway as mid;
use top_arcade_model1 as model1;
use top_arcade_psikyo_sh2 as psikyo;
use top_arcade_system32 as sys32;
use top_core::CdMedia;
use top_state::{Get, ScalarState};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Prior, Schema,
        Visitor,
    },
};
use top_time::Time;

/// Bytes of a disc frame, subcode included.
const FRAME_BYTES: u64 = 2_448;

#[derive(Clone, Copy)]
pub(crate) enum DriverConfig {
    Test,
    Cps1(Config, u8),
    Frogger(top_arcade_frogger::Config),
    Cps2(top_arcade_cps2::Config),
    Cps3(Cps3Config),
    System32(sys32::Config),
    Model1(model1::Config, u8),
    Atomiswave(atomiswave::Config),
    Naomi(naomi::Config),
    Midway(mid::Config, midway::Wiring),
    IremM52(top_arcade_irem_m52::Config),
    AtariSystem2(sys2::Config, atarisy2::Panel),
    PsikyoSh2(psikyo::Config),
    Zn1Capcom(zn1_capcom::Config),
}

#[derive(Clone, Copy)]
pub struct Parameters {
    board: BoardId,
    pub(crate) dips: u8,
    banks: [u8; 3],
    config: DriverConfig,
    continuations: [u64; 2],
    digest: [u8; 32],
    length: u64,
    /// Digest and length of the disc of a CPS-3 that installs from one.
    disc: Option<([u8; 32], u64)>,
    epoch: u32,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(
        driver: &DriverInfo,
        switches: &[u8],
        regions: &LoadedRegions,
        config: DriverConfig,
    ) -> Self {
        let board = driver.board_id;
        let mut banks = [0; 3];
        banks[..switches.len()].copy_from_slice(switches);
        let dips = banks[0];
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update((board as u16).to_be_bytes());
        hash.update(driver.epoch.to_be_bytes());
        hash.update(driver.clock.numerator.get().to_be_bytes());
        hash.update(driver.clock.denominator.get().to_be_bytes());
        hash.update(ArcadeMachine::resource_table().fingerprint().to_be_bytes());
        hash.update(switches);
        match config {
            DriverConfig::Test
            | DriverConfig::Frogger(_)
            | DriverConfig::IremM52(_)
            | DriverConfig::System32(_)
            | DriverConfig::AtariSystem2(..)
            | DriverConfig::Zn1Capcom(_)
            | DriverConfig::Cps3(_) => {}
            DriverConfig::Cps1(_, profile) | DriverConfig::Model1(_, profile) => {
                hash.update([profile]);
            }
            DriverConfig::Cps2(cfg) => hash.update(cfg.wiring()),
            DriverConfig::Atomiswave(cfg) => {
                hash.update(cfg.identity_bytes());
                // Only a commercial cartridge has one.
                if let Some(key) = cfg.cart_key {
                    hash.update([key]);
                }
            }
            DriverConfig::Midway(_, wiring) => hash.update([wiring as u8]),
            // The continuation revisions matter at every cut, also where the
            // SH-2 holds no continuation.
            DriverConfig::PsikyoSh2(_) => {
                hash.update(psikyo::Config::cpu_revisions().to_be_bytes());
            }
            DriverConfig::Naomi(cfg) => {
                hash.update(cfg.identity_bytes());
                // Only a cartridge with a 315-5881 has one.
                if let Some(key) = cfg.cart_key {
                    hash.update(key.to_be_bytes());
                }
            }
        }
        hash.update(regions.digest);
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            board,
            dips,
            banks,
            config,
            continuations: match config {
                DriverConfig::Midway(..)
                | DriverConfig::Test
                | DriverConfig::AtariSystem2(..)
                | DriverConfig::Atomiswave(_) => [0; 2],
                DriverConfig::Cps3(_) => [Cps3Config::cpu_revisions(), 0],
                DriverConfig::PsikyoSh2(_) => [psikyo::Config::cpu_revisions(), 0],
                DriverConfig::Cps1(..) | DriverConfig::Cps2(_) | DriverConfig::Model1(..) => {
                    top_core::cpu_identity::continuation_identity()
                }
                DriverConfig::Frogger(_) => [top_core::cpu_identity::z80_continuations(); 2],
                DriverConfig::IremM52(_)
                | DriverConfig::System32(_)
                | DriverConfig::Naomi(_)
                | DriverConfig::Zn1Capcom(_) => [top_core::cpu_identity::z80_continuations(), 0],
            },
            digest: regions.digest,
            length: regions.byte_len(),
            disc: None,
            epoch: driver.epoch,
            fingerprint,
        }
    }

    pub(crate) fn cps3(
        driver: &DriverInfo,
        regions: &LoadedRegions,
        config: Cps3Config,
        disc: Option<&CdMedia>,
    ) -> Self {
        let mut params = Self::new(driver, &[], regions, DriverConfig::Cps3(config));
        params.disc = disc.map(disc_medium);
        let mut hash = Sha256::new();
        hash.update(params.fingerprint);
        hash.update(config.identity().to_be_bytes());
        // IDEN compares the machine fingerprint even at instruction
        // boundaries where the SH-2 has no live continuation key.
        hash.update(params.continuations[0].to_be_bytes());
        if let Some((digest, _)) = params.disc {
            hash.update(digest);
        }
        params.fingerprint.copy_from_slice(&hash.finalize()[..16]);
        params
    }

    pub(crate) fn system32(
        driver: &DriverInfo,
        dips: u8,
        regions: &LoadedRegions,
        config: sys32::Config,
        wiring: sys32::Cabinet,
    ) -> Self {
        let mut params = Self::new(driver, &[dips], regions, DriverConfig::System32(config));
        // The region identity already covers all fitted sockets, including
        // the factory image. Live EEPROM bytes never enter this fingerprint.
        let mut hash = Sha256::new();
        hash.update(params.fingerprint);
        hash.update([wiring as u8]);
        params.fingerprint.copy_from_slice(&hash.finalize()[..16]);
        params
    }

    pub(crate) fn atomiswave(
        driver: &DriverInfo,
        dips: u8,
        regions: &LoadedRegions,
        config: atomiswave::Config,
    ) -> Self {
        Self::new(driver, &[dips], regions, DriverConfig::Atomiswave(config))
    }

    pub(crate) fn naomi(
        driver: &DriverInfo,
        dips: u8,
        regions: &LoadedRegions,
        config: naomi::Config,
    ) -> Self {
        Self::new(driver, &[dips], regions, DriverConfig::Naomi(config))
    }

    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let wiring;
        let controls = match self.config {
            DriverConfig::Test
            | DriverConfig::Frogger(_)
            | DriverConfig::System32(_)
            | DriverConfig::Atomiswave(_)
            | DriverConfig::Naomi(_)
            | DriverConfig::PsikyoSh2(_)
            | DriverConfig::Zn1Capcom(_) => IdentityField {
                name: "dips",
                bytes: &self.banks[..1],
            },
            DriverConfig::Midway(..)
            | DriverConfig::IremM52(_)
            | DriverConfig::AtariSystem2(..) => IdentityField {
                name: "dips",
                bytes: &self.banks[..2],
            },
            DriverConfig::Cps1(..) | DriverConfig::Model1(..) => IdentityField {
                name: "dips",
                bytes: &self.banks,
            },
            DriverConfig::Cps3(_) => IdentityField {
                name: "dips",
                bytes: &[],
            },
            DriverConfig::Cps2(cfg) => {
                wiring = cfg.wiring();
                IdentityField {
                    name: "wiring",
                    bytes: &wiring,
                }
            }
        };
        let regions = Medium {
            hash: self.digest,
            len: self.length,
        };
        let with_disc;
        let without_disc;
        let manifest: &[Medium] = if let Some((hash, len)) = self.disc {
            with_disc = [regions, Medium { hash, len }];
            &with_disc
        } else {
            without_disc = [regions];
            &without_disc
        };
        f(&Identity {
            major: 0,
            release: self.epoch,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: &MACHINE_TAG,
                },
                IdentityField {
                    name: "board",
                    bytes: self.board.key().as_bytes(),
                },
                controls,
            ],
            manifest,
        })
    }
}

/// A disc by what the program can read of it, whatever file it came from.
fn disc_medium(disc: &CdMedia) -> ([u8; 32], u64) {
    let mut hash = Sha256::new();
    hash.update(b"CPS-3 disc");
    hash.update(disc.media_digest());
    hash.update(disc.lead_out().to_be_bytes());
    for track in disc.tracks() {
        hash.update(track.start.to_be_bytes());
        hash.update(track.index_one.to_be_bytes());
        hash.update([u8::from(track.data)]);
    }
    let bytes = u64::from(disc.lead_out()) * FRAME_BYTES;
    (hash.finalize().into(), bytes)
}

#[derive(Clone, Copy, Pod)]
struct Header {
    #[id(1)]
    board: u16,
    #[id(2)]
    tick: u64,
    #[id(3)]
    dips: u8,
}

#[derive(Clone)]
pub struct Scalars {
    header: Header,
    driver: Driver,
}

// Slot and scratch seeds always come from the mounted machine. Keep only the
// active driver in the file, rewind image and hash tree.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)] // Keep the existing inline snapshots.
enum Driver {
    Test(test_board::State),
    Cps1(CpsState),
    Frogger(frogger::State),
    Cps2(Cps2State),
    Cps3(Cps3State),
    System32(sys32::Scalars),
    Model1(model1::Scalars),
    Atomiswave(atomiswave::Scalars),
    Naomi(naomi::Scalars),
    IremM52(irem_m52::State),
    AtariSystem2(atarisy2::State),
    Midway(mid::Scalars, CabinetInput),
    Cps3Disc(Cps3State, DiscScalars),
    PsikyoSh2(psikyo::Scalars),
    Zn1Capcom(zn1_capcom::Scalars),
}

// Keep the variable TMS34010 continuation stack last (ADR-0097). Other drivers
// retain their exact positional encodings. A driver in two parts puts the
// board last, so that the order is the same for all of them. FileMachine
// visits individual chunks below, never the outer enum or inactive drivers.
macro_rules! active {
    ($driver:expr, $value:ident => $op:expr, $board:ident, $held:ident => $pair:expr) => {
        match $driver {
            Driver::Test($value) => $op,
            Driver::Cps1($value) => $op,
            Driver::Frogger($value) => $op,
            Driver::Cps2($value) => $op,
            Driver::Cps3($value) => $op,
            Driver::System32($value) => $op,
            Driver::Model1($value) => $op,
            Driver::Atomiswave($value) => $op,
            Driver::Naomi($value) => $op,
            Driver::IremM52($value) => $op,
            Driver::AtariSystem2($value) => $op,
            Driver::PsikyoSh2($value) => $op,
            Driver::Zn1Capcom($value) => $op,
            Driver::Midway($board, $held) => $pair,
            Driver::Cps3Disc($board, $held) => $pair,
        }
    };
}

macro_rules! describe_snapshots {
    ($describe:ident, $w:ident) => {
        Header::$describe($w);
        test_board::State::$describe($w);
        CpsState::$describe($w);
        frogger::State::$describe($w);
        Cps2State::$describe($w);
        Cps3State::$describe($w);
        sys32::Scalars::$describe($w);
        model1::Scalars::$describe($w);
        atomiswave::Scalars::$describe($w);
        naomi::Scalars::$describe($w);
        irem_m52::State::$describe($w);
        atarisy2::State::$describe($w);
        DiscScalars::$describe($w);
        psikyo::Scalars::$describe($w);
        zn1_capcom::Scalars::$describe($w);
        CabinetInput::$describe($w);
        mid::Scalars::$describe($w);
    };
}

impl ScalarState for Scalars {
    const FIXED_LEN: Option<usize> = None;
    fn write_scalars<W: Put>(&self, w: &mut W) {
        self.header.put(w);
        active!(&self.driver, s => s.put(w), board, held => {
            held.put(w);
            board.write_scalars(w);
        });
    }
    fn read_scalars<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let mut header = self.header;
        header.get(r)?;
        active!(&mut self.driver, s => s.get(r), board, held => {
            let mut input = *held;
            input.get(r)?;
            board.read_scalars(r)?;
            *held = input;
            Ok(())
        })?;
        self.header = header;
        Ok(())
    }
    fn describe_scalars<W: Put>(w: &mut W) {
        describe_snapshots!(describe_scalars, w);
    }
    fn describe_file_scalars<W: Put>(w: &mut W) {
        describe_snapshots!(describe_file_scalars, w);
    }
    fn file_len(&self) -> usize {
        Header::FILE_LEN
            + active!(&self.driver, s => s.file_len(), board, held => board.file_len() + held.file_len())
    }
    fn write_file_scalars<W: Put>(&self, w: &mut W) {
        self.header.put_file(w);
        active!(&self.driver, s => s.put_file(w), board, held => {
            held.put_file(w);
            board.write_file_scalars(w);
        });
    }
    fn read_file_scalars<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let mut header = self.header;
        header.get_file(r)?;
        active!(&mut self.driver, s => s.get_file(r), board, held => {
            let mut input = *held;
            input.get_file(r)?;
            board.read_file_scalars(r)?;
            *held = input;
            Ok(())
        })?;
        self.header = header;
        Ok(())
    }
    fn heap_bytes(&self) -> usize {
        match &self.driver {
            Driver::Midway(s, _) => s.heap_bytes(),
            _ => 0,
        }
    }
}

const MIDWAY_INPUT: [u8; 4] = *b"AMIO";
const INPUT_PATH: [u8; 4] = [8, 0, 0, 0];
const ATARI_INPUT: [u8; 4] = *b"A2IO";
/// After the instances of the board.
const ATARI_INPUT_PATH: [u8; 4] = [11, 0, 0, 0];

fn upgrade_atari_input(prior: Prior<'_>, held: &mut atarisy2::Held) -> Result<(), file::Error> {
    let mut old = atarisy2::HeldV1 {
        input: held.input,
        axes: held.axes,
    };
    prior.decode(
        &Schema {
            tag: ATARI_INPUT,
            version: 1,
            previous: None,
        },
        &mut old,
    )?;
    *held = old.upgrade();
    Ok(())
}

fn describe<T: Pod>(w: &mut impl Put, path: u8, tag: [u8; 4]) {
    w.put(&[path, 0, 0, 0]);
    w.put(&tag);
    1_u16.put(w);
    T::describe(w);
}

impl Parameters {
    pub(crate) fn identity(&self) -> MachineIdentity<'_> {
        let p = self;
        MachineIdentity {
            fingerprint: p.fingerprint,
            behaviour_epoch: p.epoch,
            tables: ArcadeMachine::resource_table().fingerprint(),
            continuations: match p.config {
                DriverConfig::Midway(..)
                | DriverConfig::Test
                | DriverConfig::AtariSystem2(..)
                | DriverConfig::Atomiswave(_) => &[],
                DriverConfig::Cps3(_)
                | DriverConfig::System32(_)
                | DriverConfig::Naomi(_)
                | DriverConfig::IremM52(_)
                | DriverConfig::PsikyoSh2(_)
                | DriverConfig::Zn1Capcom(_) => &p.continuations[..1],
                DriverConfig::Cps1(..)
                | DriverConfig::Cps2(_)
                | DriverConfig::Frogger(_)
                | DriverConfig::Model1(..) => &p.continuations,
            },
            host_event_capacity: 0,
        }
    }
}
impl ArcadeMachine {
    #[must_use]
    pub fn identity(&self) -> MachineIdentity<'_> {
        self.params().identity()
    }
    pub(crate) fn scalars(&self) -> Scalars {
        Scalars {
            header: Header {
                board: self.params().board as u16,
                tick: self.now().edge,
                dips: self.params().dips,
            },
            driver: match self {
                Self::TestBoard(b) => Driver::Test(b.state),
                Self::Cps1(b) => Driver::Cps1(b.board.scalars()),
                Self::Cps2(b) => Driver::Cps2(b.board.scalars()),
                Self::Cps3(b) => match b.board.disc_scalars() {
                    Some(disc) => Driver::Cps3Disc(b.board.scalars(), disc),
                    None => Driver::Cps3(b.board.scalars()),
                },
                Self::System32(b) => Driver::System32(b.board.scalars()),
                Self::Model1(b) => Driver::Model1(b.board.scalars()),
                Self::Atomiswave(b) => Driver::Atomiswave(b.scalars()),
                Self::Naomi(b) => Driver::Naomi(b.scalars()),
                Self::PsikyoSh2(b) => Driver::PsikyoSh2(b.board.scalars()),
                Self::Zn1Capcom(b) => Driver::Zn1Capcom(b.scalars()),
                Self::MidwayYUnit(b) => Driver::Midway(b.board.scalars(), b.held),
                Self::MidwayTUnit(b) => Driver::Midway(b.board.scalars(), b.held),
                Self::MidwayWolfUnit(b) => Driver::Midway(b.board.scalars(), b.held),
                Self::AtariSystem2(b) => Driver::AtariSystem2(atarisy2::State {
                    held: b.held,
                    board: b.board.scalars(),
                }),
                Self::Frogger(b) => Driver::Frogger(frogger::State {
                    input: b.input,
                    board: b.board.scalars(),
                }),
                Self::IremM52(b) => Driver::IremM52(irem_m52::State {
                    input: b.input,
                    board: b.board.scalars(),
                }),
            },
        }
    }
}

impl Stateful for ArcadeMachine {
    type Scalars = Scalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = *b"ARC0";
    const VERSION: u16 = 1;
    fn config(&self) -> &Parameters {
        self.params()
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }
    fn load_scalars(&mut self, s: &Scalars) {
        match (self, &s.driver) {
            (Self::TestBoard(b), Driver::Test(state)) => {
                b.now = s.header.tick;
                b.state = *state;
            }
            (Self::Cps1(b), Driver::Cps1(state)) => b.board.load_scalars(state),
            (Self::Cps2(b), Driver::Cps2(state)) => b.board.load_scalars(state),
            (Self::Cps3(b), Driver::Cps3(state)) => b.board.load_scalars(state),
            (Self::Cps3(b), Driver::Cps3Disc(state, disc)) => {
                b.board.load_scalars(state);
                b.board.load_disc(disc).expect("validated disc drive");
            }
            (Self::System32(b), Driver::System32(state)) => b.board.load_scalars(state),
            (Self::Model1(b), Driver::Model1(state)) => b.board.load_scalars(state),
            (Self::Atomiswave(b), Driver::Atomiswave(state)) => b.load_scalars(state),
            (Self::Naomi(b), Driver::Naomi(state)) => b.load_scalars(state),
            (Self::PsikyoSh2(b), Driver::PsikyoSh2(state)) => b.board.load_scalars(state),
            (Self::Zn1Capcom(b), Driver::Zn1Capcom(state)) => {
                b.load_scalars(state, s.header.tick);
            }
            (Self::MidwayYUnit(b), Driver::Midway(state, held)) => {
                b.board.load_scalars(state);
                b.held = *held;
                b.refresh();
            }
            (Self::MidwayTUnit(b), Driver::Midway(state, held)) => {
                b.board.load_scalars(state);
                b.held = *held;
                b.refresh();
            }
            (Self::MidwayWolfUnit(b), Driver::Midway(state, held)) => {
                b.board.load_scalars(state);
                b.held = *held;
                b.refresh();
            }
            (Self::AtariSystem2(b), Driver::AtariSystem2(state)) => {
                b.board.load_scalars(&state.board);
                b.held = state.held;
            }
            (Self::Frogger(b), Driver::Frogger(state)) => {
                b.input = state.input;
                b.board.load_scalars(&state.board);
            }
            (Self::IremM52(b), Driver::IremM52(state)) => {
                b.input = state.input;
                b.board.load_scalars(&state.board);
            }
            _ => unreachable!("validated board"),
        }
    }
    fn validate(s: &Scalars, p: &Parameters) -> Result<(), StateError> {
        if s.header.board != p.board as u16 || s.header.dips != p.dips {
            return Err(StateError::InvalidScalar);
        }
        match (&s.driver, &p.config) {
            (Driver::Test(t), DriverConfig::Test) if t.valid() => Ok(()),
            (Driver::Cps1(c), DriverConfig::Cps1(cfg, _)) => {
                Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Cps2(c), DriverConfig::Cps2(cfg)) => {
                Cps2Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Cps3(c), DriverConfig::Cps3(cfg)) if p.disc.is_none() => {
                Cps3Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Cps3Disc(c, disc), DriverConfig::Cps3(cfg)) if p.disc.is_some() => {
                disc.validate()?;
                Cps3Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::System32(c), DriverConfig::System32(cfg)) => {
                sys32::Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Model1(c), DriverConfig::Model1(cfg, _)) => {
                model1::Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Atomiswave(c), DriverConfig::Atomiswave(cfg)) => {
                c.validate_cut(cfg, Time::arcade(s.header.tick))
            }
            (Driver::Naomi(c), DriverConfig::Naomi(cfg)) => {
                c.validate_cut(cfg, Time::arcade(s.header.tick))
            }
            (Driver::PsikyoSh2(c), DriverConfig::PsikyoSh2(cfg)) => {
                psikyo::Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Zn1Capcom(c), DriverConfig::Zn1Capcom(cfg)) => {
                c.validate_cut(cfg, Time::arcade(s.header.tick))
            }
            (Driver::Midway(scalars, held), DriverConfig::Midway(cfg, wiring)) => {
                let expected = wiring.pins(*held, u16::from_le_bytes([p.banks[0], p.banks[1]]));
                let pins = scalars.inputs();
                if !held.valid() || pins.ports != expected.ports || pins.dips != expected.dips {
                    return Err(StateError::InvalidScalar);
                }
                let cut = Time::arcade(s.header.tick);
                match p.board {
                    BoardId::MidwayYUnit => mid::YUnitBoard::validate_cut(scalars, cfg, cut),
                    BoardId::MidwayTUnit => mid::TUnitBoard::validate_cut(scalars, cfg, cut),
                    BoardId::MidwayWolfUnit => mid::WolfUnitBoard::validate_cut(scalars, cfg, cut),
                    _ => Err(StateError::Identity),
                }
            }
            (Driver::AtariSystem2(state), DriverConfig::AtariSystem2(cfg, panel))
                if state.held.input.valid() && state.board.inputs() == state.held.pins(*panel) =>
            {
                sys2::Board::validate_cut(&state.board, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Frogger(state), DriverConfig::Frogger(cfg))
                if state.input.valid() && state.board.holds(frogger::contacts(state.input)) =>
            {
                FroggerBoard::validate_cut(&state.board, cfg, Time::arcade(s.header.tick))
            }
            (Driver::IremM52(state), DriverConfig::IremM52(cfg))
                if state.input.valid()
                    && state
                        .board
                        .holds(irem_m52::contacts(cfg.fitted()?, state.input)) =>
            {
                IremM52Board::validate_cut(&state.board, cfg, Time::arcade(s.header.tick))
            }
            _ => Err(StateError::InvalidScalar),
        }
    }
    fn validate_cut(s: &Scalars, p: &Parameters, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(s.header.tick) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, p)
    }
    fn validate_attachments(&self, s: &Scalars) -> Result<(), StateError> {
        match (self, &s.driver) {
            (Self::TestBoard(_), Driver::Test(_))
            | (Self::Atomiswave(_), Driver::Atomiswave(_))
            | (Self::Naomi(_), Driver::Naomi(_))
            | (Self::Zn1Capcom(_), Driver::Zn1Capcom(_)) => Ok(()),
            (Self::Cps1(b), Driver::Cps1(c)) => b.board.validate_attachments(c),
            (Self::Cps2(b), Driver::Cps2(c)) => b.board.validate_attachments(c),
            (Self::Cps3(b), Driver::Cps3(c) | Driver::Cps3Disc(c, _)) => {
                b.board.validate_attachments(c)
            }
            (Self::Frogger(b), Driver::Frogger(s)) => b.board.validate_attachments(&s.board),
            (Self::IremM52(b), Driver::IremM52(s)) => b.board.validate_attachments(&s.board),
            (Self::System32(b), Driver::System32(s)) => b.board.validate_attachments(s),
            (Self::AtariSystem2(b), Driver::AtariSystem2(s)) => {
                b.board.validate_attachments(&s.board)
            }
            (Self::Model1(b), Driver::Model1(s)) => b.board.validate_attachments(s),
            (Self::PsikyoSh2(b), Driver::PsikyoSh2(s)) => b.board.validate_attachments(s),
            (Self::MidwayYUnit(b), Driver::Midway(s, _)) => b.board.validate_attachments(s),
            (Self::MidwayTUnit(b), Driver::Midway(s, _)) => b.board.validate_attachments(s),
            (Self::MidwayWolfUnit(b), Driver::Midway(s, _)) => b.board.validate_attachments(s),
            _ => Err(StateError::Identity),
        }
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        match self {
            Self::TestBoard(_) => {}
            Self::Cps1(b) => b.board.blocks(f),
            Self::Frogger(b) => b.board.blocks(f),
            Self::IremM52(b) => b.board.blocks(f),
            Self::Cps2(b) => b.board.blocks(f),
            Self::Cps3(b) => b.board.blocks(f),
            Self::System32(b) => b.board.blocks(f),
            Self::Model1(b) => b.board.blocks(f),
            Self::Atomiswave(b) => b.blocks(f),
            Self::Naomi(b) => b.blocks(f),
            Self::MidwayYUnit(b) => b.board.blocks(f),
            Self::MidwayTUnit(b) => b.board.blocks(f),
            Self::MidwayWolfUnit(b) => b.board.blocks(f),
            Self::AtariSystem2(b) => b.board.blocks(f),
            Self::PsikyoSh2(b) => b.board.blocks(f),
            Self::Zn1Capcom(b) => b.blocks(f),
        }
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        match self {
            Self::TestBoard(_) => {}
            Self::Cps1(b) => b.board.blocks_mut(f),
            Self::Frogger(b) => b.board.blocks_mut(f),
            Self::IremM52(b) => b.board.blocks_mut(f),
            Self::Cps2(b) => b.board.blocks_mut(f),
            Self::Cps3(b) => b.board.blocks_mut(f),
            Self::System32(b) => b.board.blocks_mut(f),
            Self::Model1(b) => b.board.blocks_mut(f),
            Self::Atomiswave(b) => b.blocks_mut(f),
            Self::Naomi(b) => b.blocks_mut(f),
            Self::MidwayYUnit(b) => b.board.blocks_mut(f),
            Self::MidwayTUnit(b) => b.board.blocks_mut(f),
            Self::MidwayWolfUnit(b) => b.board.blocks_mut(f),
            Self::AtariSystem2(b) => b.board.blocks_mut(f),
            Self::PsikyoSh2(b) => b.board.blocks_mut(f),
            Self::Zn1Capcom(b) => b.blocks_mut(f),
        }
    }
    // This static hook describes the original test board only. The positional
    // codec selects the active driver's layout in describe_positional below.
    fn describe_instances<W: Put>(w: &mut W) {
        describe::<Header>(w, 0, Self::CHUNK);
        describe::<test_board::State>(w, 1, *b"ARCT");
    }
    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        1_u16.put(w);
        match self {
            Self::TestBoard(_) => Self::describe_instances(w),
            Self::Cps1(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<CpsState>(w, 1, Board::CHUNK);
            }
            Self::Frogger(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<frogger::State>(w, 1, FroggerBoard::CHUNK);
            }
            Self::IremM52(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<irem_m52::State>(w, 1, IremM52Board::CHUNK);
            }
            Self::AtariSystem2(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<atarisy2::State>(w, 1, sys2::Board::CHUNK);
            }
            Self::Cps2(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<Cps2State>(w, 1, Cps2Board::CHUNK);
            }
            Self::Cps3(b) => {
                describe::<Header>(w, 0, Self::CHUNK);
                if b.board.disc_scalars().is_some() {
                    DiscScalars::describe_instances(w);
                }
                Cps3Board::describe_instances(w);
            }
            Self::PsikyoSh2(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                psikyo::Board::describe_instances(w);
            }
            Self::Zn1Capcom(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                zn1_capcom::Scalars::describe_instances(w);
            }
            Self::System32(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                top_state::describe_instance::<sys32::Board, _>([1, 0, 0, 0], w);
            }
            Self::Model1(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                top_state::describe_instance::<model1::Board, _>([1, 0, 0, 0], w);
            }
            Self::Atomiswave(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                atomiswave::Scalars::describe_instances(w);
            }
            Self::Naomi(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                naomi::Scalars::describe_instances(w);
            }
            Self::MidwayYUnit(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<CabinetInput>(w, INPUT_PATH[0], MIDWAY_INPUT);
                top_state::describe_instance::<mid::YUnitBoard, _>([1, 0, 0, 0], w);
            }
            Self::MidwayTUnit(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<CabinetInput>(w, INPUT_PATH[0], MIDWAY_INPUT);
                top_state::describe_instance::<mid::TUnitBoard, _>([1, 0, 0, 0], w);
            }
            Self::MidwayWolfUnit(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<CabinetInput>(w, INPUT_PATH[0], MIDWAY_INPUT);
                top_state::describe_instance::<mid::WolfUnitBoard, _>([1, 0, 0, 0], w);
            }
        }
    }
    fn positional_scalar_len(&self) -> usize {
        Header::WIRE_LEN
            + match self {
                Self::TestBoard(_) => test_board::State::WIRE_LEN,
                Self::Cps1(_) => CpsState::WIRE_LEN,
                Self::Frogger(_) => frogger::State::WIRE_LEN,
                Self::IremM52(_) => irem_m52::State::WIRE_LEN,
                Self::AtariSystem2(_) => atarisy2::State::WIRE_LEN,
                Self::Cps2(_) => Cps2State::WIRE_LEN,
                Self::Cps3(b) => {
                    Cps3State::WIRE_LEN
                        + b.board.disc_scalars().map_or(0, |_| DiscScalars::WIRE_LEN)
                }
                Self::System32(_) => sys32::Scalars::WIRE_LEN,
                Self::Model1(_) => model1::Scalars::WIRE_LEN,
                Self::Atomiswave(_) => atomiswave::Scalars::WIRE_LEN,
                Self::Naomi(_) => naomi::Scalars::WIRE_LEN,
                Self::PsikyoSh2(_) => psikyo::Scalars::WIRE_LEN,
                Self::Zn1Capcom(_) => zn1_capcom::Scalars::WIRE_LEN,
                Self::MidwayYUnit(b) => b.board.positional_scalar_len() + CabinetInput::WIRE_LEN,
                Self::MidwayTUnit(b) => b.board.positional_scalar_len() + CabinetInput::WIRE_LEN,
                Self::MidwayWolfUnit(b) => b.board.positional_scalar_len() + CabinetInput::WIRE_LEN,
            }
    }
    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        f(
            [0; 4],
            Self::CHUNK,
            top_state::scalar_hash([0; 4], Self::CHUNK, &s.header),
        );
        match &s.driver {
            Driver::Test(t) => {
                let path = [1, 0, 0, 0];
                f(path, *b"ARCT", top_state::scalar_hash(path, *b"ARCT", t));
            }
            Driver::Cps1(c) => c.hashes(Board::CHUNK, f),
            Driver::Cps2(c) => c.hashes(f),
            Driver::Cps3(c) => Cps3Board::scalar_instances(c, f),
            Driver::Cps3Disc(c, disc) => {
                Cps3Board::scalar_instances(c, &mut f);
                disc.hashes(f);
            }
            Driver::System32(c) => c.hashes(f),
            Driver::Model1(c) => c.hashes(f),
            Driver::Atomiswave(c) => c.hashes(f),
            Driver::Naomi(c) => c.hashes(f),
            Driver::PsikyoSh2(c) => psikyo::Board::scalar_instances(c, f),
            Driver::Zn1Capcom(c) => c.hashes(f),
            Driver::Midway(c, held) => {
                c.hashes(&mut f);
                f(
                    INPUT_PATH,
                    MIDWAY_INPUT,
                    top_state::scalar_hash(INPUT_PATH, MIDWAY_INPUT, held),
                );
            }
            Driver::AtariSystem2(state) => {
                state.board.hashes(&mut f);
                f(
                    ATARI_INPUT_PATH,
                    ATARI_INPUT,
                    top_state::scalar_hash(ATARI_INPUT_PATH, ATARI_INPUT, &state.held),
                );
            }
            Driver::Frogger(state) => {
                let path = [1, 0, 0, 0];
                let tag = FroggerBoard::CHUNK;
                f(path, tag, top_state::scalar_hash(path, tag, &state.file()));
                state.board.cpu_hashes(f);
            }
            Driver::IremM52(state) => {
                let path = [1, 0, 0, 0];
                let tag = IremM52Board::CHUNK;
                f(path, tag, top_state::scalar_hash(path, tag, &state.file()));
                state.board.cpu_hashes(f);
            }
        }
    }
}

#[derive(Clone, Copy, Pod)]
struct FroggerFile {
    #[id(1)]
    input: crate::CabinetInput,
    #[id(2)]
    board: top_arcade_frogger::Latches,
}

impl frogger::State {
    fn file(&self) -> FroggerFile {
        FroggerFile {
            input: self.input,
            board: self.board.latches(),
        }
    }
}

#[derive(Clone, Copy, Pod)]
struct IremM52File {
    #[id(1)]
    input: crate::CabinetInput,
    #[id(2)]
    board: top_arcade_irem_m52::Latches,
}

impl irem_m52::State {
    fn file(&self) -> IremM52File {
        IremM52File {
            input: self.input,
            board: self.board.latches(),
        }
    }
}

impl FileMachine for ArcadeMachine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), file::Error> {
        v.instance(
            [0; 4],
            &Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            },
            &mut s.header,
        )?;
        match &mut s.driver {
            Driver::Test(t) => v.instance(
                [1, 0, 0, 0],
                &Schema {
                    tag: *b"ARCT",
                    version: 1,
                    previous: None,
                },
                t,
            ),
            Driver::Cps1(c) => c.visit_file(Board::CHUNK, v),
            Driver::Cps2(c) => c.visit_file(v),
            Driver::Cps3(c) => Cps3Board::visit(c, v),
            Driver::Cps3Disc(c, disc) => {
                Cps3Board::visit(c, v)?;
                disc.visit_file(v)
            }
            Driver::System32(c) => c.visit_file(v),
            Driver::Model1(c) => c.visit_file(v),
            Driver::Atomiswave(c) => c.visit_file(v),
            Driver::Naomi(c) => c.visit_file(v),
            Driver::PsikyoSh2(c) => psikyo::Board::visit(c, v),
            Driver::Zn1Capcom(c) => c.visit_file(v),
            Driver::Midway(c, held) => {
                c.visit_file(v)?;
                v.instance(
                    INPUT_PATH,
                    &Schema {
                        tag: MIDWAY_INPUT,
                        version: 1,
                        previous: None,
                    },
                    held,
                )
            }
            Driver::AtariSystem2(state) => {
                state.board.visit_file(v)?;
                v.instance(
                    ATARI_INPUT_PATH,
                    &Schema {
                        tag: ATARI_INPUT,
                        version: 2,
                        previous: Some(upgrade_atari_input),
                    },
                    &mut state.held,
                )
            }
            Driver::Frogger(state) => {
                let mut file = state.file();
                v.instance(
                    [1, 0, 0, 0],
                    &Schema {
                        tag: FroggerBoard::CHUNK,
                        version: FroggerBoard::VERSION,
                        previous: None,
                    },
                    &mut file,
                )?;
                state.input = file.input;
                state.board.set_latches(file.board);
                state.board.visit_cpus(v)
            }
            Driver::IremM52(state) => {
                let mut file = state.file();
                v.instance(
                    [1, 0, 0, 0],
                    &Schema {
                        tag: IremM52Board::CHUNK,
                        version: IremM52Board::VERSION,
                        previous: None,
                    },
                    &mut file,
                )?;
                state.input = file.input;
                state.board.set_latches(file.board);
                state.board.visit_cpus(v)
            }
        }
    }
}
#[test]
fn arcade_layouts_are_locked() {
    file::assert_locked_layout(MIDWAY_INPUT, 1, file::layout::<CabinetInput>());
    file::assert_locked_layout(ATARI_INPUT, 1, file::layout::<atarisy2::HeldV1>());
    file::assert_locked_layout(ATARI_INPUT, 2, file::layout::<atarisy2::Held>());
    file::assert_locked_layout(*b"ARC0", 1, file::layout::<Header>());
    file::assert_locked_layout(*b"ARCT", 1, file::layout::<test_board::State>());
    file::assert_locked_layout(
        Board::CHUNK,
        1,
        file::layout::<top_arcade_cps1::Registers>(),
    );
    file::assert_locked_layout(
        FroggerBoard::CHUNK,
        FroggerBoard::VERSION,
        file::layout::<FroggerFile>(),
    );
    file::assert_locked_layout(
        sys32::Board::CHUNK,
        sys32::Board::VERSION,
        file::layout::<sys32::Registers>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_BOARD,
        1,
        file::layout::<atomiswave::BoardScalars>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_SH4,
        1,
        file::layout::<top_sh7750::Sh7750>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_HOLLY,
        1,
        file::layout::<atomiswave::HollyScalars>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_AUDIO,
        1,
        file::layout::<atomiswave::AudioScalars>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_ARM,
        1,
        file::layout::<top_arm::armv3::Arm60State>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_CART,
        1,
        file::layout::<top_arcade_atomiswave::cart::CartridgeState>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_FLASH,
        1,
        file::layout::<top_arcade_atomiswave::memory::BootFlashState>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_MAPLE,
        1,
        file::layout::<atomiswave::MapleBridgeState>(),
    );
    file::assert_locked_layout(
        atomiswave::CHUNK_RESAMPLER,
        1,
        file::layout::<top_audio::CdResampler>(),
    );
}

#[test]
fn naomi_layouts_are_locked() {
    file::assert_locked_layout(naomi::CHUNK_BOARD, 2, file::layout::<naomi::BoardScalars>());
    file::assert_locked_layout(naomi::CHUNK_SH4, 1, file::layout::<top_sh7750::Sh7750>());
    file::assert_locked_layout(naomi::CHUNK_HOLLY, 1, file::layout::<naomi::HollyScalars>());
    file::assert_locked_layout(naomi::CHUNK_AUDIO, 1, file::layout::<naomi::AudioScalars>());
    file::assert_locked_layout(
        naomi::CHUNK_ARM,
        1,
        file::layout::<top_arm::armv3::Arm60State>(),
    );
    file::assert_locked_layout(
        naomi::CHUNK_RESAMPLER,
        1,
        file::layout::<top_audio::CdResampler>(),
    );
    file::assert_locked_layout(
        naomi::CHUNK_CART,
        1,
        file::layout::<top_arcade_naomi::cart::CartridgeState>(),
    );
    file::assert_locked_layout(
        naomi::CHUNK_CART_SERIAL,
        1,
        file::layout::<top_x76f100::State>(),
    );
    file::assert_locked_layout(
        naomi::CHUNK_CART_CIPHER,
        1,
        file::layout::<top_sega_315_5881::State>(),
    );
    file::assert_locked_layout(
        naomi::CHUNK_EEPROMS,
        2,
        file::layout::<top_arcade_naomi::io::BoardEepromState>(),
    );
    file::assert_locked_layout(naomi::CHUNK_MIE, 3, file::layout::<naomi::MieScalars>());
}

#[test]
fn frogger_rejects_mismatched_cabinet_and_tick_before_restore() {
    use crate::{Arcade, CabinetSwitches, REGISTRY, assemble_regions};
    use core::num::NonZeroU64;

    let [main, sound] = frogger::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(frogger::DIAGNOSTIC.set).unwrap(),
        &[("main", main.as_slice()), ("sound", sound.as_slice())][..],
    )
    .unwrap();
    let system =
        Arcade::from_game(&frogger::DIAGNOSTIC, &regions, &[0], None, NonZeroU64::MIN).unwrap();
    let machine = system.machine();
    let mut image = machine.scalars();
    let validate = |s: &Scalars| ArcadeMachine::validate(s, machine.config());
    assert_eq!(validate(&image), Ok(()));
    image.header.tick += 1;
    assert_eq!(validate(&image), Err(StateError::InvalidScalar));
    image.header.tick = 0;
    let Driver::Frogger(state) = &mut image.driver else {
        panic!("wrong driver");
    };
    state.input.switches.bits = CabinetSwitches::COIN1;
    assert_eq!(validate(&image), Err(StateError::InvalidScalar));
    image.driver = Driver::Test(test_board::State::new([0; test_board::NVRAM_LEN]));
    assert_eq!(validate(&image), Err(StateError::InvalidScalar));
}

#[test]
fn irem_m52_layout_is_locked() {
    file::assert_locked_layout(
        IremM52Board::CHUNK,
        IremM52Board::VERSION,
        file::layout::<IremM52File>(),
    );
}

#[test]
fn irem_m52_rejects_a_mismatched_cabinet_before_restore() {
    use crate::{Arcade, CabinetSwitches, REGISTRY, assemble_regions};
    use core::num::NonZeroU64;

    let [main, sound, vector, colour] = irem_m52::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(irem_m52::DIAGNOSTIC.set).unwrap(),
        &[
            ("main", main.as_slice()),
            ("sound", sound.as_slice()),
            ("vector", vector.as_slice()),
            ("colour", colour.as_slice()),
        ][..],
    )
    .unwrap();
    let system = Arcade::from_game(
        &irem_m52::DIAGNOSTIC,
        &regions,
        &[0xfe, 0xfd],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    let machine = system.machine();
    let mut image = machine.scalars();
    let validate = |s: &Scalars| ArcadeMachine::validate(s, machine.config());
    assert_eq!(validate(&image), Ok(()));
    image.header.tick += 1;
    assert_eq!(validate(&image), Err(StateError::InvalidScalar));
    image.header.tick = 0;
    let Driver::IremM52(state) = &mut image.driver else {
        panic!("wrong driver");
    };
    state.input.switches.bits = CabinetSwitches::COIN1;
    assert_eq!(validate(&image), Err(StateError::InvalidScalar));
}

#[test]
fn atari_system_2_rejects_controls_that_the_board_does_not_hold() {
    use crate::{Arcade, REGISTRY, assemble_regions, atarisy2};
    use core::num::NonZeroU64;

    let programs = atarisy2::diagnostic_programs();
    let [a, b, c, d] = programs.each_ref().map(alloc::vec::Vec::as_slice);
    let regions = assemble_regions(
        &REGISTRY.resolve(atarisy2::DIAGNOSTIC.set).unwrap(),
        &[("boot", a), ("main", b), ("sound", c), ("vectors", d)][..],
    )
    .unwrap();
    let game = &atarisy2::DIAGNOSTIC;
    let system = Arcade::from_game(game, &regions, &[0, 0xc0], None, NonZeroU64::MIN).unwrap();
    let machine = system.machine();
    let mut image = machine.scalars();
    let validate = |s: &Scalars| ArcadeMachine::validate(s, machine.config());
    assert_eq!(validate(&image), Ok(()));
    image.header.tick += 1;
    assert_eq!(validate(&image), Err(StateError::InvalidScalar));
    image.header.tick = 0;
    let Driver::AtariSystem2(state) = &mut image.driver else {
        panic!("wrong driver");
    };
    state.held.axes[0] ^= 1;
    assert_eq!(validate(&image), Err(StateError::InvalidScalar));
}

#[test]
fn atari_system_2_first_control_file_holds_the_wheels_still() {
    let old = atarisy2::HeldV1 {
        input: CabinetInput::IDLE,
        axes: [0x10, 0xf0, 0xff, 0xff],
    };
    let pins = old.upgrade().pins(atarisy2::Panel::Paperboy);
    let expected = sys2::Inputs {
        analog: old.axes,
        ..sys2::Inputs::RELEASED
    };
    assert_eq!(pins, expected);
    assert_eq!(old.upgrade().wheels, [atarisy2::WHEEL_REST; 4]);
}
