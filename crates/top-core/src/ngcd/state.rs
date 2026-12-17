// SPDX-License-Identifier: MPL-2.0
use super::{
    Controls, DECODER_TIMING_REVISION, Grid, HOST_CAPACITY, HostChange, InputSource, MAIN_CPU,
    Ngcd, NgcdConfig, NgcdMachine, SOUND_CPU, System,
    board::{LegacyControls, V2Controls},
    bus, dma, valid_media_queue,
};
use crate::{Scratch, StateError};
use top_audio::NgcdMixer;
use top_bus::{CycleKind, RecordPhase, SampleAt, Size, Transaction};
use top_m68000::M68000;
use top_opnb::Opnb;
use top_state::{
    Form, MemBlock, Pod, Put, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        PowerOn, Schema, Visitor,
    },
    pod_enum, pod_struct,
};
use top_time::Time;
use top_z80::Z80;

#[derive(Clone, Copy)]
pub struct NgcdScalars {
    board: BoardScalars,
    video: top_lspc::Scalars,
    chip: Opnb,
    mixer: NgcdMixer,
}

pod_struct!(NgcdScalars {
    1 => board: BoardScalars, 2 => video: top_lspc::Scalars, 3 => chip: Opnb, 4 => mixer: NgcdMixer,
});

#[derive(Clone, Copy)]
struct BoardScalars {
    main: top_m68000::Scalars,
    sound: top_z80::Z80State,
    controls: Controls,
    host: [Option<HostChange>; HOST_CAPACITY],
    muted_read: bool,
}

pod_struct!(BoardScalars {
    1 => main: top_m68000::Scalars, 2 => sound: top_z80::Z80State,
    3 => controls: Controls, 4 => host: [Option<HostChange>; HOST_CAPACITY], 5 => muted_read: bool,
});

#[derive(Clone, Copy)]
struct BoardFile {
    controls: Controls,
    host: [Option<HostChange>; HOST_CAPACITY],
    muted_read: bool,
}

pod_struct!(BoardFile {
    1 => controls: Controls, 2 => host: [Option<HostChange>; HOST_CAPACITY], 3 => muted_read: bool,
});

#[derive(Clone, Copy)]
struct V3BoardFile {
    controls: Controls,
    host: [Option<HostChange>; HOST_CAPACITY],
}

pod_struct!(V3BoardFile {
    1 => controls: Controls, 2 => host: [Option<HostChange>; HOST_CAPACITY],
});

// Keep the v1 discriminator set so earlier empty-drive Files can migrate.
#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum LegacyInputSource {
    #[default]
    Reset,
    Tray,
    Pad1,
    Pad2,
    StartSelect,
}

pod_enum!(LegacyInputSource: u8 { Reset = 0, Tray = 1, Pad1 = 2, Pad2 = 3, StartSelect = 4 });

#[derive(Clone, Copy, Default)]
struct LegacyHostChange {
    at: u64,
    source: LegacyInputSource,
    data: u8,
}

pod_struct!(LegacyHostChange { 1 => at: u64, 2 => source: LegacyInputSource, 3 => data: u8 });

impl From<LegacyHostChange> for HostChange {
    fn from(old: LegacyHostChange) -> Self {
        let source = match old.source {
            LegacyInputSource::Reset => InputSource::Reset,
            LegacyInputSource::Tray => InputSource::Tray,
            LegacyInputSource::Pad1 => InputSource::Pad1,
            LegacyInputSource::Pad2 => InputSource::Pad2,
            LegacyInputSource::StartSelect => InputSource::StartSelect,
        };
        Self {
            at: old.at,
            source,
            data: old.data,
        }
    }
}

#[derive(Clone, Copy)]
struct LegacyBoardFile {
    controls: LegacyControls,
    host: [Option<LegacyHostChange>; HOST_CAPACITY],
}

pod_struct!(LegacyBoardFile {
    1 => controls: LegacyControls, 2 => host: [Option<LegacyHostChange>; HOST_CAPACITY],
});

#[derive(Clone, Copy)]
struct V2BoardFile {
    controls: V2Controls,
    host: [Option<HostChange>; HOST_CAPACITY],
}

pod_struct!(V2BoardFile {
    1 => controls: V2Controls, 2 => host: [Option<HostChange>; HOST_CAPACITY],
});

const LEGACY_BOARD_FILE: Schema<LegacyBoardFile> = Schema {
    tag: *b"NGCD",
    version: 1,
    previous: None,
};

const V2_BOARD_FILE: Schema<V2BoardFile> = Schema {
    tag: *b"NGCD",
    version: 2,
    previous: Some(|previous, current| {
        let upgraded = current.controls.upgrade();
        let mut old = LegacyBoardFile {
            controls: LegacyControls::seed(&upgraded),
            host: [None; HOST_CAPACITY],
        };
        previous.decode(&LEGACY_BOARD_FILE, &mut old)?;
        let migrated = old.controls.upgrade(upgraded.decoder);
        current.controls = V2Controls::seed(&migrated);
        current.host = old.host.map(|change| change.map(HostChange::from));
        Ok(())
    }),
};

const V3_BOARD_FILE: Schema<V3BoardFile> = Schema {
    tag: *b"NGCD",
    version: 3,
    previous: Some(|previous, current| {
        let mut old = V2BoardFile {
            controls: V2Controls::seed(&current.controls),
            host: current.host,
        };
        previous.decode(&V2_BOARD_FILE, &mut old)?;
        current.controls = old.controls.upgrade();
        current.host = old.host;
        Ok(())
    }),
};
const BOARD_FILE: Schema<BoardFile> = Schema {
    tag: *b"NGCD",
    version: 4,
    previous: Some(|previous, current| {
        let mut old = V3BoardFile {
            controls: current.controls,
            host: current.host,
        };
        previous.decode(&V3_BOARD_FILE, &mut old)?;
        current.controls = old.controls;
        current.host = old.host;
        current.muted_read = false; // Older saves always routed active audio.
        Ok(())
    }),
};
const VIDEO_FILE: Schema<top_lspc::Scalars> = Schema {
    tag: top_lspc::Lspc::CHUNK,
    version: top_lspc::Lspc::VERSION,
    previous: None,
};

const CHIP_FILE: Schema<Opnb> = Schema {
    tag: Opnb::CHUNK,
    version: Opnb::VERSION,
    previous: None,
};
const MIXER_FILE: Schema<NgcdMixer> = Schema {
    tag: NgcdMixer::CHUNK,
    version: NgcdMixer::VERSION,
    previous: None,
};

impl FileMachine for NgcdMachine {
    fn visit<V: Visitor>(s: &mut NgcdScalars, v: &mut V) -> Result<(), Error> {
        s.board.main.visit_file(*b"NG68", v)?;
        s.board.sound.visit_file(*b"NGZ8", v)?;
        v.instance(top_lspc::PATH, &VIDEO_FILE, &mut s.video)?;
        v.instance(Opnb::PATH, &CHIP_FILE, &mut s.chip)?;
        v.instance(NgcdMixer::PATH, &MIXER_FILE, &mut s.mixer)?;
        let mut board = BoardFile {
            controls: s.board.controls,
            host: s.board.host,
            muted_read: s.board.muted_read,
        };
        v.instance(*b"NGCD", &BOARD_FILE, &mut board)?;
        s.board.controls = board.controls;
        s.board.host = board.host;
        s.board.muted_read = board.muted_read;
        Ok(())
    }

    fn needs_block_wire(&self, id: top_state::MemId) -> bool {
        id.path == top_lspc::PATH && matches!(id.key, 3 | 4)
    }

    fn validate_image(s: &NgcdScalars, config: &NgcdConfig, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        validate_cut(s, cut)
    }
}

impl NgcdMachine {
    pub(super) fn scalars(&self) -> NgcdScalars {
        let mut s = NgcdScalars {
            board: BoardScalars {
                main: M68000::scalar_seed(crate::md::initial_main(), 0),
                sound: *self.sound.state(),
                controls: self.controls,
                host: self.host,
                muted_read: self.audio.muted_read,
            },
            video: self.memory.video.scalars(),
            chip: self.audio.chip,
            mixer: self.audio.mixer,
        };
        self.save_scalars(&mut s);
        s
    }
}

impl Stateful for NgcdMachine {
    type Scalars = NgcdScalars;
    type Config = NgcdConfig;
    const CHUNK: [u8; 4] = *b"NGCD";
    const VERSION: u16 = 7;

    fn config(&self) -> &NgcdConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut NgcdScalars) {
        self.main.save_scalars(&mut out.board.main);
        self.sound.save_scalars(&mut out.board.sound);
        out.board.controls = self.controls;
        out.board.host = self.host;
        out.board.muted_read = self.audio.muted_read;
        self.memory.video.save_scalars(&mut out.video);
        out.chip = self.audio.chip;
        out.mixer = self.audio.mixer;
    }

    fn load_scalars(&mut self, s: &NgcdScalars) {
        self.diagnostics.restored();
        self.main.load_scalars(&s.board.main);
        self.sound.load_scalars(&s.board.sound);
        self.controls = s.board.controls;
        self.host = s.board.host;
        self.audio.muted_read = s.board.muted_read;
        self.memory.video.load_scalars(&s.video);
        self.audio.restore(&s.chip, s.mixer);
        self.audio_sector = None;
    }

    fn describe_instances<W: Put>(w: &mut W) {
        top_state::describe_instance::<top_lspc::Lspc, W>(top_lspc::PATH, w);
        w.put(b"NGCDNGCD");
        Self::VERSION.put(w);
        BoardScalars::describe(w);
        w.put(&NgcdMixer::PATH);
        w.put(&NgcdMixer::CHUNK);
        NgcdMixer::VERSION.put(w);
        NgcdMixer::describe(w);
        w.put(&Opnb::PATH);
        w.put(&Opnb::CHUNK);
        Opnb::VERSION.put(w);
        Opnb::describe(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &NgcdScalars, mut f: F) {
        f(
            top_lspc::PATH,
            top_lspc::Lspc::CHUNK,
            top_state::scalar_hash(top_lspc::PATH, top_lspc::Lspc::CHUNK, &s.video),
        );
        f(
            *b"NGCD",
            Self::CHUNK,
            top_state::scalar_hash(*b"NGCD", Self::CHUNK, &s.board),
        );
        f(
            NgcdMixer::PATH,
            NgcdMixer::CHUNK,
            top_state::scalar_hash(NgcdMixer::PATH, NgcdMixer::CHUNK, &s.mixer),
        );
        f(
            Opnb::PATH,
            Opnb::CHUNK,
            top_state::scalar_hash(Opnb::PATH, Opnb::CHUNK, &s.chip),
        );
    }

    fn validate(s: &NgcdScalars, config: &NgcdConfig) -> Result<(), StateError> {
        M68000::validate(&s.board.main, &MAIN_CPU)?;
        Z80::validate(&s.board.sound, &SOUND_CPU)?;
        top_lspc::Lspc::validate(&s.video, &top_lspc::BoardGrid::NGCD)?;
        let controls = &s.board.controls;
        if !controls.valid(config.profile.board, config.options.speed)
            || !controls.decoder.matches(config.profile.board)
            || !controls
                .drive
                .valid_media(&config.discs, s.board.muted_read)
            || (s.board.muted_read && s.mixer.cdda() != [0; 2])
            || !valid_media_queue(
                controls.open,
                config.discs.len(),
                s.board.host.into_iter().flatten(),
            )
            || s.board.controls.dma.release.is_some()
                && s.board.controls.records[0].phase() == RecordPhase::Granted
                && s.board.controls.records[0].req().kind != CycleKind::Pin
            || s.board
                .controls
                .records
                .iter()
                .enumerate()
                .any(|(i, tx)| !valid_record(i, tx, s.board.controls.dma.release))
        {
            return Err(StateError::InvalidScalar);
        }
        M68000::validate_transaction(&s.board.main, MAIN_CPU, &s.board.controls.records[0], 0)?;
        Z80::validate_transaction(&s.board.sound, &s.board.controls.records[1], 0)?;
        let mut previous = Some(0);
        for event in s.board.host {
            if let Some(event) = event
                && (!event.valid() || previous.is_none_or(|at| event.at < at))
            {
                return Err(StateError::InvalidScalar);
            }
            previous = event.map(|entry| entry.at);
        }
        Ok(())
    }

    fn validate_block_wire(
        &self,
        id: top_state::MemId,
        wire: &[u8],
        s: &NgcdScalars,
        cut: Time,
    ) -> Result<(), StateError> {
        if id.path == top_lspc::PATH {
            self.memory
                .video
                .validate_block_wire(id, wire, &s.video, cut)?;
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.memory.video.blocks(&mut f);
        self.memory.ram.iter().for_each(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.memory.video.blocks_mut(&mut f);
        self.memory.ram.iter_mut().for_each(f);
    }
}

fn valid_record(index: usize, record: &Transaction, dma_release: Option<u64>) -> bool {
    if record.phase() == RecordPhase::Idle {
        return record.is_valid();
    }
    let req = record.req();
    if !Grid.is_live(req.request)
        || usize::from(req.master) != index
        || !record.is_valid()
        || record.is_abandoned()
        || if index == 0 {
            req.size == Size::Long || (req.size == Size::Word && req.addr & 1 != 0)
        } else {
            req.size != Size::Byte || req.addr > 0xffff
        }
    {
        return false;
    }
    let period = if index == 0 { Grid::M68000 } else { Grid::Z80 };
    if req.request.edge % u64::from(period.get()) != 0 {
        return false;
    }
    match record.phase() {
        RecordPhase::Posted => {
            return index == 0
                && req.kind != CycleKind::Pin
                && dma_release.is_some_and(|release| req.request.edge < release);
        }
        RecordPhase::Granted => {}
        _ => return false,
    }
    let (mut expected, clocks) = bus::cycle_timing(req);
    let actual = record.timing();
    if actual.sample == SampleAt::None && !expected.result_first() {
        expected.sample = SampleAt::None;
    }
    clocks == record.charged() && expected == actual
}

impl System<Ngcd> {
    /// The resolved fingerprint, behaviour epoch and positional schema.
    #[must_use]
    pub const fn ngcd_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.machine.configuration_fingerprint(),
            self.machine.behaviour_epoch(),
            self.machine.schema_digest(),
        )
    }

    /// # Errors
    /// Rejects an unrepresentable File size or directory bound.
    pub fn ngcd_file_requirements(
        &self,
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(usize, usize), Error> {
        let config = FileConfig::new(&self.machine.sys);
        config.with_identity(|identity| file::buffer_requirements(&self.machine, identity, scratch))
    }

    #[must_use]
    pub const fn ngcd_positional_size(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// # Errors
    /// Rejects a provisional cut or a short output buffer.
    pub fn save_ngcd_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Invalid or incompatible images leave the machine unchanged.
    pub fn load_ngcd_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(), StateError> {
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            bytes,
            scratch,
            |scalars, profile, cut| {
                NgcdMachine::validate(scalars, profile)?;
                validate_cut(scalars, cut)
            },
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}

impl System<Ngcd> {
    /// Save a portable NGCD File, including both prepared lines and the picture.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    pub fn save_ngcd_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<usize, Error> {
        let config = FileConfig::new(&self.machine.sys);
        config.with_identity(|identity| file::encode(&self.machine, identity, out, scratch))
    }

    /// Save a portable NGCD File with frontend slot metadata.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    pub fn save_ngcd_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        let config = FileConfig::new(&self.machine.sys);
        config.with_identity(|identity| {
            file::encode_with_session(&self.machine, identity, out, scratch, chunks)
        })
    }

    /// Restore a compatible portable NGCD File.
    ///
    /// # Errors
    /// A malformed or incompatible image leaves the machine unchanged.
    pub fn load_ngcd_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<NgcdMachine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error> {
        let config = FileConfig::new(&self.machine.sys);
        let report = config.with_identity(|identity| {
            file::decode(
                &mut self.machine,
                identity,
                input,
                scratch,
                directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}

struct FileConfig {
    board_region: [u8; 2],
    speed_and_revisions: [u8; 3],
    protection_mode: [u8; 1],
    rules_digest: [u8; 32],
    firmware: super::FirmwareIdentity,
    discs: alloc::vec::Vec<file::Medium>,
}

impl FileConfig {
    fn new(machine: &NgcdMachine) -> Self {
        Self {
            board_region: [
                machine.config.profile.board as u8,
                machine.config.profile.region as u8,
            ],
            speed_and_revisions: [
                machine.config.options.speed as u8,
                dma::COST_REVISION,
                DECODER_TIMING_REVISION,
            ],
            protection_mode: [machine.config.options.protection as u8],
            rules_digest: machine.config.rules_digest,
            firmware: machine.memory.firmware.identity,
            discs: machine
                .config
                .discs
                .iter()
                .map(|disc| file::Medium {
                    hash: disc.identity(),
                    len: u64::from(disc.end()),
                })
                .collect(),
        }
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 1,
            release: super::BEHAVIOUR_EPOCH,
            power: PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "ngcd mix revision",
                    bytes: &NgcdMixer::VERSION.to_le_bytes(),
                },
                IdentityField {
                    name: "ngcd board and region",
                    bytes: &self.board_region,
                },
                IdentityField {
                    name: "ngcd drive speed and revisions",
                    bytes: &self.speed_and_revisions,
                },
                IdentityField {
                    name: "ngcd protection mode",
                    bytes: &self.protection_mode,
                },
                IdentityField {
                    name: "ngcd protection rules",
                    bytes: &self.rules_digest,
                },
                IdentityField {
                    name: "ngcd system ROM",
                    bytes: &self.firmware.system_sha256,
                },
                IdentityField {
                    name: "ngcd zoom ROM",
                    bytes: &self.firmware.zoom_sha256,
                },
            ],
            manifest: &self.discs,
        })
    }
}

fn validate_cut(s: &NgcdScalars, cut: Time) -> Result<(), StateError> {
    if !Grid.is_live(cut)
        || !s.board.controls.valid_at(cut.edge)
        || !s.video.valid_at(cut.edge)
        || !s.chip.valid_at(cut.edge)
        || !s.mixer.valid_at(cut.edge)
        || s.board.host[0].is_some_and(|event| event.at < cut.edge)
        || s.board.controls.records.iter().any(|tx| match tx.phase() {
            RecordPhase::Idle => false,
            RecordPhase::Posted => tx.req().request.edge >= cut.edge,
            _ => {
                tx.timing().grant >= cut.edge || tx.pending_effect().is_some_and(|at| at < cut.edge)
            }
        })
    {
        return Err(StateError::InvalidScalar);
    }
    let main =
        M68000::validate_transaction(&s.board.main, MAIN_CPU, &s.board.controls.records[0], 0)?;
    let sound = Z80::validate_transaction(&s.board.sound, &s.board.controls.records[1], 0)?;
    let sound_held = !s.board.controls.sound.released
        || s.board.controls.sound_requested()
            && s.board.controls.records[1].phase() == RecordPhase::Idle;
    let main_record = &s.board.controls.records[0];
    if main < cut.edge && main_record.phase() != RecordPhase::Posted && !terminal_wait(main_record)
    {
        return Err(StateError::InvalidScalar);
    }
    if sound < cut.edge && !sound_held && !terminal_wait(&s.board.controls.records[1]) {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

fn terminal_wait(tx: &Transaction) -> bool {
    tx.phase() == RecordPhase::Granted && tx.timing().end.is_none()
}

#[cfg(test)]
#[test]
fn legacy_empty_board_file_preserves_phase_and_queued_tray_input() {
    use alloc::{vec, vec::Vec};

    struct Bytes(Vec<u8>);
    impl Put for Bytes {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let firmware = super::Firmware::from_normalized(
        vec![0; super::SYSTEM_ROM_LEN].into_boxed_slice(),
        vec![0; super::ZOOM_ROM_LEN].into_boxed_slice(),
    )
    .unwrap();
    let mut system = System::ngcd_boot(
        super::Profile {
            board: super::Board::Cdz,
            region: super::Region::Japan,
        },
        firmware,
        None,
        core::num::NonZeroU64::MIN,
    )
    .unwrap();
    let mut scratch = system.state_scratch();
    let mut file = vec![0; 9 * 1024 * 1024];
    let len = system.save_ngcd_file(&mut file, &mut scratch).unwrap();
    file.truncate(len);
    let controls = system.machine.sys.controls;
    let mut old = LegacyBoardFile {
        controls: LegacyControls::seed(&controls),
        host: [None; HOST_CAPACITY],
    };
    old.host[0] = Some(LegacyHostChange {
        at: 1234,
        source: LegacyInputSource::Tray,
        data: 1,
    });
    let layout = file::layout::<LegacyBoardFile>();
    assert_eq!(layout, 0x1998_b059_a5f2_0ba7);

    // Replace the board chunk with its original wire layout and checksum.
    let mut payload = Bytes(Vec::new());
    old.put_file(&mut payload);
    let mut chunk = Bytes(b"NGCDNGCD\x01".to_vec());
    1u16.put(&mut chunk);
    layout.put(&mut chunk);
    u32::try_from(payload.0.len()).unwrap().put(&mut chunk);
    chunk.put(&payload.0);
    top_state::xxh64(0, &chunk.0).put(&mut chunk);
    let mut offset = 22;
    loop {
        let length =
            u32::from_be_bytes(file[offset + 19..offset + 23].try_into().unwrap()) as usize;
        let next = offset + 31 + length;
        if &file[offset..offset + 9] == b"NGCDNGCD\x01" {
            file.splice(offset..next, chunk.0);
            break;
        }
        offset = next;
    }
    let report = system
        .load_ngcd_file(&file, &mut scratch, &mut Directory::new(32))
        .unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Migrated);
    assert_eq!(system.machine.sys.controls.next_comm, controls.next_comm);
    assert_eq!(system.machine.sys.controls.drive.inserted, None);
    assert!(matches!(
        system.machine.sys.host[0],
        Some(HostChange {
            at: 1234,
            source: InputSource::Tray,
            data: 1
        })
    ));
}

#[test]
fn ngcd_board_v4_layout_is_locked() {
    assert_eq!(file::layout::<LegacyBoardFile>(), 0x1998_b059_a5f2_0ba7);
    assert_eq!(file::layout::<V2BoardFile>(), 0x8213_5a9c_20f5_d432);
    assert_eq!(file::layout::<V3BoardFile>(), 0xa7c3_9bd1_e50f_6f71);
    let row = alloc::format!("4e474344 4 {:016x}", file::layout::<BoardFile>());
    assert!(
        include_str!("../../../../schema.lock")
            .lines()
            .any(|line| line.trim() == row),
        "schema.lock missing {row}"
    );
}
