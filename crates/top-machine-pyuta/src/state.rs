// SPDX-License-Identifier: MPL-2.0
//! Immutable socket identities and path-ordered scalar instances.

use sha2::{Digest, Sha256};
use top_audio::PsgMixer;
use top_bus::Transaction;
use top_psg::{Psg, PsgState};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Identity, IdentityField, Medium, Schema, Visitor},
};
use top_time::{DomainId, Time};
use top_tms9995::Tms9995;
use top_vdp::ti::{self, TiVdp};

use crate::{
    BEHAVIOUR_EPOCH, CPU, CPU_TICKS, Cartridge, Firmware, Geometry, Inputs, MACHINE_TAG, MAX_CUT,
    Machine, PSG_TICKS, SOUND, TICKS_PER_SECOND, VIDEO, VIDEO_PATH, bus, input::Queue,
};

const WIRING: &[u8] = b"tomy.pyuta_jr NTSC TMS9995NL/TMS9918ANL/SN76489AN, paired controllers";
const POSITIONAL_REVISION: u16 = 1;

#[derive(Clone, Copy)]
pub struct Parameters {
    media: [([u8; 32], u64); 2],
    geometry: u8,
    tables: u64,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(firmware: &Firmware, cartridge: Option<&Cartridge>) -> Self {
        let geometry = match cartridge.map(Cartridge::geometry) {
            None => 0,
            Some(Geometry::Rom8K) => 1,
            Some(Geometry::Rom16K) => 2,
            Some(Geometry::Rom32K) => 3,
        };
        let image = |bytes: &[u8]| (Sha256::digest(bytes).into(), bytes.len() as u64);
        let media = [
            image(firmware.image()),
            cartridge.map_or(([0; 32], 0), |cart| image(cart.image())),
        ];
        let tables = Machine::resource_table().fingerprint();
        let mut params = Self {
            media,
            geometry,
            tables,
            fingerprint: [0; 16],
        };
        params.fingerprint = params.fingerprint_for(BEHAVIOUR_EPOCH);
        params
    }

    fn fingerprint_for(&self, epoch: u16) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update([self.geometry]);
        hash.update(self.tables.to_be_bytes());
        hash.update(TICKS_PER_SECOND.to_be_bytes());
        hash.update(epoch.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for (digest, len) in self.media {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        fingerprint
    }

    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: file::PowerOn {
                profile: file::FillProfile::Zeros,
                seed: 0,
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "geometry",
                    bytes: &[self.geometry],
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.media.map(|(hash, len)| Medium { hash, len }),
        })
    }
}

#[derive(Clone, Copy, Pod)]
struct BoardState {
    #[id(1)]
    next_clock: u64,
    #[id(2)]
    transaction: Transaction,
    #[id(3)]
    data: u8,
    #[id(4)]
    sound_release: u64,
    #[id(5)]
    rows: [u8; 4],
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardState,
    #[id(2)]
    cpu: top_tms9995::Scalars,
    #[id(3)]
    video: ti::Scalars,
    #[id(4)]
    sound: PsgState,
    #[id(5)]
    audio: PsgMixer,
    #[id(6)]
    inputs: Queue,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardState, [0; 4], Machine::CHUNK, Machine::VERSION);
        $visit!(
            cpu,
            top_tms9995::Scalars,
            [1, 0, 0, 0],
            Tms9995::CHUNK,
            Tms9995::VERSION
        );
        $visit!(video, ti::Scalars, VIDEO_PATH, TiVdp::CHUNK, TiVdp::VERSION);
        $visit!(sound, PsgState, [3, 0, 0, 0], Psg::CHUNK, Psg::VERSION);
        $visit!(audio, PsgMixer, [4, 0, 0, 0], *b"PYAU", 1_u16);
        $visit!(inputs, Queue, [5, 0, 0, 0], *b"PYIN", 1_u16);
    };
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

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        Scalars {
            board: BoardState {
                next_clock: self.next_clock,
                transaction: self.transaction,
                data: self.board.held_data(),
                sound_release: self.board.sound_release(),
                rows: self.board.inputs.rows(),
            },
            cpu: self.cpu.scalars(),
            video: self.video.scalars(),
            sound: *self.sound.state(),
            audio: self.mixer,
            inputs: self.inputs,
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = *b"PYBD";
    const VERSION: u16 = 1;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.cpu.load_scalars(&s.cpu);
        self.video.load_scalars(&s.video);
        self.sound.load_scalars(&s.sound);
        self.mixer = s.audio;
        self.inputs = s.inputs;
        self.next_clock = s.board.next_clock;
        self.transaction = s.board.transaction;
        self.board
            .restore_latches(s.board.data, s.board.sound_release);
        self.board.inputs = Inputs::from_rows(s.board.rows).expect("validated contacts");
    }

    fn validate(s: &Scalars, _: &Parameters) -> Result<(), StateError> {
        Tms9995::validate(&s.cpu, &CPU)?;
        TiVdp::validate(&s.video, &VIDEO)?;
        Psg::validate(&s.sound, &SOUND)?;
        if Inputs::from_rows(s.board.rows).is_none()
            || !s.board.transaction.is_valid()
            || !s.audio.valid(TICKS_PER_SECOND)
            || s.audio.partial_area()[0] != s.audio.partial_area()[1]
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let at = cut.edge;
        let through = at.saturating_sub(1);
        let mut cpu = Tms9995::power_on(CPU);
        cpu.load_scalars(&s.cpu);
        let mut sound = Psg::power_on(SOUND);
        sound.load_scalars(&s.sound);
        if cut.domain != DomainId::Md
            || at > MAX_CUT
            || s.board.next_clock != at.max(1).next_multiple_of(CPU_TICKS)
            || !s.video.valid_at_cut(at, VIDEO)
            || s.sound.reached() != through
            || sound.ticks_until_input() != PSG_TICKS - through % PSG_TICKS
            || s.audio.at() != through
            || (s.audio.index() == 0) != (at == 0)
            || !s.inputs.valid_at(at)
            || !bus::valid(
                &cpu,
                s.board.next_clock,
                &s.board.transaction,
                s.board.sound_release,
                s.board.data,
            )
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        self.video.blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        self.video.blocks_mut(f);
    }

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
        POSITIONAL_REVISION.put(w);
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

impl FileMachine for Machine {
    // The previous mixer stored the same unscaled area and grid phase.
    fn prior_file_fingerprint(&self, epoch: u32) -> Option<[u8; 16]> {
        (epoch == 1).then(|| self.params.fingerprint_for(1))
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_every_file_layout() {
        macro_rules! check {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                file::assert_locked_layout($tag, $version, file::layout::<$ty>());
            };
        }
        instances!(check);
    }

    #[test]
    fn reject_invalid_clock_deadlines_contacts_and_cuts() {
        let machine = crate::tests::boot(&[0x0340], None);
        let m = machine.machine();
        let valid = |s: &Scalars| Machine::validate_cut(s, m.config(), Time::md(0));
        let mut s = m.scalars();
        assert_eq!(valid(&s), Ok(()));
        s.board.next_clock += CPU_TICKS;
        assert_eq!(valid(&s), Err(StateError::InvalidScalar));
        s = m.scalars();
        s.board.sound_release = 32 * PSG_TICKS;
        assert_eq!(valid(&s), Err(StateError::InvalidScalar));
        s = m.scalars();
        s.board.rows[2] = 1;
        assert_eq!(valid(&s), Err(StateError::InvalidScalar));
        assert_eq!(
            Machine::validate_cut(&m.scalars(), m.config(), Time::md(1)),
            Err(StateError::InvalidScalar)
        );
    }
}
