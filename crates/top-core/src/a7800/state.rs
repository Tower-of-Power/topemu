// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 board continuations and immutable launch identity (ADR-0038).

use alloc::{vec, vec::Vec};

use sha2::{Digest, Sha256};
use top_6502::{Cpu, Direction, Lines, Registers, Sally, Snapshot};
use top_a2600::cart::{
    Geometry as CompatGeometry, Latches as CompatLatches, Scheme as CompatScheme,
};
use top_a7800::{
    audio::Mixer,
    bios::Bios,
    board::{Tia, maria_region},
    bupchip::{self, BupChip, Music},
    cart::{self, CART_PATH},
    decode::{Control, Decode},
    eeprom::{self, Serial},
    expansion::{HSC_PATH, HighScore, XM_PATH, Xm, XmState},
    ports::{Ports, jack_time},
    sound::ConnectorSound,
    video::FrameEnd,
};
use top_cart::a7800::{
    Controller, Window,
    mapper::{self, Latches},
};
use top_maria::{DmaBus, LINE_CELLS, Maria};
use top_pokey::PokeyState;
use top_state::{
    Form, Get, MemBlock, MemId, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{A7800Timebase, Time};

use super::{
    A7800, A7800StateExt, A7800TimingProfile, BusMaster, Config, FRAME_CUT_REVISION, MACHINE_TAG,
    Machine, POLICY, POSITIONAL_REVISION, System, TIE_REVISION, owner,
    slots::{BoardState, CpuWait},
};

pub(super) const BOARD_PATH: [u8; 4] = [0; 4];
pub(super) const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const MARIA_PATH: [u8; 4] = [2, 0, 0, 0];
const TIA_PATH: [u8; 4] = [3, 0, 0, 0];
pub(super) const RIOT_PATH: [u8; 4] = [4, 0, 0, 0];
const EEPROM_PATH: [u8; 4] = eeprom::PATH;
const IO_PATH: [u8; 4] = [6, 0, 0, 0];
const COMPAT_PATH: [u8; 4] = [CART_PATH[0], 3, 0, 0];
const AUDIO_PATH: [u8; 4] = [10, 0, 0, 0];
const POKEY_PATHS: [[u8; 4]; 2] = [[CART_PATH[0], 1, 0, 0], [CART_PATH[0], 2, 0, 0]];
const POKEY_SCHEMA: Schema<PokeyState> = Schema {
    tag: *b"A7PK",
    version: 1,
    previous: None,
};

const COMPAT_SCHEMA: Schema<CompatLatches> = Schema {
    tag: *b"A7AC",
    version: 1,
    previous: None,
};

const HSC_SCHEMA: Schema<u8> = Schema {
    tag: *b"A7EX",
    version: 1,
    previous: None,
};

const XM_SCHEMA: Schema<XmState> = Schema {
    tag: *b"A7XM",
    version: 1,
    previous: None,
};

pub(super) const LINE_RAM: MemId = MemId {
    path: MARIA_PATH,
    key: 1,
};

pub struct Parameters {
    pub(super) timebase: A7800Timebase,
    config: Config,
    /// BIOS, cartridge, then the fitted HSC firmware and `BupChip` music.
    media: Vec<Medium>,
    bupchip: bool,
    initial_hsc: Option<[u8; 40]>,
    initial_battery: [u8; 40],
    initial_eeprom: [u8; 40],
    compat_cart: Option<(CompatScheme, CompatGeometry)>,
}

impl Parameters {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        config: Config,
        bios: &Bios,
        payload: &[u8],
        battery: Option<&[u8]>,
        hsc: Option<&HighScore>,
        eeprom: Option<&[u8]>,
        music: Option<&Music>,
        compat_cart: Option<(CompatScheme, CompatGeometry)>,
    ) -> Self {
        let medium = |bytes: &[u8]| Medium {
            hash: Sha256::digest(bytes).into(),
            len: bytes.len() as u64,
        };
        let mut media = vec![medium(bios.bytes()), medium(payload)];
        media.extend(
            hsc.and_then(HighScore::rom)
                .filter(|rom| !rom.is_empty())
                .map(medium),
        );
        media.extend(music.map(|music| {
            let (hash, len) = music.identity();
            Medium { hash, len }
        }));
        Self {
            timebase: A7800Timebase::new(config.timing()),
            config,
            compat_cart,
            media,
            bupchip: music.is_some(),
            initial_battery: battery.map_or([0; 40], durable_identity),
            initial_eeprom: eeprom.map_or([0; 40], durable_identity),
            initial_hsc: hsc.map(|hsc| durable_identity(hsc.sram.bytes())),
        }
    }

    pub(super) fn power(&self) -> PowerOn {
        self.config.power()
    }

    /// Whether the save memory was fitted at power-on.
    fn eeprom_slot(&self) -> bool {
        self.config.cartridge.controllers[1] == Controller::AtariVox
    }

    fn hardware(&self) -> [u8; 6] {
        let region = match self.config.timing() {
            A7800TimingProfile::Ntsc => 0,
            A7800TimingProfile::Pal => 1,
        };
        [
            super::REFERENCE_DOMAIN as u8,
            region,
            u8::from(self.config.left_difficulty_a),
            u8::from(self.config.right_difficulty_a),
            u8::from(self.compat_cart.is_some()),
            self.compat_cart.map_or(0, |(scheme, _)| scheme as u8),
        ]
    }

    fn cartridge_hardware(&self) -> [u8; 15] {
        let cart = self.config.cartridge;
        let mut bytes = [
            cart.mapper as u8,
            0, // Low-window selection.
            0, // RAM decode.
            0,
            0,
            0,
            0, // Physical RAM capacity.
            0, // Battery backing.
            u8::from(cart.bankset),
            cart.pokey as u8,
            u8::from(cart.ym2151),
            u8::from(cart.irq.pokey_1)
                | (u8::from(cart.irq.pokey_2) << 1)
                | (u8::from(cart.irq.ym2151) << 2),
            cart.expansion as u8,
            cart.controllers[0] as u8,
            cart.controllers[1] as u8,
        ];
        bytes[1] = match cart.window {
            Window::Unclaimed => 0,
            Window::ExRom => 1,
            Window::ExFix => 2,
            Window::Ram(ram) => {
                bytes[2] = ram.decode as u8;
                bytes[3..7].copy_from_slice(&ram.capacity.to_le_bytes());
                bytes[7] = u8::from(ram.battery);
                3
            }
        };
        bytes
    }

    fn valid_cart_latches(&self, latches: Latches) -> bool {
        let len = usize::try_from(self.media[1].len).unwrap_or_default();
        cart::scheme(self.config.cartridge)
            .is_some_and(|scheme| mapper::valid_latches(scheme, len, latches))
    }

    pub(super) fn fingerprint(&self) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(POLICY);
        hash.update(TIE_REVISION.to_le_bytes());
        hash.update(POSITIONAL_REVISION.to_le_bytes());
        hash.update(FRAME_CUT_REVISION.to_le_bytes());
        hash.update(self.hardware());
        hash.update(self.cartridge_hardware());
        hash.update(self.initial_battery);
        hash.update(self.initial_eeprom);
        hash.update(self.config.seed.to_le_bytes());
        if let Some(initial_hsc) = self.initial_hsc {
            hash.update(initial_hsc);
        }
        for medium in &self.media {
            hash.update(medium.hash);
            hash.update(medium.len.to_le_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        fingerprint
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let fields = [
            IdentityField {
                name: "machine",
                bytes: &MACHINE_TAG,
            },
            IdentityField {
                name: "board policy",
                bytes: POLICY,
            },
            IdentityField {
                name: "hardware",
                bytes: &self.hardware(),
            },
            IdentityField {
                name: "cartridge hardware",
                bytes: &self.cartridge_hardware(),
            },
            IdentityField {
                name: "initial cartridge battery",
                bytes: &self.initial_battery,
            },
            IdentityField {
                name: "initial controller EEPROM",
                bytes: &self.initial_eeprom,
            },
            IdentityField {
                name: "initial HSC SRAM",
                bytes: self
                    .initial_hsc
                    .as_ref()
                    .map_or(&[][..], |bytes| bytes.as_slice()),
            },
        ];
        f(&Identity {
            major: 0,
            release: 1,
            power: self.power(),
            fields: &fields[..6 + usize::from(self.initial_hsc.is_some())],
            manifest: &self.media,
        })
    }

    fn copy_identity(&self) -> Self {
        Self {
            timebase: self.timebase,
            config: self.config,
            compat_cart: self.compat_cart,
            initial_battery: self.initial_battery,
            initial_eeprom: self.initial_eeprom,
            initial_hsc: self.initial_hsc,
            bupchip: self.bupchip,
            media: self
                .media
                .iter()
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .collect(),
        }
    }
}

fn durable_identity(bytes: &[u8]) -> [u8; 40] {
    let mut identity = [0; 40];
    identity[..8].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
    identity[8..].copy_from_slice(&Sha256::digest(bytes));
    identity
}

#[derive(Clone, Copy, Pod)]
struct Board {
    #[id(1)]
    calendar: BoardState,
    #[id(2)]
    control: Control,
    #[id(3)]
    residue: u8,
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: Board,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    maria: Maria,
    #[id(4)]
    tia: Tia,
    #[id(5)]
    riot: top_riot::Registers,
    #[id(6)]
    ports: Ports,
    #[id(7)]
    mixer: Mixer,
    #[id(8)]
    cart_latches: Latches,
    #[id(9)]
    pokeys: [Option<PokeyState>; 2],
    #[id(10)]
    hsc: u8,
    #[id(11)]
    serial: Serial,
    #[id(12)]
    xm: Option<XmState>,
    #[id(13)]
    compat_cart: Option<CompatLatches>,
    #[id(14)]
    bupchip: Option<bupchip::State>,
}

// Single instance list for File traversal, Positional descriptors and scalar
// hashes. Immutable ROM is bound by the media identity.
macro_rules! instances {
    ($action:ident $(, $arg:ident)*) => {
        $action! {
            ($($arg),*);
            board: Board, BOARD_PATH, b"A7BD", 4;
            cpu: Snapshot, CPU_PATH, b"A7CP", 1;
            maria: Maria, MARIA_PATH, b"A7MA", 1;
            tia: Tia, TIA_PATH, b"A7TI", 2;
            riot: top_riot::Registers, RIOT_PATH, b"A7RI", 1;
            ports: Ports, IO_PATH, b"A7IO", 3;
            mixer: Mixer, AUDIO_PATH, b"A7AU", 1;
            cart_latches: Latches, CART_PATH, b"A7CT", 2 => migrate_cart_v1;
            serial: Serial, EEPROM_PATH, b"A7EX", 2;
        }
    };
}

// Positional scalars of every board, in the order of `Scalars`. The BupChip
// follows only where it is fitted, so other boards keep their wire form.
macro_rules! always_present {
    (put $s:ident $w:ident: $($field:ident)*) => { $($s.$field.put($w);)* };
    (get $s:ident $r:ident: $($field:ident)*) => { $($s.$field.get($r)?;)* };
    ($action:ident $s:ident $io:ident) => {
        always_present!($action $s $io:
            board cpu maria tia riot ports mixer cart_latches pokeys hsc serial xm compat_cart)
    };
}

macro_rules! describe {
    (($w:ident); $($field:ident: $ty:path, $path:ident, $tag:literal, $version:literal $(=> $migration:path)?;)*) => {{
        $(
            $w.put(&$path);
            $w.put($tag);
            let version: u16 = $version;
            version.put($w);
            <$ty>::describe($w);
        )*
    }};
}

macro_rules! hashes {
    (($s:ident, $f:ident); $($field:ident: $ty:path, $path:ident, $tag:literal, $version:literal $(=> $migration:path)?;)*) => {{
        $($f($path, *$tag, top_state::scalar_hash($path, *$tag, &$s.$field));)*
    }};
}

macro_rules! visit {
    (($s:ident, $v:ident); $($field:ident: $ty:path, $path:ident, $tag:literal, $version:literal $(=> $migration:path)?;)*) => {{
        $($v.instance(
            $path,
            &Schema { tag: *$tag, version: $version, previous: visit!(@previous $($migration)?) },
            &mut $s.$field,
        )?;)*
        Ok::<(), Error>(())
    }};
    (@previous) => { None };
    (@previous $migration:path) => { Some($migration) };
}

macro_rules! layouts {
    ((); $($field:ident: $ty:path, $path:ident, $tag:literal, $version:literal $(=> $migration:path)?;)*) => {
        [$((*$tag, $version, file::layout::<$ty>())),*]
    };
}

fn migrate_cart_v1(prior: file::Prior<'_>, latches: &mut Latches) -> Result<(), Error> {
    let mut bank = 0_u8;
    prior.decode(
        &Schema {
            tag: *b"A7CT",
            version: 1,
            previous: None,
        },
        &mut bank,
    )?;
    *latches = [bank, 0, 0, 0, 0, 0, 0];
    Ok(())
}

/// Current File chunk tags, versions and layout digests, in instance order.
#[must_use]
pub fn a7800_file_layouts() -> [([u8; 4], u16, u64); 14] {
    let [board, cpu, maria, tia, riot, io, audio, cart, serial] = instances!(layouts);
    [
        board,
        cpu,
        maria,
        tia,
        riot,
        io,
        audio,
        cart,
        serial,
        (
            POKEY_SCHEMA.tag,
            POKEY_SCHEMA.version,
            file::layout::<PokeyState>(),
        ),
        (HSC_SCHEMA.tag, HSC_SCHEMA.version, file::layout::<u8>()),
        (XM_SCHEMA.tag, XM_SCHEMA.version, file::layout::<XmState>()),
        (
            COMPAT_SCHEMA.tag,
            COMPAT_SCHEMA.version,
            file::layout::<CompatLatches>(),
        ),
        (
            bupchip::CHUNK.tag,
            bupchip::CHUNK.version,
            file::layout::<bupchip::State>(),
        ),
    ]
}

impl Machine {
    pub(super) fn scalars(&self) -> Scalars {
        Scalars {
            board: Board {
                calendar: self.board,
                control: self.bus.control,
                residue: self.bus.residue,
            },
            cpu: self.cpu.snapshot(),
            maria: self.maria,
            tia: self.bus.tia,
            riot: self.bus.riot.registers,
            ports: self.bus.ports,
            mixer: self.mixer,
            cart_latches: self.bus.cart.latches(),
            pokeys: self.bus.sound.snapshot(),
            serial: self.bus.serial,
            compat_cart: self.bus.compat_cart.as_ref().map(|cart| cart.latches),
            hsc: u8::from(self.bus.hsc.is_some()),
            xm: self.bus.xm.as_deref().map(Xm::snapshot),
            bupchip: self.bus.bupchip.as_deref().map(BupChip::snapshot),
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = *b"A7BD";
    const VERSION: u16 = 4;

    fn config(&self) -> &Parameters {
        &self.parameters
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.board = s.board.calendar;
        self.bus.control = s.board.control;
        self.bus.residue = s.board.residue;
        self.cpu.load_scalars(&s.cpu);
        self.maria = s.maria;
        self.bus.tia = s.tia;
        self.bus.riot.registers = s.riot;
        self.bus.ports = s.ports;
        self.bus.serial = s.serial;
        self.mixer = s.mixer;
        self.bus.sound.restore(&s.pokeys);
        self.bus.cart.restore_latches(s.cart_latches);
        if let (Some(xm), Some(state)) = (&mut self.bus.xm, &s.xm) {
            xm.restore(state);
        }
        if let (Some(chip), Some(state)) = (&mut self.bus.bupchip, &s.bupchip) {
            chip.restore(state);
        }
        if let (Some(cart), Some(latches)) = (&mut self.bus.compat_cart, &s.compat_cart) {
            cart.restore(latches);
        }
    }

    fn validate(s: &Scalars, parameters: &Parameters) -> Result<(), StateError> {
        Cpu::<Sally>::validate(&s.cpu, &())?;
        ConnectorSound::validate(&s.pokeys, parameters.config.cartridge.pokey)?;
        if s.xm.is_some()
            != matches!(
                parameters.config.cartridge.expansion,
                top_cart::a7800::Expansion::Xm
            )
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(xm) = &s.xm {
            xm.validate()?;
        }
        if s.bupchip.is_some() != parameters.bupchip
            || s.bupchip.as_ref().is_some_and(|chip| !chip.valid())
        {
            return Err(StateError::InvalidScalar);
        }
        let control = s.board.control;
        let mut maria = s.maria;
        maria.set_board_enabled(control.dma_allowed());
        let valid_compat = match (s.compat_cart, parameters.compat_cart) {
            (None, None) => true,
            (Some(latches), Some((scheme, geometry))) => latches.valid(scheme, geometry),
            _ => false,
        };
        if !valid_compat
            || s.hsc != u8::from(parameters.initial_hsc.is_some())
            || !valid_control(control)
            || maria != s.maria
            || maria.region() != maria_region(parameters.config.timing())
            || !maria.valid(&[[0; LINE_CELLS]; 2])
            || !s.riot.valid()
            || !s.tia.audio.valid()
            || !s.tia.video.valid_with_sync_origin(control.fallback())
            || !s.tia.trigger.valid(s.tia.video.timing.vblank_pins())
            || s.tia.trigger.levels(0) != s.ports.trigger_pins(s.riot, control.tia_video())
            || s.tia.pending.is_some_and(|[register, _]| {
                register > 0x3f
                    || !control.fallback()
                        && register != 1
                        && !top_tia::audio::Audio::decodes(register)
            })
            || !s.ports.valid(
                parameters.eeprom_slot(),
                s.riot.port_a_outputs(),
                s.tia.video.timing.vblank_pins() & 0x80 != 0,
                u64::MAX,
            )
            || !s.valid_serial(parameters, u64::MAX)
            || !parameters.valid_cart_latches(s.cart_latches)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, parameters: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, parameters)?;
        let partial = s.maria.dma_bus() == DmaBus::Granted;
        let consumed_through = cut.edge.saturating_add(u64::from(partial));
        if !A7800Timebase::is_live(cut)
            || s.maria.next_dot() != consumed_through.div_ceil(A7800Timebase::MARIA_DOT)
            || !s.mixer.valid(
                parameters.timebase.ticks_per_second(),
                cut.edge,
                consumed_through,
                s.tia.audio.level(),
                u8::from(s.pokeys[0].is_some())
                    + u8::from(s.pokeys[1].is_some())
                    + u8::from(s.xm.is_some()),
                u8::from(s.xm.is_some()) + u8::from(s.bupchip.is_some()),
            )
            || s.bupchip
                .as_ref()
                .is_some_and(|chip| !chip.valid_clock(s.mixer.index))
            || u64::from(s.tia.audio.phase())
                != consumed_through.div_ceil(A7800Timebase::TIA_COLOUR)
                    % u64::from(top_tia::LINE_CLOCKS)
            || !s.valid_calendar(
                parameters.timebase,
                parameters.eeprom_slot(),
                cut.edge,
                consumed_through,
            )
            || !s.ports.valid(
                parameters.eeprom_slot(),
                s.riot.port_a_outputs(),
                s.tia.video.timing.vblank_pins() & 0x80 != 0,
                jack_time(consumed_through),
            )
            || !s.valid_serial(parameters, consumed_through)
            || !s.valid_dma(cut.edge)
            || !s.valid_slot(cut.edge, partial)
            || !s.valid_pokey_clock(consumed_through)
            || s.xm.as_ref().is_some_and(|xm| {
                !xm.valid_clock(parameters.timebase.ticks_per_second(), consumed_through)
            })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.bus.ram);
        f(&self.line_ram);
        f(&self.bus.riot.ram);
        if let Some(ram) = self.bus.cart_memory() {
            f(ram);
        }
        if let Some(hsc) = self.bus.hsc.as_ref() {
            f(&hsc.sram);
        }
        if let Some(image) = self.bus.eeprom.as_ref() {
            f(image);
        }
        if let Some(xm) = &self.bus.xm {
            f(&xm.ram);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.bus.ram);
        f(&mut self.line_ram);
        f(&mut self.bus.riot.ram);
        if let Some(ram) = self.bus.cart_memory_mut() {
            f(ram);
        }
        if let Some(hsc) = self.bus.hsc.as_mut() {
            f(&mut hsc.sram);
        }
        if let Some(image) = self.bus.eeprom.as_mut() {
            f(image);
        }
        if let Some(xm) = &mut self.bus.xm {
            f(&mut xm.ram);
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        _: &Scalars,
        _: Time,
    ) -> Result<(), StateError> {
        if id == LINE_RAM && wire.iter().any(|&cell| cell >= 32) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn describe_instances<W: Put>(w: &mut W) {
        instances!(describe, w);
        for path in POKEY_PATHS {
            w.put(&path);
            w.put(&POKEY_SCHEMA.tag);
            POKEY_SCHEMA.version.put(w);
            <Option<PokeyState>>::describe(w);
        }
        w.put(&HSC_PATH);
        w.put(&HSC_SCHEMA.tag);
        HSC_SCHEMA.version.put(w);
        u8::describe(w);
        w.put(&XM_PATH);
        w.put(&XM_SCHEMA.tag);
        XM_SCHEMA.version.put(w);
        <Option<XmState>>::describe(w);
        w.put(&COMPAT_PATH);
        w.put(&COMPAT_SCHEMA.tag);
        COMPAT_SCHEMA.version.put(w);
        <Option<CompatLatches>>::describe(w);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        if self.bus.bupchip.is_some() {
            w.put(&bupchip::PATH);
            w.put(&bupchip::CHUNK.tag);
            bupchip::CHUNK.version.put(w);
            bupchip::State::describe(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        let fitted = if self.bus.bupchip.is_some() {
            bupchip::State::WIRE_LEN
        } else {
            0
        };
        Scalars::WIRE_LEN - <Option<bupchip::State>>::WIRE_LEN + fitted
    }

    fn put_positional<W: Put>(&self, s: &Scalars, w: &mut W) {
        always_present!(put s w);
        if let Some(chip) = &s.bupchip {
            chip.put(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        always_present!(get s r);
        s.bupchip = self.bus.bupchip.as_deref().map(BupChip::snapshot);
        if let Some(chip) = &mut s.bupchip {
            chip.get(r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        instances!(hashes, s, f);
        for (path, state) in POKEY_PATHS.into_iter().zip(&s.pokeys) {
            if let Some(state) = state {
                f(
                    path,
                    POKEY_SCHEMA.tag,
                    top_state::scalar_hash(path, POKEY_SCHEMA.tag, state),
                );
            }
        }
        if s.hsc != 0 {
            f(
                HSC_PATH,
                HSC_SCHEMA.tag,
                top_state::scalar_hash(HSC_PATH, HSC_SCHEMA.tag, &s.hsc),
            );
        }
        if let Some(xm) = &s.xm {
            f(
                XM_PATH,
                XM_SCHEMA.tag,
                top_state::scalar_hash(XM_PATH, XM_SCHEMA.tag, xm),
            );
        }
        if let Some(cart) = &s.compat_cart {
            f(
                COMPAT_PATH,
                COMPAT_SCHEMA.tag,
                top_state::scalar_hash(COMPAT_PATH, COMPAT_SCHEMA.tag, cart),
            );
        }
        if let Some(chip) = &s.bupchip {
            let (path, tag) = (bupchip::PATH, bupchip::CHUNK.tag);
            f(path, tag, top_state::scalar_hash(path, tag, chip));
        }
    }
}

const fn valid_control(control: Control) -> bool {
    control.bits < 16 && control.writes <= 2 && (control.writes != 0 || control.bits == 0)
}

impl Scalars {
    fn valid_serial(&self, parameters: &Parameters, at: u64) -> bool {
        if self.ports.holds_eeprom() {
            self.serial.valid(
                self.riot.port_a_outputs(),
                at,
                eeprom::busy_ticks(parameters.timebase),
            )
        } else {
            self.serial == Serial::COLD
        }
    }

    fn valid_pokey_clock(&self, cut: u64) -> bool {
        let Some(state) = self.pokeys.iter().flatten().next() else {
            return true;
        };
        let mut chip = top_pokey::Pokey::new();
        chip.load_scalars(state);
        let half = chip.half_clock();
        let Some(slot) = self.board.calendar.slot else {
            return cut == 0 && half == 0;
        };
        let elapsed = if slot.control.fallback() {
            0
        } else {
            u64::from(slot.half_clock() < cut) + u64::from(slot.effect() < cut)
        };
        let last_grant = self
            .board
            .calendar
            .handoff
            .filter(|_| slot.control.fallback())
            .map_or(slot.grant, |handoff| {
                handoff.saturating_add(A7800Timebase::MASTER_PERIOD - 1)
            });
        half.checked_sub(elapsed).is_some_and(|prior| {
            prior % 2 == 0
                && prior / 2 >= last_grant.div_ceil(A7800Timebase::CPU_SLOW)
                && prior / 2 <= last_grant / A7800Timebase::CPU_FAST
        })
    }

    fn valid_calendar(
        &self,
        timebase: A7800Timebase,
        eeprom_slot: bool,
        cut: u64,
        consumed_through: u64,
    ) -> bool {
        let board = self.board.calendar;
        let field = timebase.maria_field();
        let fallback = self.board.control.fallback();
        let valid_boundary = board.boundary.map_or(!fallback && cut < field, |b| {
            b.start < b.end
                && b.end <= cut
                && (!b.mixed || b.tia_selected)
                && match b.reason {
                    FrameEnd::MariaField => {
                        !fallback
                            && b.aligned
                            && b.start % field == 0
                            && b.sequence == b.start / field + 1
                            && b.end == cut - cut % field
                            && b.end - b.start == field
                    }
                    FrameEnd::Atari2600HandOff => {
                        fallback
                            && !b.aligned
                            && b.start % field == 0
                            && b.sequence == b.start / field + 1
                            && b.end - b.start <= field
                            && board.handoff == Some(b.end)
                            && self.tia.video.timing.boundary().is_none()
                    }
                    FrameEnd::TiaVsync | FrameEnd::TiaWrapLimit => {
                        let detector = if cut == b.end {
                            self.tia.next_boundary(cut)
                        } else {
                            self.tia.video.timing.boundary()
                        };
                        fallback
                            && board.handoff.is_some_and(|handoff| {
                                handoff <= b.start && b.sequence > handoff.div_ceil(field)
                            })
                            && b.end - b.start
                                <= u64::from(top_tia::FIELD_WRAP_LIMIT) * A7800Timebase::TIA_LINE
                            && detector.is_some_and(|receipt| {
                                receipt.at == b.end
                                    && receipt.aligned == b.aligned
                                    && (receipt.reason == top_tia::FieldEnd::QualifiedFall)
                                        == (b.reason == FrameEnd::TiaVsync)
                            })
                    }
                }
        });
        let mut previous = Some(consumed_through);
        let fits = self
            .ports
            .queue_valid(eeprom_slot, board.inputs.iter().flatten().copied());
        let ordered = board.inputs.iter().all(|edge| {
            if let Some(edge) = edge {
                let valid = previous.is_some_and(|prior| prior <= edge.at);
                previous = Some(edge.at);
                valid
            } else {
                previous = None;
                true
            }
        });
        valid_boundary
            && ordered
            && fits
            && fallback == board.handoff.is_some()
            && (!self.board.control.tia_video() || board.tia_selected)
    }

    fn valid_dma(&self, cut: u64) -> bool {
        let calendar = self.board.calendar;
        if calendar.nmi_edge && !self.board.control.dma_allowed() {
            return false;
        }
        let request = self
            .maria
            .dma_request_dot()
            .map(|dot| dot * A7800Timebase::MARIA_DOT);
        match (self.maria.dma_bus(), request, calendar.dma_grant) {
            (DmaBus::Idle, None, None) => true,
            (DmaBus::Requested, Some(request), None) => {
                calendar.slot.is_some_and(|slot| slot.grant < request)
            }
            (DmaBus::Granted | DmaBus::Holding, Some(request), Some(grant)) => {
                let granted = self.maria.dma_bus() == DmaBus::Granted;
                let slot_matches = calendar
                    .slot
                    .is_some_and(|slot| slot.wait == Some(CpuWait::Halt) && slot.grant == grant);
                request <= grant
                    && grant - request < A7800Timebase::CPU_SLOW
                    && grant % A7800Timebase::TIA_COLOUR == 0
                    && if granted {
                        grant == cut && slot_matches
                    } else {
                        grant < cut
                            && calendar.slot.is_some_and(|slot| {
                                slot.wait == Some(CpuWait::Halt) && slot.grant >= grant
                            })
                    }
            }
            _ => false,
        }
    }

    fn valid_slot(&self, cut: u64, partial: bool) -> bool {
        let mut cpu = Cpu::<Sally>::new(Registers::ZERO);
        cpu.load_scalars(&self.cpu);
        let Some(slot) = self.board.calendar.slot else {
            return cut == 0
                && cpu.proposal().is_some()
                && self.board.control == Control::default();
        };
        let (proposal, receipt) = if let Some(wait) = slot.wait {
            let Some(proposal) = cpu.proposal() else {
                return false;
            };
            if (wait == CpuWait::Rdy
                && (!(slot.control.maria() || slot.control.fallback())
                    || !proposal.would_read_now()))
                || (wait == CpuWait::Halt && !slot.control.dma_allowed())
                || slot.captured.is_some()
                || self.board.calendar.nmi_edge
                || self.board.control != slot.control
            {
                return false;
            }
            (proposal, None)
        } else {
            let Some((proposal, grant, timing)) = cpu.in_flight() else {
                return false;
            };
            (proposal, Some((grant, timing)))
        };
        let expected = Decode::new(
            slot.control,
            proposal.pin_address,
            BusMaster::Sally,
            proposal.direction == Direction::Read,
        );
        let period = if slot.wait == Some(CpuWait::Halt) {
            A7800Timebase::CPU_FAST
        } else {
            expected.period(slot.control)
        };
        if !valid_control(slot.control)
            || slot.decode != expected
            || slot.grant % A7800Timebase::TIA_COLOUR != 0
            || slot.grant > cut
            || (!partial && slot.grant == cut)
            || slot.end < cut
            || slot.end == u64::MAX
            || slot.grant.checked_add(period) != Some(slot.end)
        {
            return false;
        }
        let Some((granted, timing)) = receipt else {
            return true;
        };
        if slot.grant != granted || slot.timing() != timing {
            return false;
        }
        let sampled = slot.effect() < cut;
        if slot.captured.is_some() != sampled {
            return false;
        }
        if let Some(data) = slot.captured {
            let control = if slot.decode.inptctrl {
                Control {
                    bits: data & 15,
                    writes: (slot.control.writes + 1).min(2),
                }
            } else {
                slot.control
            };
            cpu.complete(proposal.id, slot.end).is_ok()
                && self.board.control == control
                && data == self.board.residue
                && !matches!(proposal.direction, Direction::Write(written) if data != written)
        } else {
            self.board.control == slot.control
                && cpu.effect(proposal.id, slot.effect(), |_| 0).is_ok()
                && cpu
                    .sample(proposal.id, slot.effect(), Lines::default())
                    .is_ok()
                && cpu.complete(proposal.id, slot.end).is_ok()
        }
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        instances!(visit, s, v)?;
        for (path, state) in POKEY_PATHS.into_iter().zip(&mut s.pokeys) {
            if let Some(state) = state {
                v.instance(path, &POKEY_SCHEMA, state)?;
            }
        }
        if s.hsc != 0 {
            v.instance(HSC_PATH, &HSC_SCHEMA, &mut s.hsc)?;
        }
        if let Some(xm) = &mut s.xm {
            v.instance(XM_PATH, &XM_SCHEMA, xm)?;
        }
        if let Some(cart) = &mut s.compat_cart {
            v.instance(COMPAT_PATH, &COMPAT_SCHEMA, cart)?;
        }
        if let Some(chip) = &mut s.bupchip {
            v.instance(bupchip::PATH, &bupchip::CHUNK, chip)?;
        }
        Ok(())
    }

    fn needs_block_wire(&self, id: MemId) -> bool {
        id == LINE_RAM
    }
}

/// Reusable File serialization and transactional decode workspace.
pub struct A7800FileTools {
    scratch: Scratch<Machine>,
    directory: Directory,
    pub bound: usize,
}

impl A7800StateExt for System<A7800> {
    fn a7800_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn a7800_schema_digest(&self) -> u64 {
        self.state().schema_digest()
    }

    fn a7800_fingerprint(&self) -> [u8; 16] {
        self.machine().parameters.fingerprint()
    }

    fn a7800_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn a7800_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .replace_state(|machine| top_state::decode(machine, Form::Positional, input, scratch))
    }

    fn a7800_file_tools(&self) -> Result<A7800FileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine()
            .parameters
            .with_identity(|id| file::buffer_requirements(self.state(), id, &mut scratch))?;
        Ok(A7800FileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    fn a7800_save_file(&self, out: &mut [u8], tools: &mut A7800FileTools) -> Result<usize, Error> {
        self.machine()
            .parameters
            .with_identity(|id| file::encode(self.state(), id, out, &mut tools.scratch))
    }

    fn a7800_load_file(
        &mut self,
        input: &[u8],
        tools: &mut A7800FileTools,
    ) -> Result<LoadReport, Error> {
        self.access(&owner::KEY).replace_state(|machine| {
            let identity = machine.sys.parameters.copy_identity();
            identity.with_identity(|id| {
                file::decode(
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
}
