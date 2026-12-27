// SPDX-License-Identifier: MPL-2.0
//! ADR-0081 §3. The same ordered instances describe positional snapshots,
//! file chunks and state hashes. The 6116 is the sole separate memory block.

use sha2::{Digest, Sha256};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PcfxTimebase, Time};
use top_tvboy::{BoardState, Contacts, Sound};

use crate::{
    BEHAVIOUR_EPOCH, Cartridge, CharacterRows, MACHINE_TAG, Machine, Scalars, TICKS_PER_SECOND,
    Variant,
};

/// Raw 64 × 5 × 7 bit MC6847 character mask.
pub const MASK_LEN: usize = 280;

/// The host resolves the mask format. Bind both the supplied image and
/// its interpretation so a different decoding cannot silently resume.
pub struct Firmware {
    pub(crate) rows: CharacterRows,
    digest: [u8; 32],
}

impl Firmware {
    #[must_use]
    pub fn new(mask: &[u8; MASK_LEN], rows: CharacterRows) -> Self {
        Self {
            rows,
            digest: Sha256::digest(mask).into(),
        }
    }
}

const WIRING: &[u8] = b"TVBY NTSC mode 6, 6116, MC6847, Exact, zero fill, PCM v1";
const BOARD: [u8; 4] = *b"TVBD";
const VERSION: u16 = 1;

#[derive(Clone, Copy)]
pub struct Parameters {
    part: Variant,
    tables: u64,
    media: [([u8; 32], u64); 2],
    decoded: [u8; 32],
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(slot: &Cartridge, firmware: &Firmware) -> Self {
        let part = slot.variant();
        let tables = Machine::resource_table().fingerprint();
        let media = [
            (
                Sha256::digest(slot.image()).into(),
                slot.image().len() as u64,
            ),
            (firmware.digest, MASK_LEN as u64),
        ];
        let mut glyphs = Sha256::new();
        for code in 0..64 {
            glyphs.update(firmware.rows.glyph(code));
        }
        let decoded: [u8; 32] = glyphs.finalize().into();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update([part as u8]);
        hash.update(TICKS_PER_SECOND.to_be_bytes());
        hash.update(tables.to_be_bytes());
        hash.update(decoded);
        for (digest, len) in media {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            part,
            tables,
            media,
            decoded,
            fingerprint,
        }
    }

    pub(crate) fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "MCU",
                    bytes: &[self.part as u8],
                },
                IdentityField {
                    name: "rate",
                    bytes: &TICKS_PER_SECOND.to_be_bytes(),
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
                IdentityField {
                    name: "glyphs",
                    bytes: &self.decoded,
                },
            ],
            manifest: &self.media.map(|(hash, len)| Medium { hash, len }),
        })
    }
}

impl Machine {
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

    /// SHA-256 and length in manifest order, cartridge then VDG firmware.
    #[must_use]
    pub const fn media(&self) -> [([u8; 32], u64); 2] {
        self.params.media
    }
}

macro_rules! units {
    ($visit:ident) => {
        $visit!(board, BoardState, [0, 0, 0, 0], BOARD);
        $visit!(cpu, top_m6801::Snapshot, [1, 0, 0, 0], *b"M681");
        $visit!(video, top_mc6847::Snapshot, [2, 0, 0, 0], *b"6847");
        $visit!(sound, Sound, [4, 0, 0, 0], *b"TVAU");
        $visit!(inputs, Contacts, [5, 0, 0, 0], *b"TVIN");
    };
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD;
    const VERSION: u16 = VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.board.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.board
            .restore_scalars(s)
            .expect("validated TV Boy state");
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        if !PcfxTimebase.is_live(Time::pcfx(s.tick())) {
            return Err(StateError::InvalidScalar);
        }
        s.validate(params.part)
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        if cut != Time::pcfx(s.tick()) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, params)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(self.board.vram_block());
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(self.board.vram_block_mut());
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr) => {
                w.put(&$path);
                w.put(&$tag);
                VERSION.put(w);
                <$ty>::describe(w);
            };
        }
        units!(describe);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        VERSION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        units!(hash);
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: VERSION,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        units!(visit);
        Ok(())
    }
}
