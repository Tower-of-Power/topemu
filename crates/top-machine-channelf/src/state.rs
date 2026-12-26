// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0049 §3, and their validation (lib.rs note 5).

use sha2::{Digest, Sha256};
use top_audio::PsgMixer;
use top_cart::channelf::{Board as CartridgeBoard, Image};
use top_channelf::{
    Model,
    board::BoardState,
    cartridge::Inserted,
    ports::{PORT0_WRITE_STROBE, PORT5_TONE, Panel},
    slot::{MAX_CHIPS, PsuSet},
    smi_board::{BoardLatches, LatchKind},
    tone::Envelope,
    video::VideoState,
};
use top_f8::{F3850, PsuState, SmiState, Snapshot};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::Time;

use crate::{
    BEHAVIOUR_EPOCH, Firmware, MACHINE_TAG, Machine,
    output::{Sound, mixer_valid},
    run::{valid_cut, valid_panel},
};

const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const FIRST_PATH: [u8; 4] = [2, 1, 0, 0];
const SECOND_PATH: [u8; 4] = [2, 2, 0, 0];
pub(crate) const VIDEO_PATH: [u8; 4] = [3, 0, 0, 0];
const SOUND_PATH: [u8; 4] = [4, 0, 0, 0];
pub(crate) const SLOT_PATH: [u8; 4] = [5, 0, 0, 0];
const SMI_PATH: [u8; 4] = chip_path(0);
const BUTTONS_PATH: [u8; 4] = [6, 0, 0, 0];
const RIGHT_PATH: [u8; 4] = [6, 1, 0, 0];
const LEFT_PATH: [u8; 4] = [6, 2, 0, 0];

/// The path of a cartridge chip, counted from 0 in address order.
const fn chip_path(index: u8) -> [u8; 4] {
    [5, index + 1, 0, 0]
}

const BOARD_CHUNK: [u8; 4] = *b"CHBD";
const BOARD_VERSION: u16 = 1;
const CPU_CHUNK: [u8; 4] = *b"CHCP";
const PSU_CHUNK: [u8; 4] = *b"CHPS";
const VIDEO_CHUNK: [u8; 4] = *b"CHVD";
const SOUND_CHUNK: [u8; 4] = *b"CHTN";
const AUDIO_CHUNK: [u8; 4] = *b"CHAU";
const SLOT_CHUNK: [u8; 4] = *b"CHSL";
const SMI_CHUNK: [u8; 4] = *b"CHSM";
const PANEL_CHUNK: [u8; 4] = *b"CHSW";
const UNIT_VERSION: u16 = 1;

const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] =
    b"Channel F first board; 3850, two 3851, cartridge slot, two hand controllers";

/// Memory at power-on does not depend on the host's fill choice (U-4103).
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// Launch inputs a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    model: Model,
    /// 3851 chips on the cartridge.
    chips: usize,
    /// The cartridge has a 3853.
    smi: bool,
    latch: LatchKind,
    /// Digest and length of the two firmware chips and the cartridge ROM. An
    /// empty slot has length zero.
    media: [([u8; 32], u64); 3],
    /// Model, cartridge board, then RAM base and length.
    geometry: [u8; 6],
    tables: u64,
    fingerprint: [u8; 16],
}

fn medium(image: &[u8]) -> ([u8; 32], u64) {
    if image.is_empty() {
        return ([0; 32], 0);
    }
    (Sha256::digest(image).into(), image.len() as u64)
}

impl Firmware {
    /// SHA-256 and length of the chips, in socket order for states and movies.
    #[must_use]
    pub fn media(&self) -> [([u8; 32], u64); 2] {
        self.chips.each_ref().map(|chip| medium(chip.as_slice()))
    }
}

/// The board number and its RAM range. Numbers never change meaning.
fn describe(cartridge: Option<&Image>) -> (u8, u16, u16) {
    match cartridge.map(|image| image.board) {
        None => (0, 0, 0),
        Some(CartridgeBoard::Standard) => (1, 0, 0),
        Some(CartridgeBoard::RamAt24) => (2, 0, 0),
        Some(CartridgeBoard::RamAt20) => (3, 0, 0),
        Some(CartridgeBoard::RomRam {
            ram_base,
            ram_len,
            light,
        }) => (4 + u8::from(light), ram_base, ram_len),
        Some(CartridgeBoard::Multi) => (6, 0, 0),
    }
}

impl Parameters {
    pub(crate) fn new(
        model: Model,
        firmware: &Firmware,
        cartridge: Option<&Image>,
        slot: &Inserted,
    ) -> Self {
        let [first, second] = firmware.media();
        let media = [
            first,
            second,
            medium(cartridge.map_or(&[], |image| &image.rom)),
        ];
        let (board, ram_base, ram_len) = describe(cartridge);
        let mut geometry = [model as u8, board, 0, 0, 0, 0];
        geometry[2..4].copy_from_slice(&ram_base.to_be_bytes());
        geometry[4..].copy_from_slice(&ram_len.to_be_bytes());
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(geometry);
        hash.update(tables.to_be_bytes());
        hash.update(u64::from(model.timing().ticks_per_phi).to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for (digest, len) in &media {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            model,
            chips: slot.chips().map_or(0, PsuSet::len),
            smi: slot.smi().is_some(),
            latch: slot.latch_kind(),
            media,
            geometry,
            tables,
            fingerprint,
        }
    }

    pub(crate) const fn model(&self) -> Model {
        self.model
    }

    /// Passes the launch identity to the state file codec.
    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: POWER,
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
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.media.map(|(hash, len)| Medium { hash, len }),
        })
    }
}

/// One group of switches; a set bit is a closed switch.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Switches {
    #[id(1)]
    pub(crate) closed: u8,
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub(crate) board: BoardState,
    #[id(2)]
    pub(crate) cpu: Snapshot,
    #[id(3)]
    pub(crate) first: PsuState,
    #[id(4)]
    pub(crate) second: PsuState,
    #[id(5)]
    pub(crate) video: VideoState,
    #[id(6)]
    pub(crate) sound: Envelope,
    #[id(7)]
    pub(crate) slot: BoardLatches,
    /// The cartridge's 3853, or its power-on state.
    #[id(8)]
    pub(crate) smi: SmiState,
    /// The cartridge's 3851 chips. A place without a chip holds the
    /// power-on state.
    #[id(9)]
    pub(crate) chips: [PsuState; MAX_CHIPS],
    #[id(10)]
    pub(crate) buttons: Switches,
    #[id(11)]
    pub(crate) right: Switches,
    #[id(12)]
    pub(crate) left: Switches,
    /// The open interval of the sound output.
    #[id(13)]
    pub(crate) audio: PsgMixer,
}

/// The units before the cartridge chips.
macro_rules! console {
    ($visit:ident) => {
        $visit!(board, BoardState, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(cpu, Snapshot, CPU_PATH, CPU_CHUNK, UNIT_VERSION);
        $visit!(first, PsuState, FIRST_PATH, PSU_CHUNK, UNIT_VERSION);
        $visit!(second, PsuState, SECOND_PATH, PSU_CHUNK, UNIT_VERSION);
        $visit!(video, VideoState, VIDEO_PATH, VIDEO_CHUNK, UNIT_VERSION);
        $visit!(sound, Envelope, SOUND_PATH, SOUND_CHUNK, UNIT_VERSION);
        $visit!(audio, PsgMixer, SOUND_PATH, AUDIO_CHUNK, UNIT_VERSION);
        $visit!(slot, BoardLatches, SLOT_PATH, SLOT_CHUNK, UNIT_VERSION);
    };
}

/// The units after them.
macro_rules! panel {
    ($visit:ident) => {
        $visit!(buttons, Switches, BUTTONS_PATH, PANEL_CHUNK, UNIT_VERSION);
        $visit!(right, Switches, RIGHT_PATH, PANEL_CHUNK, UNIT_VERSION);
        $visit!(left, Switches, LEFT_PATH, PANEL_CHUNK, UNIT_VERSION);
    };
}

/// Pairs each cartridge chip with its path.
fn paths<T>(chips: impl IntoIterator<Item = T>) -> impl Iterator<Item = ([u8; 4], T)> {
    (0..).map(chip_path).zip(chips)
}

fn visit_units<V: Visitor>(
    s: &mut Scalars,
    chips: usize,
    smi: bool,
    visitor: &mut V,
) -> Result<(), file::Error> {
    macro_rules! visit {
        ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance($path, &schema::<$ty>($tag, $version), &mut s.$field)?;
        };
    }
    console!(visit);
    if smi {
        visit!(smi, SmiState, SMI_PATH, SMI_CHUNK, UNIT_VERSION);
    }
    for (path, chip) in paths(s.chips.iter_mut().take(chips)) {
        visitor.instance(path, &schema(PSU_CHUNK, UNIT_VERSION), chip)?;
    }
    panel!(visit);
    Ok(())
}

const fn schema<T: Pod>(tag: [u8; 4], version: u16) -> Schema<T> {
    Schema {
        tag,
        version,
        previous: None,
    }
}

impl Machine {
    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params().fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.params().tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// SHA-256 and length of the two firmware chips and cartridge payload,
    /// in state identity order. The empty slot has length zero.
    #[must_use]
    pub const fn media(&self) -> [([u8; 32], u64); 3] {
        self.params().media
    }

    /// The model and cartridge board identity used by both movies and states.
    #[must_use]
    pub const fn geometry(&self) -> [u8; 6] {
        self.params().geometry
    }

    /// Captures every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let board = self.board();
        let [first, second] = board.firmware();
        let smi = self.slot().smi();
        let mut chips = [PsuState::POWER_ON; MAX_CHIPS];
        if let Some(set) = self.slot().chips() {
            for (index, saved) in chips.iter_mut().enumerate().take(set.len()) {
                if let Some(chip) = set.chip(index) {
                    *saved = *chip.state();
                }
            }
        }
        Scalars {
            board: *board.state(),
            cpu: board.cpu().snapshot(),
            first: *first.state(),
            second: *second.state(),
            video: *board.video().state(),
            sound: *board.envelope(),
            slot: smi.map_or(BoardLatches::POWER_ON, |board| *board.latches()),
            chips,
            smi: smi.map_or(SmiState::POWER_ON, |board| *board.smi().state()),
            buttons: Switches {
                closed: self.panel.buttons,
            },
            right: Switches {
                closed: self.panel.right,
            },
            left: Switches {
                closed: self.panel.left,
            },
            audio: self.sound.mixer(),
        }
    }
}

const fn panel_of(s: &Scalars) -> Panel {
    Panel {
        buttons: s.buttons.closed,
        right: s.right.closed,
        left: s.left.closed,
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        self.params()
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        let board = &mut self.board;
        *board.state_mut() = s.board;
        board
            .cpu_mut()
            .restore(&s.cpu)
            .expect("validated processor");
        let [first, second] = board.firmware_mut();
        *first.state_mut() = s.first;
        *second.state_mut() = s.second;
        *board.video_mut().state_mut() = s.video;
        *board.envelope_mut() = s.sound;
        if let Some(set) = self.slot.chips_mut() {
            for (index, saved) in s.chips.iter().enumerate() {
                if let Some(chip) = set.chip_mut(index) {
                    *chip.state_mut() = *saved;
                }
            }
        }
        if let Some(board) = self.slot.smi_mut() {
            *board.latches_mut() = s.slot;
            *board.smi_mut().state_mut() = s.smi;
        }
        self.panel = panel_of(s);
        self.sound = Sound::new(s.audio, self.timing().tick_rate);
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let mut cpu = F3850::new();
        cpu.restore(&s.cpu)?;
        s.first.validate()?;
        s.second.validate()?;
        s.sound.validate()?;
        s.slot.validate(params.latch)?;
        s.smi.validate()?;
        for chip in &s.chips {
            chip.validate()?;
        }
        let absent_chips = &s.chips[params.chips.min(MAX_CHIPS)..];
        let strobe = cpu.port_latch(0) & PORT0_WRITE_STROBE != 0;
        if absent_chips.iter().any(|chip| *chip != PsuState::POWER_ON)
            || (!params.smi && s.smi != SmiState::POWER_ON)
            || s.board.cycle_phi > cpu.request().length.phi()
            // The video and tone circuits follow the port latches.
            || s.video.strobe != strobe
            || (strobe && s.video.pending)
            || s.sound.select != s.first.port[1] & PORT5_TONE
            || !valid_panel(panel_of(s))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let timing = params.model.timing();
        let period = u64::from(timing.ticks_per_phi);
        let phi = cut.edge / period;
        // The events of the cut itself have not run: a cycle or a line that
        // ends there is still in progress (ADR-0049 §5).
        let lines = phi.saturating_sub(1) / u64::from(timing.phi_per_line);
        if !valid_cut(params.model, cut)
            || cut.edge % period != 0
            || s.board.phi != phi
            || (s.board.cycle_phi == 0) != (phi == 0)
            || u64::from(s.board.cycle_phi) > phi
            || !mixer_valid(&s.audio, cut.edge, timing.tick_rate)
            || u64::from(s.video.line) != lines % u64::from(timing.lines_per_frame())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(self.board.video().cells());
        self.slot.ram().into_iter().for_each(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(self.board.video_mut().cells_mut());
        self.slot.ram_mut().into_iter().for_each(f);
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
        console!(describe);
        describe!(smi, SmiState, SMI_PATH, SMI_CHUNK, UNIT_VERSION);
        for (path, ()) in paths([(); MAX_CHIPS]) {
            describe!(chips, PsuState, path, PSU_CHUNK, UNIT_VERSION);
        }
        panel!(describe);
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
        console!(hash);
        hash!(smi, SmiState, SMI_PATH, SMI_CHUNK, UNIT_VERSION);
        for (path, chip) in paths(&s.chips) {
            f(
                path,
                PSU_CHUNK,
                top_state::scalar_hash(path, PSU_CHUNK, chip),
            );
        }
        panel!(hash);
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        visit_units(s, MAX_CHIPS, true, visitor)
    }

    fn visit_configured<V: Visitor>(
        &self,
        s: &mut Scalars,
        visitor: &mut V,
    ) -> Result<(), file::Error> {
        let params = self.params();
        visit_units(s, params.chips, params.smi, visitor)
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
