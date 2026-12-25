// SPDX-License-Identifier: MPL-2.0
//! Standalone GBA state composition (ADR-0003 and ADR-0034).

use sha2::{Digest, Sha256};
use top_agb_ppu::{AgbPpu, AgbPpuState};
use top_arm::gba::{GbaCpu, GbaState};
use top_cart::gba::cart::{
    CartScalars, Cartridge, VideoPakState, ereader::ReaderState, sensors::SensorState,
};
use top_gb_apu::AgbApu;
use top_gba::{
    dma::Dma,
    firmware::Firmware,
    log_ports::LogPortsState,
    sio::Sio,
    sound::{Sound, SoundState},
    timers::Timers,
};
use top_state::{
    Form, Get, MemBlock, Pod, Put, Scratch, Slot, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Schema, Visitor,
    },
    scalar_hash,
};
use top_time::Time;

use super::{
    BiosImage, CartInput, Gba, GbaBoot, GbaContent, GbaCut, GbaIdentity, GbaInput, GbaStateExt,
    MasterCycle, OWNER, System,
    board::{ARM, Board, Machine},
    cheats::Cheats,
    multiboot::GbaMultibootState,
    rtc::GbaRtc,
};

pub const GBA_MACHINE_TAG: [u8; 4] = *b"GBA1";
pub const GBA_BEHAVIOR_EPOCH: u32 = 8;
const BOARD: [u8; 4] = *b"GBAB";
const BOARD_VERSION: u16 = 6;
const DMA: [u8; 4] = *b"GBAD";
const TIMER: [u8; 4] = *b"GBAT";
const CHEATS: [u8; 4] = *b"GBAR";
const CHEATS_VERSION: u16 = 2;
const CART: [u8; 4] = <Cartridge as Stateful>::CHUNK;
const FIRMWARE: [u8; 4] = *b"GBAF";
const SERIAL: [u8; 4] = *b"GBAI";
const SERIAL_VERSION: u16 = 2;
/// Present only on boards with the Video Pak mapper, so other machines keep
/// their layout and identity.
const VIDEO_PAK: [u8; 4] = *b"GBAX";
const VIDEO_PAK_VERSION: u16 = 1;
pub(super) const READER: [u8; 4] = *b"GBAE";
const READER_VERSION: u16 = 1;
/// Present only on boards with sensors or a motor, for the same reason.
const SENSORS: [u8; 4] = *b"GBAN";
const SENSORS_VERSION: u16 = 1;
/// Present only on machines with a multiboot payload.
const MULTIBOOT: [u8; 4] = *b"GBAM";
const MULTIBOOT_VERSION: u16 = 1;
/// Present only on machines with the developer log ports.
const LOG_PORTS: [u8; 4] = *b"GBAL";
const LOG_PORTS_VERSION: u16 = 1;
/// Present only on boards with an S-3511A cartridge clock.
const RTC: [u8; 4] = *b"GBAK";
const RTC_VERSION: u16 = 1;

/// Field 2 was the video counter shell, field 4 the silent sample cursor.
#[derive(Clone, Copy, Pod)]
#[retired(2, 3, 4)]
struct BoardChunk {
    #[id(1)]
    board: Board,
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    cpu: GbaState,
    #[id(2)]
    board: BoardChunk,
    #[id(3)]
    dma: Dma,
    #[id(4)]
    timers: Timers,
    #[id(5)]
    ppu: AgbPpuState,
    #[id(6)]
    sound: SoundState,
    #[id(7)]
    psg: AgbApu,
    #[id(8)]
    cart: CartScalars,
    #[id(9)]
    firmware: Firmware,
    #[id(10)]
    pub(super) sio: Sio,
    #[id(11)]
    video_pak: Option<VideoPakState>,
    #[id(12)]
    cheats: Cheats,
    #[id(13)]
    reader: Option<ReaderState>,
    #[id(14)]
    sensors: Option<SensorState>,
    #[id(15)]
    multiboot: Option<GbaMultibootState>,
    #[id(16)]
    log_ports: Option<LogPortsState>,
    #[id(17)]
    rtc: Option<GbaRtc>,
}

/// The GBA File instances in stable order, including the shared CPU.
#[must_use]
pub fn gba_file_layouts() -> [([u8; 4], u16, u64); 11] {
    [
        (GbaCpu::CHUNK, GbaCpu::VERSION, file::layout::<GbaState>()),
        (BOARD, BOARD_VERSION, file::layout::<BoardChunk>()),
        (DMA, 1, file::layout::<Dma>()),
        (TIMER, 1, file::layout::<Timers>()),
        (
            AgbPpu::CHUNK,
            AgbPpu::VERSION,
            file::layout::<AgbPpuState>(),
        ),
        (Sound::CHUNK, Sound::VERSION, file::layout::<SoundState>()),
        (AgbApu::CHUNK, AgbApu::VERSION, file::layout::<AgbApu>()),
        (
            CART,
            <Cartridge as Stateful>::VERSION,
            file::layout::<CartScalars>(),
        ),
        (FIRMWARE, 1, file::layout::<Firmware>()),
        (SERIAL, SERIAL_VERSION, file::layout::<Sio>()),
        (CHEATS, CHEATS_VERSION, file::layout::<Cheats>()),
    ]
}

/// The optional mapper instance. It is outside [`layout_identity`] because the
/// board wiring already separates the machines that carry it.
#[must_use]
pub fn gba_video_pak_layout() -> ([u8; 4], u16, u64) {
    (
        VIDEO_PAK,
        VIDEO_PAK_VERSION,
        file::layout::<VideoPakState>(),
    )
}

/// The optional sensor instance, outside [`layout_identity`] like the mapper.
#[must_use]
pub fn gba_sensor_layout() -> ([u8; 4], u16, u64) {
    (SENSORS, SENSORS_VERSION, file::layout::<SensorState>())
}

/// Optional e-Reader instance, selected by the machine wiring.
#[must_use]
pub fn gba_ereader_layout() -> ([u8; 4], u16, u64) {
    (READER, READER_VERSION, file::layout::<ReaderState>())
}

/// The optional launch record of multiboot machines, outside
/// [`layout_identity`] like the mapper: their content already separates them.
#[must_use]
pub fn gba_multiboot_layout() -> ([u8; 4], u16, u64) {
    (
        MULTIBOOT,
        MULTIBOOT_VERSION,
        file::layout::<GbaMultibootState>(),
    )
}

/// Optional developer log ports, selected by the machine identity.
#[must_use]
pub fn gba_log_ports_layout() -> ([u8; 4], u16, u64) {
    (
        LOG_PORTS,
        LOG_PORTS_VERSION,
        file::layout::<LogPortsState>(),
    )
}

/// Optional S-3511A cartridge clock, present only on RTC-fitted boards.
#[must_use]
pub fn gba_rtc_layout() -> ([u8; 4], u16, u64) {
    (RTC, RTC_VERSION, file::layout::<GbaRtc>())
}

#[must_use]
pub fn layout_identity() -> [u8; 32] {
    let mut sha = Sha256::new();
    for (tag, version, digest) in gba_file_layouts() {
        sha.update(tag);
        sha.update(version.to_be_bytes());
        sha.update(digest.to_be_bytes());
    }
    sha.finalize().into()
}

impl Scalars {
    pub(super) const fn wire_due(&self, tick: u64) -> u64 {
        self.firmware.power.next(tick)
    }

    pub(super) const fn serial_paused(&self) -> bool {
        self.firmware.power.waiting()
    }

    pub(super) const fn tick(&self) -> u64 {
        self.board.board.tick
    }
}

impl Machine {
    pub(super) fn scalars(&self) -> Scalars {
        let mut ppu = AgbPpuState::default();
        self.devices.ppu.save_scalars(&mut ppu);
        let mut sound = SoundState::COLD;
        self.devices.sound.save_scalars(&mut sound);
        Scalars {
            sound,
            psg: *self.devices.sound.psg(),
            cpu: self.cpu.save_state(),
            board: BoardChunk { board: self.board },
            dma: self.dma,
            timers: self.timers,
            ppu,
            cart: self.devices.cart.scalars(),
            firmware: self.firmware,
            sio: self.devices.sio,
            video_pak: self.devices.cart.video_pak().copied(),
            cheats: self.cheats,
            reader: self.devices.cart.0.as_ref().and_then(|cart| cart.reader),
            sensors: self.devices.cart.sensors().copied(),
            multiboot: GbaMultibootState::of(&self.identity),
            log_ports: self.log_ports_state(),
            rtc: self.devices.cart.rtc().copied(),
        }
    }
}
impl Machine {
    fn log_ports_state(&self) -> Option<LogPortsState> {
        self.log_ports.as_ref().map(|ports| ports.state)
    }

    fn reader_state(&self) -> Option<ReaderState> {
        self.devices.cart.0.as_ref().and_then(|cart| cart.reader)
    }

    pub(super) fn describe_reader<W: Put>(&self, w: &mut W) {
        if self.reader_state().is_some() {
            descriptor::<ReaderState, W>(READER, READER_VERSION, w);
        }
    }

    pub(super) fn reader_wire_len(&self) -> usize {
        self.reader_state().map_or(0, |_| ReaderState::WIRE_LEN)
    }

    pub(super) fn get_reader<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        s.reader = self.reader_state();
        if let Some(reader) = &mut s.reader {
            reader.get(r)?;
        }
        Ok(())
    }

    pub(super) fn describe_sensors<W: Put>(&self, w: &mut W) {
        if self.devices.cart.sensors().is_some() {
            descriptor::<SensorState, W>(SENSORS, SENSORS_VERSION, w);
        }
    }

    pub(super) fn sensors_wire_len(&self) -> usize {
        self.devices
            .cart
            .sensors()
            .map_or(0, |_| SensorState::WIRE_LEN)
    }

    pub(super) fn get_sensors<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        s.sensors = self.devices.cart.sensors().copied();
        if let Some(sensors) = &mut s.sensors {
            sensors.get(r)?;
        }
        Ok(())
    }

    pub(super) fn describe_rtc<W: Put>(&self, w: &mut W) {
        if self.devices.cart.rtc().is_some() {
            descriptor::<GbaRtc, W>(RTC, RTC_VERSION, w);
        }
    }

    pub(super) fn rtc_wire_len(&self) -> usize {
        self.devices.cart.rtc().map_or(0, |_| GbaRtc::WIRE_LEN)
    }

    pub(super) fn get_rtc<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        s.rtc = self.devices.cart.rtc().copied();
        if let Some(rtc) = &mut s.rtc {
            rtc.get(r)?;
        }
        Ok(())
    }
}

impl Scalars {
    // The link composition keeps the base seat record byte-for-byte: the
    // optional reader, sensor and RTC records follow it only on their boards.
    // The multiboot record is fixed by each seat's identity and stays out of
    // it, and linked machines refuse the log ports.
    pub(super) const LINK_BASE_LEN: usize = Self::WIRE_LEN
        - <Option<ReaderState>>::WIRE_LEN
        - <Option<SensorState>>::WIRE_LEN
        - <Option<GbaMultibootState>>::WIRE_LEN
        - <Option<LogPortsState>>::WIRE_LEN
        - <Option<GbaRtc>>::WIRE_LEN;

    pub(super) fn put_link<W: Put>(&self, w: &mut W) {
        self.cpu.put(w);
        self.board.put(w);
        self.dma.put(w);
        self.timers.put(w);
        self.ppu.put(w);
        self.sound.put(w);
        self.psg.put(w);
        self.cart.put(w);
        self.firmware.put(w);
        self.sio.put(w);
        self.video_pak.put(w);
        self.cheats.put(w);
        self.put_reader(w);
        self.put_sensors(w);
        self.put_rtc(w);
    }

    pub(super) fn get_link<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.cpu.get(r)?;
        self.board.get(r)?;
        self.dma.get(r)?;
        self.timers.get(r)?;
        self.ppu.get(r)?;
        self.sound.get(r)?;
        self.psg.get(r)?;
        self.cart.get(r)?;
        self.firmware.get(r)?;
        self.sio.get(r)?;
        self.video_pak.get(r)?;
        self.cheats.get(r)
    }

    fn put_reader<W: Put>(&self, w: &mut W) {
        if let Some(reader) = &self.reader {
            reader.put(w);
        }
    }

    fn put_sensors<W: Put>(&self, w: &mut W) {
        if let Some(sensors) = &self.sensors {
            sensors.put(w);
        }
    }

    fn put_rtc<W: Put>(&self, w: &mut W) {
        if let Some(rtc) = &self.rtc {
            rtc.put(w);
        }
    }
}

fn file_identity<T>(
    identity: GbaIdentity,
    fingerprint: &[u8; 16],
    f: impl FnOnce(&Identity<'_>) -> T,
) -> T {
    let bios = match identity.boot {
        GbaBoot::StockIntro(hash)
        | GbaBoot::OpenIntro(hash)
        | GbaBoot::DirectCart {
            vectors: BiosImage::Stock(hash) | BiosImage::Open(hash),
            ..
        }
        | GbaBoot::DirectMultiboot {
            vectors: BiosImage::Stock(hash) | BiosImage::Open(hash),
            ..
        } => hash,
    };
    let mut images = [
        file::Medium {
            hash: bios,
            len: 0x4000,
        },
        file::Medium {
            hash: [0; 32],
            len: 0,
        },
    ];
    let count =
        if let GbaContent::Cartridge(media) | GbaContent::Multiboot(media) = identity.content {
            images[1] = file::Medium {
                hash: media.sha256,
                len: media.len,
            };
            2
        } else {
            1
        };
    f(&Identity {
        major: 1,
        release: GBA_BEHAVIOR_EPOCH,
        power: file::PowerOn {
            seed: 0,
            profile: file::FillProfile::Zeros,
        },
        fields: &[
            IdentityField {
                name: "Machine",
                bytes: &GBA_MACHINE_TAG,
            },
            IdentityField {
                name: "GBA board and media",
                bytes: fingerprint,
            },
            IdentityField {
                name: "GBA schema",
                bytes: &identity.schema_sha256,
            },
        ],
        manifest: &images[..count],
    })
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = GbaIdentity;
    const CHUNK: [u8; 4] = BOARD;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &GbaIdentity {
        &self.identity
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.cpu.load_scalars(&src.cpu);
        self.board = src.board.board;
        self.firmware = src.firmware;
        self.devices.ppu.load_scalars(&src.ppu);
        self.devices.sio = src.sio;
        self.devices.sound.load_scalars(&src.sound);
        self.devices.sound.psg_mut().load_scalars(&src.psg);
        self.dma = src.dma;
        self.timers = src.timers;
        self.devices.cart.load_scalars(&src.cart);
        if let Some(mapper) = &src.video_pak {
            self.devices.cart.load_video_pak(mapper);
        }
        if let Some(cart) = &mut self.devices.cart.0 {
            cart.reader = src.reader;
        }
        if let Some(sensors) = &src.sensors {
            self.devices.cart.load_sensors(sensors);
        }
        self.devices.cart.load_rtc(src.rtc);
        if let (Some(ports), Some(state)) = (&mut self.log_ports, src.log_ports) {
            ports.state = state;
            ports.discard();
        }
        self.cheats = src.cheats;
        if let Some(cart) = &mut self.devices.cart.0 {
            cart.install_overlay(self.cheats.active.rom_patches());
        }
        self.mutation_admitted = false;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.ewram);
        f(&self.iwram);
        // Blocks stay in ascending (path, key) order: GBAB, cartridge backing, GBAV.
        self.devices.cart.blocks(&mut f);
        self.devices.ppu.blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.ewram);
        f(&mut self.iwram);
        self.devices.cart.blocks_mut(&mut f);
        self.devices.ppu.blocks_mut(f);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        top_state::describe_instance::<GbaCpu, W>(GbaCpu::CHUNK, w);
        descriptor::<BoardChunk, W>(BOARD, BOARD_VERSION, w);
        descriptor::<Dma, W>(DMA, 1, w);
        descriptor::<Timers, W>(TIMER, 1, w);
        top_state::describe_instance::<AgbPpu, W>(AgbPpu::CHUNK, w);
        top_state::describe_instance::<Sound, W>(Sound::CHUNK, w);
        top_state::describe_instance::<AgbApu, W>(AgbApu::CHUNK, w);
        descriptor::<CartScalars, W>(CART, <Cartridge as Stateful>::VERSION, w);
        descriptor::<Firmware, W>(FIRMWARE, 1, w);
        descriptor::<Sio, W>(SERIAL, SERIAL_VERSION, w);
        descriptor::<Cheats, W>(CHEATS, CHEATS_VERSION, w);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        if self.devices.cart.video_pak().is_some() {
            descriptor::<VideoPakState, W>(VIDEO_PAK, VIDEO_PAK_VERSION, w);
        }
        self.describe_reader(w);
        self.describe_sensors(w);
        self.describe_rtc(w);
        if GbaMultibootState::of(&self.identity).is_some() {
            descriptor::<GbaMultibootState, W>(MULTIBOOT, MULTIBOOT_VERSION, w);
        }
        if self.log_ports.is_some() {
            descriptor::<LogPortsState, W>(LOG_PORTS, LOG_PORTS_VERSION, w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        let base = Scalars::WIRE_LEN
            - <Option<VideoPakState>>::WIRE_LEN
            - <Option<ReaderState>>::WIRE_LEN
            - <Option<SensorState>>::WIRE_LEN
            - <Option<GbaMultibootState>>::WIRE_LEN
            - <Option<LogPortsState>>::WIRE_LEN
            - <Option<GbaRtc>>::WIRE_LEN;
        base + self
            .devices
            .cart
            .video_pak()
            .map_or(0, |_| VideoPakState::WIRE_LEN)
            + self.reader_wire_len()
            + self.sensors_wire_len()
            + self.rtc_wire_len()
            + GbaMultibootState::of(&self.identity).map_or(0, |_| GbaMultibootState::WIRE_LEN)
            + self
                .log_ports
                .as_ref()
                .map_or(0, |_| LogPortsState::WIRE_LEN)
    }

    fn put_positional<W: Put>(&self, s: &Scalars, w: &mut W) {
        s.cpu.put(w);
        s.board.put(w);
        s.dma.put(w);
        s.timers.put(w);
        s.ppu.put(w);
        s.sound.put(w);
        s.psg.put(w);
        s.cart.put(w);
        s.firmware.put(w);
        s.sio.put(w);
        s.cheats.put(w);
        if let Some(mapper) = &s.video_pak {
            mapper.put(w);
        }
        s.put_reader(w);
        s.put_sensors(w);
        s.put_rtc(w);
        if let Some(launch) = &s.multiboot {
            launch.put(w);
        }
        if let Some(ports) = &s.log_ports {
            ports.put(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        s.cpu.get(r)?;
        s.board.get(r)?;
        s.dma.get(r)?;
        s.timers.get(r)?;
        s.ppu.get(r)?;
        s.sound.get(r)?;
        s.psg.get(r)?;
        s.cart.get(r)?;
        s.firmware.get(r)?;
        s.sio.get(r)?;
        s.cheats.get(r)?;
        s.video_pak = self.devices.cart.video_pak().copied();
        if let Some(mapper) = &mut s.video_pak {
            mapper.get(r)?;
        }
        self.get_reader(s, r)?;
        self.get_sensors(s, r)?;
        self.get_rtc(s, r)?;
        s.multiboot = GbaMultibootState::of(&self.identity);
        if let Some(launch) = &mut s.multiboot {
            launch.get(r)?;
        }
        s.log_ports = self.log_ports_state();
        if let Some(ports) = &mut s.log_ports {
            ports.get(r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        f(
            GbaCpu::CHUNK,
            GbaCpu::CHUNK,
            scalar_hash(GbaCpu::CHUNK, GbaCpu::CHUNK, &s.cpu),
        );
        f(BOARD, BOARD, scalar_hash(BOARD, BOARD, &s.board));
        f(DMA, DMA, scalar_hash(DMA, DMA, &s.dma));
        f(TIMER, TIMER, scalar_hash(TIMER, TIMER, &s.timers));
        let video = AgbPpu::CHUNK;
        f(video, video, scalar_hash(video, video, &s.ppu));
        f(
            Sound::CHUNK,
            Sound::CHUNK,
            scalar_hash(Sound::CHUNK, Sound::CHUNK, &s.sound),
        );
        f(
            AgbApu::CHUNK,
            AgbApu::CHUNK,
            scalar_hash(AgbApu::CHUNK, AgbApu::CHUNK, &s.psg),
        );
        f(CART, CART, scalar_hash(CART, CART, &s.cart));
        f(
            FIRMWARE,
            FIRMWARE,
            scalar_hash(FIRMWARE, FIRMWARE, &s.firmware),
        );
        f(SERIAL, SERIAL, scalar_hash(SERIAL, SERIAL, &s.sio));
        f(CHEATS, CHEATS, scalar_hash(CHEATS, CHEATS, &s.cheats));
        if let Some(reader) = &s.reader {
            f(READER, READER, scalar_hash(READER, READER, reader));
        }
        if let Some(mapper) = &s.video_pak {
            f(
                VIDEO_PAK,
                VIDEO_PAK,
                scalar_hash(VIDEO_PAK, VIDEO_PAK, mapper),
            );
        }
        if let Some(sensors) = &s.sensors {
            f(SENSORS, SENSORS, scalar_hash(SENSORS, SENSORS, sensors));
        }
        if let Some(rtc) = &s.rtc {
            f(RTC, RTC, scalar_hash(RTC, RTC, rtc));
        }
        if let Some(launch) = &s.multiboot {
            f(
                MULTIBOOT,
                MULTIBOOT,
                scalar_hash(MULTIBOOT, MULTIBOOT, launch),
            );
        }
        if let Some(ports) = &s.log_ports {
            f(
                LOG_PORTS,
                LOG_PORTS,
                scalar_hash(LOG_PORTS, LOG_PORTS, ports),
            );
        }
    }

    fn validate(s: &Scalars, config: &GbaIdentity) -> Result<(), StateError> {
        GbaCpu::validate(&s.cpu, &ARM)?;
        AgbPpu::validate(&s.ppu, &())?;
        Sound::validate(&s.sound, &())?;
        AgbApu::validate(&s.psg, &())?;
        s.cart.validate(config.save_hardware)?;
        if s.multiboot != GbaMultibootState::of(config) {
            return Err(StateError::InvalidScalar);
        }
        if !s.cheats.valid(config, s.video_pak.is_some())
            || s.reader.is_some_and(|reader| !reader.valid())
            || s.video_pak.is_some_and(|mapper| !mapper.valid())
            || s.sensors.is_some_and(|sensors| !sensors.valid())
            || s.rtc.is_some_and(|rtc| !rtc.valid_state())
            || s.log_ports.is_some_and(|ports| !ports.valid())
        {
            return Err(StateError::InvalidScalar);
        }
        if !matches!(config.content, GbaContent::Cartridge(_))
            && s.cart != CartScalars::empty_slot()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_attachments(&self, s: &Scalars) -> Result<(), StateError> {
        if s.reader.is_some() != self.reader_state().is_some()
            || s.sensors.is_some() != self.devices.cart.sensors().is_some()
            || s.rtc.is_some() != self.devices.cart.rtc().is_some()
        {
            return Err(StateError::InvalidScalar);
        }
        let scheduled = s.board.board.inputs.iter().flatten().filter_map(|input| {
            match GbaInput::from_record(input.record) {
                Some(GbaInput::Cartridge(CartInput::CardScan(card))) => Some(card),
                _ => None,
            }
        });
        let Some(reader) = &s.reader else {
            return if scheduled.count() == 0 {
                Ok(())
            } else {
                Err(StateError::InvalidScalar)
            };
        };
        let cart = self
            .devices
            .cart
            .0
            .as_ref()
            .ok_or(StateError::InvalidScalar)?;
        if scheduled.clone().count() + reader.queued() > super::cart::ereader::QUEUE
            || scheduled
                .chain(reader.cards())
                .any(|card| cart.card(card).is_none())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, config: &GbaIdentity, cut: Time) -> Result<(), StateError> {
        let cut = GbaCut::try_from(cut).map_err(|_| StateError::InvalidScalar)?;
        Self::validate(s, config)?;
        let b = &s.board.board;
        let mut cpu = GbaCpu::new(ARM, 0);
        cpu.restore_state(&s.cpu)?;
        if !Self::valid_board(b, &s.dma, &s.timers, &cpu, cut, s.firmware.power)
            || !s.ppu.matches_board_cycle(MasterCycle(b.tick))
            || s.ppu.capture_armed() != s.dma.capture_armed()
            || !s.sio.valid(b.tick)
            || !s.sound.valid_at(b.tick, cut.edge(), s.firmware.power)
            || s.cart.deadline().is_some_and(|due| due < cut)
            || s.rtc.is_some_and(|rtc| !rtc.valid(cut))
            || s.cheats
                .pending
                .is_some_and(|pending| pending.at != cut.edge() || cut.edge() == u64::MAX)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

fn descriptor<T: Pod, W: Put>(tag: [u8; 4], version: u16, w: &mut W) {
    w.put(&tag);
    w.put(&tag);
    version.put(w);
    T::describe(w);
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        instance(v, GbaCpu::CHUNK, GbaCpu::VERSION, &mut s.cpu)?;
        instance(v, BOARD, BOARD_VERSION, &mut s.board)?;
        instance(v, DMA, 1, &mut s.dma)?;
        if let Some(reader) = &mut s.reader {
            instance(v, READER, READER_VERSION, reader)?;
        }
        instance(v, TIMER, 1, &mut s.timers)?;
        v.instance(AgbPpu::CHUNK, &AgbPpu::SCHEMA, &mut s.ppu)?;
        instance(v, Sound::CHUNK, Sound::VERSION, &mut s.sound)?;
        instance(v, AgbApu::CHUNK, AgbApu::VERSION, &mut s.psg)?;
        instance(v, CART, <Cartridge as Stateful>::VERSION, &mut s.cart)?;
        instance(v, FIRMWARE, 1, &mut s.firmware)?;
        instance(v, SERIAL, SERIAL_VERSION, &mut s.sio)?;
        instance(v, CHEATS, CHEATS_VERSION, &mut s.cheats)?;
        if let Some(mapper) = &mut s.video_pak {
            instance(v, VIDEO_PAK, VIDEO_PAK_VERSION, mapper)?;
        }
        if let Some(sensors) = &mut s.sensors {
            instance(v, SENSORS, SENSORS_VERSION, sensors)?;
        }
        if let Some(rtc) = &mut s.rtc {
            instance(v, RTC, RTC_VERSION, rtc)?;
        }
        if let Some(launch) = &mut s.multiboot {
            instance(v, MULTIBOOT, MULTIBOOT_VERSION, launch)?;
        }
        if let Some(ports) = &mut s.log_ports {
            instance(v, LOG_PORTS, LOG_PORTS_VERSION, ports)?;
        }
        Ok(())
    }
}

fn instance<T: Pod, V: Visitor>(
    visitor: &mut V,
    tag: [u8; 4],
    version: u16,
    state: &mut T,
) -> Result<(), Error> {
    visitor.instance(
        tag,
        &Schema {
            tag,
            version,
            previous: None,
        },
        state,
    )
}

pub type GbaSlot = Slot<Machine>;
pub type GbaStateScratch = Scratch<Machine>;

impl GbaStateExt for System<Gba> {
    fn gba_slot(&self) -> GbaSlot {
        Slot::new(self.state(), self.machine().scalars())
    }

    fn gba_state_scratch(&self) -> GbaStateScratch {
        Scratch::new(self.machine().scalars())
    }

    fn save_gba_slot(&mut self, slot: &mut GbaSlot) -> Result<(), StateError> {
        self.save(slot)
    }

    fn load_gba_slot(&mut self, slot: &mut GbaSlot) -> Result<(), StateError> {
        self.load(slot)
    }

    fn gba_positional_size(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn save_gba_positional(
        &self,
        out: &mut [u8],
        scratch: &mut GbaStateScratch,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn load_gba_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut GbaStateScratch,
    ) -> Result<(), StateError> {
        if bytes.len() != self.gba_positional_size() {
            return Err(StateError::Envelope);
        }
        self.access(&OWNER).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                bytes,
                scratch,
                Machine::validate_cut,
            )
        })
    }

    fn gba_file_requirements(
        &self,
        scratch: &mut GbaStateScratch,
    ) -> Result<(usize, usize), Error> {
        file_identity(self.machine().identity, &self.machine().fingerprint, |id| {
            file::buffer_requirements(self.state(), id, scratch)
        })
    }

    fn save_gba_file(&self, out: &mut [u8], scratch: &mut GbaStateScratch) -> Result<usize, Error> {
        file_identity(self.machine().identity, &self.machine().fingerprint, |id| {
            file::encode(self.state(), id, out, scratch)
        })
    }

    fn load_gba_file(
        &mut self,
        bytes: &[u8],
        scratch: &mut GbaStateScratch,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error> {
        // The small identity records are copied separately so the decoder
        // can stage values through the mutable machine.
        let identity = self.machine().identity;
        let fingerprint = self.machine().fingerprint;
        self.access(&OWNER).replace_state(|machine| {
            file_identity(identity, &fingerprint, |id| {
                file::decode(machine, id, bytes, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
