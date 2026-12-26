// SPDX-License-Identifier: MPL-2.0
//! ADR-0075 §2. The header binds the board, DIP bank and tick. The driver
//! owns the second chunk. The picture is regenerated in full on each frame.

use crate::{ArcadeMachine, BoardId, LoadedRegions, MACHINE_TAG, test_board};
use sha2::{Digest, Sha256};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::Time;

#[derive(Clone, Copy)]
pub struct Parameters {
    board: BoardId,
    pub(crate) dips: u8,
    digest: [u8; 32],
    length: u64,
    epoch: u32,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(board: BoardId, dips: u8, regions: &LoadedRegions) -> Self {
        let driver = match board {
            BoardId::TestBoard => test_board::GAME.driver,
        };
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update((board as u16).to_be_bytes());
        hash.update(driver.epoch.to_be_bytes());
        hash.update(driver.clock.numerator.get().to_be_bytes());
        hash.update(driver.clock.denominator.get().to_be_bytes());
        hash.update(ArcadeMachine::resource_table().fingerprint().to_be_bytes());
        hash.update([dips]);
        hash.update(regions.digest);
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            board,
            dips,
            digest: regions.digest,
            length: regions.byte_len(),
            epoch: driver.epoch,
            fingerprint,
        }
    }

    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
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
                IdentityField {
                    name: "dips",
                    bytes: &[self.dips],
                },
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

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    header: Header,
    #[id(2)]
    test: test_board::State,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(header, Header, [0, 0, 0, 0], *b"ARC0", 1_u16);
        $visit!(test, test_board::State, [1, 0, 0, 0], *b"ARCT", 1_u16);
    };
}

impl ArcadeMachine {
    #[must_use]
    pub fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params().fingerprint,
            behaviour_epoch: self.params().epoch,
            tables: Self::resource_table().fingerprint(),
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    pub(crate) const fn scalars(&self) -> Scalars {
        let header = Header {
            board: self.params().board as u16,
            tick: self.now().edge,
            dips: self.params().dips,
        };
        match self {
            Self::TestBoard(b) => Scalars {
                header,
                test: b.state,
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
        match self {
            Self::TestBoard(b) => {
                b.now = s.header.tick;
                b.state = s.test;
            }
        }
    }
    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        if s.header.board != params.board as u16 || s.header.dips != params.dips || !s.test.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        if cut != Time::arcade(s.header.tick) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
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
        1_u16.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for ArcadeMachine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }
}

#[test]
fn arcade_layouts_are_locked() {
    file::assert_locked_layout(*b"ARC0", 1, file::layout::<Header>());
    file::assert_locked_layout(*b"ARCT", 1, file::layout::<test_board::State>());
}
