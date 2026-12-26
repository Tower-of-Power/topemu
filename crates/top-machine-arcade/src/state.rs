// SPDX-License-Identifier: MPL-2.0
//! ADR-0075 §2. ARC0 retains its original bank and tick. The active
//! driver owns its additional banks, state and chip continuations.

use crate::{ArcadeMachine, BoardId, DriverInfo, LoadedRegions, MACHINE_TAG, test_board};
use sha2::{Digest, Sha256};
use top_arcade_cps1::{Board, Config, Scalars as CpsState};
use top_arcade_cps2::{Board as Cps2Board, Scalars as Cps2State};
use top_state::Get;
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::Time;

#[derive(Clone, Copy)]
pub(crate) enum BoardConfig {
    Test,
    Cps1(Config, u8),
    Cps2(top_arcade_cps2::Config),
}

#[derive(Clone, Copy)]
pub struct Parameters {
    board: BoardId,
    pub(crate) dips: u8,
    banks: [u8; 3],
    config: BoardConfig,
    continuations: [u64; 2],
    digest: [u8; 32],
    length: u64,
    epoch: u32,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(
        driver: &DriverInfo,
        switches: &[u8],
        regions: &LoadedRegions,
        config: BoardConfig,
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
            BoardConfig::Test => {}
            BoardConfig::Cps1(_, profile) => hash.update([profile]),
            BoardConfig::Cps2(cfg) => hash.update(cfg.wiring()),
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
                BoardConfig::Test => [0; 2],
                BoardConfig::Cps1(..) | BoardConfig::Cps2(_) => {
                    top_core::cpu_identity::continuation_identity()
                }
            },
            digest: regions.digest,
            length: regions.byte_len(),
            epoch: driver.epoch,
            fingerprint,
        }
    }

    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let wiring;
        let controls = match self.config {
            BoardConfig::Test => IdentityField {
                name: "dips",
                bytes: &self.banks[..1],
            },
            BoardConfig::Cps1(..) => IdentityField {
                name: "dips",
                bytes: &self.banks,
            },
            BoardConfig::Cps2(cfg) => {
                wiring = cfg.wiring();
                IdentityField {
                    name: "wiring",
                    bytes: &wiring,
                }
            }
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
            manifest: &[Medium {
                hash: self.digest,
                len: self.length,
            }],
        })
    }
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

#[derive(Clone, Copy)]
pub struct Scalars {
    header: Header,
    driver: Driver,
}

// Slot and scratch seeds always come from the mounted machine. Keep only the
// active driver in the file, rewind image and hash tree.
#[derive(Clone, Copy)]
#[allow(clippy::large_enum_variant)] // Slot scalars must be Copy.
enum Driver {
    Test(test_board::State),
    Cps1(CpsState),
    Cps2(Cps2State),
}

impl Scalars {
    fn put_active<W: Put>(&self, w: &mut W) {
        self.header.put(w);
        match &self.driver {
            Driver::Test(s) => s.put(w),
            Driver::Cps1(s) => s.put(w),
            Driver::Cps2(s) => s.put(w),
        }
    }
    fn get_active<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.header.get(r)?;
        match &mut self.driver {
            Driver::Test(s) => s.get(r),
            Driver::Cps1(s) => s.get(r),
            Driver::Cps2(s) => s.get(r),
        }
    }
    fn len(&self) -> usize {
        Header::WIRE_LEN
            + match self.driver {
                Driver::Test(_) => test_board::State::WIRE_LEN,
                Driver::Cps1(_) => CpsState::WIRE_LEN,
                Driver::Cps2(_) => Cps2State::WIRE_LEN,
            }
    }
}

// Pod also requires a fixed-width form. Pad only this form, never the
// configuration-specific positional codec or a stable file.
impl Pod for Scalars {
    const WIRE_LEN: usize = Header::WIRE_LEN
        + if CpsState::WIRE_LEN > Cps2State::WIRE_LEN {
            CpsState::WIRE_LEN
        } else {
            Cps2State::WIRE_LEN
        };
    fn put<W: Put>(&self, w: &mut W) {
        self.put_active(w);
        for _ in self.len()..Self::WIRE_LEN {
            w.put(&[0]);
        }
    }
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.get_active(r)?;
        for _ in self.len()..Self::WIRE_LEN {
            if r.get()? != [0] {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
    fn describe<W: Put>(w: &mut W) {
        Header::describe(w);
        test_board::State::describe(w);
        CpsState::describe(w);
        Cps2State::describe(w);
    }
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
                BoardConfig::Test => &[],
                BoardConfig::Cps1(..) | BoardConfig::Cps2(_) => &p.continuations,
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
            _ => unreachable!("validated board"),
        }
    }
    fn validate(s: &Scalars, p: &Parameters) -> Result<(), StateError> {
        if s.header.board != p.board as u16 || s.header.dips != p.dips {
            return Err(StateError::InvalidScalar);
        }
        match (&s.driver, &p.config) {
            (Driver::Test(t), BoardConfig::Test) if t.valid() => Ok(()),
            (Driver::Cps1(c), BoardConfig::Cps1(cfg, _)) => {
                Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
            }
            (Driver::Cps2(c), BoardConfig::Cps2(cfg)) => {
                Cps2Board::validate_cut(c, cfg, Time::arcade(s.header.tick))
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
    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        match self {
            Self::TestBoard(_) => {}
            Self::Cps1(b) => b.board.blocks(f),
            Self::Cps2(b) => b.board.blocks(f),
        }
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        match self {
            Self::TestBoard(_) => {}
            Self::Cps1(b) => b.board.blocks_mut(f),
            Self::Cps2(b) => b.board.blocks_mut(f),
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
            Self::Cps2(_) => {
                describe::<Header>(w, 0, Self::CHUNK);
                describe::<Cps2State>(w, 1, Cps2Board::CHUNK);
            }
        }
    }
    fn positional_scalar_len(&self) -> usize {
        Header::WIRE_LEN
            + match self {
                Self::TestBoard(_) => test_board::State::WIRE_LEN,
                Self::Cps1(_) => CpsState::WIRE_LEN,
                Self::Cps2(_) => Cps2State::WIRE_LEN,
            }
    }
    fn put_positional<W: Put>(&self, s: &Scalars, w: &mut W) {
        s.put_active(w);
    }
    fn get_positional<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        s.get_active(r)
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
        }
    }
}
#[test]
fn arcade_layouts_are_locked() {
    file::assert_locked_layout(*b"ARC0", 1, file::layout::<Header>());
    file::assert_locked_layout(*b"ARCT", 1, file::layout::<test_board::State>());
    file::assert_locked_layout(
        Board::CHUNK,
        1,
        file::layout::<top_arcade_cps1::Registers>(),
    );
}
