// SPDX-License-Identifier: MPL-2.0
//! The assembled console and its run loop. Note numbers refer to the crate
//! header.

use alloc::{boxed::Box, vec::Vec};

use top_audio::a2600::TiaMixer;
use top_i8244::{CharacterRom, I8244};
use top_mcs48::{
    Bus, EXTERNAL_STATES, ExpanderOp, Fetch, Inputs, Mcs48, Port, ProgramSource, SAMPLE_STATES,
};
use top_odyssey2::{
    CARTRIDGE_BASE, FIRMWARE_LEN,
    cartridge::Board,
    chess::{CHESS_CONSOLE_ROM_LEN, CHESS_ROM_LEN, ChessBoard},
    controls::{ExternalRam, Joysticks, Key, Keyboard},
    plus::{PlusBoard, PlusKey, ef934x},
    ports::{ReadTarget, WriteTarget, p1, read_target, write_target},
    profile::{ConsoleModel, Model, PlusModel, VideoStandard},
    voice::{CARTRIDGE_SPEECH_MAX_LEN, VoiceBoard},
};
use top_sp0256::Sp0256;
use top_time::{Odyssey2Timebase, Odyssey2TimingProfile};
use top_z80::Z80;

use crate::{
    chess::{Chess, NEVER as CHESS_NEVER, chess_t_due},
    debug::{Access, Space},
    output::{Sound, volume},
    plus::Plus,
    state::Parameters,
    voice::{CartridgePort, NEVER, Voice, sample_due},
};

/// States per machine cycle.
const STATES: u64 = 5;
/// Bytes of RAM inside the 8048.
pub(crate) const INTERNAL_RAM_LEN: u8 = 64;
/// Bright bit of a colour index.
const BRIGHT: u8 = 0x08;

/// The 1 KiB inside the 8048.
pub type Firmware = [u8; FIRMWARE_LEN];

/// A cartridge: its board, its program dump and any serial speech ROM.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cartridge {
    board: Board,
    /// Videopac+ cartridge contact B (plus note 4).
    pin_b: bool,
    /// What the board reads: the dump with the ROM patches in it.
    dump: Vec<u8>,
    /// The dump itself, while there are patches.
    unpatched: Option<Vec<u8>>,
    /// Serial speech ROM carried by the cartridge for The Voice, mapped at
    /// `$8000` in the speech address space.
    speech: Option<Vec<u8>>,
    /// NSC800 program ROM carried by the C7010 chess module.
    chess: Option<Box<[u8; CHESS_ROM_LEN]>>,
}

impl Cartridge {
    /// A cartridge whose board is known.
    ///
    /// # Errors
    /// Refuses a length that the board cannot have.
    pub fn new(board: Board, dump: Vec<u8>) -> Result<Self, LaunchError> {
        if board.accepts(dump.len()) {
            Ok(Self {
                board,
                pin_b: false,
                dump,
                unpatched: None,
                speech: None,
                chess: None,
            })
        } else {
            Err(LaunchError::CartridgeLength(dump.len()))
        }
    }

    /// A C7010 chess module cartridge: a 2 KiB console ROM (`Board::Standard`)
    /// paired with the module's 8 KiB NSC800 ROM (note 10).
    #[must_use]
    pub fn chess(
        console_rom: &[u8; CHESS_CONSOLE_ROM_LEN],
        module_rom: Box<[u8; CHESS_ROM_LEN]>,
    ) -> Self {
        Self {
            board: Board::Standard,
            pin_b: false,
            dump: console_rom.to_vec(),
            unpatched: None,
            speech: None,
            chess: Some(module_rom),
        }
    }

    /// A cartridge of unknown identity, with the board its length suggests.
    ///
    /// # Errors
    /// Refuses a length that no board explains.
    pub fn from_dump(dump: Vec<u8>) -> Result<Self, LaunchError> {
        let board = Board::from_len(dump.len());
        match board {
            Some(board) => Self::new(board, dump),
            None => Err(LaunchError::CartridgeLength(dump.len())),
        }
    }

    /// Set the physical pin B connection for a Videopac+ cartridge.
    /// Raw cartridges default to low (plus note 4).
    #[must_use]
    pub const fn with_pin_b(mut self, high: bool) -> Self {
        self.pin_b = high;
        self
    }

    /// The board.
    #[must_use]
    pub const fn board(&self) -> Board {
        self.board
    }

    /// Attaches the cartridge's own serial speech ROM for The Voice.
    ///
    /// # Errors
    /// Refuses an empty ROM or one larger than the `$8000..=0xffff` serial
    /// window.
    pub fn with_speech(mut self, speech: Vec<u8>) -> Result<Self, SpeechRomLength> {
        if speech.is_empty() || speech.len() > CARTRIDGE_SPEECH_MAX_LEN {
            return Err(SpeechRomLength(speech.len()));
        }
        self.speech = Some(speech);
        Ok(self)
    }

    /// The cartridge's own serial speech ROM, if it has one.
    #[must_use]
    pub fn speech(&self) -> Option<&[u8]> {
        self.speech.as_deref()
    }

    /// The C7010 chess module's NSC800 ROM, if this cartridge is the module.
    #[must_use]
    pub fn chess_rom(&self) -> Option<&[u8; CHESS_ROM_LEN]> {
        self.chess.as_deref()
    }

    /// The dump without patches, which is the identity of the cartridge.
    pub(crate) fn dump(&self) -> &[u8] {
        self.unpatched.as_ref().unwrap_or(&self.dump)
    }

    /// Replaces every ROM patch. An offset outside the dump leaves the
    /// cartridge alone and returns `false`.
    fn replace_patches(&mut self, writes: &[(usize, u8)]) -> bool {
        if writes.iter().any(|&(offset, _)| offset >= self.dump.len()) {
            return false;
        }
        if let Some(dump) = self.unpatched.take() {
            self.dump = dump;
        }
        if !writes.is_empty() {
            self.unpatched = Some(self.dump.clone());
            for &(offset, value) in writes {
                self.dump[offset] = value;
            }
        }
        true
    }

    fn byte(&self, offset: Option<usize>) -> Option<u8> {
        self.dump.get(offset?).copied()
    }
}

/// Why a cartridge's serial speech ROM could not be attached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpeechRomLength(pub usize);

/// Why a console could not be assembled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// The dump's length does not fit the cartridge board.
    CartridgeLength(usize),
}

/// Receiver of picture and sound.
pub trait Sink {
    /// One half dot, in raster order. The colour index has red, green, blue
    /// and bright in bits 0 to 3; blanking has none.
    fn half_dot(&mut self, tick: u64, line: u16, half_dot: u16, colour: Option<u8>);

    /// One frame of the 48 kHz grid that starts at power-on (note 8).
    fn frame(&mut self, index: u64, frame: [i16; 2]) {
        let _ = (index, frame);
    }

    /// Vertical blank began: the picture is complete.
    fn field(&mut self, tick: u64) {
        let _ = tick;
    }

    /// The processor made an access, for a debugger ([`crate::debug`]). Its
    /// internal RAM is not reported here.
    fn access(&mut self, access: Access) {
        let _ = access;
    }
}

/// Everything around the processor.
pub(crate) struct Console {
    pub(crate) plus: Option<Box<Plus>>,
    firmware: Box<Firmware>,
    cartridge: Option<Cartridge>,
    /// The Voice, between the console and the cartridge.
    pub(crate) voice: Option<Voice>,
    /// Tick of the module's next sample.
    pub(crate) next_sample: u64,
    /// The C7010 chess module, if plugged into the slot.
    pub(crate) chess: Option<Chess>,
    /// Tick of the chess processor's next T-state edge.
    pub(crate) next_chess: u64,
    pub(crate) video: I8244,
    pub(crate) ram: ExternalRam,
    pub(crate) keyboard: Keyboard,
    pub(crate) joysticks: Joysticks,
    /// The cartridge board's bank latch.
    pub(crate) bank_latch: u8,
    pub(crate) port1: u8,
    pub(crate) port2: u8,
    /// Tick at which the current machine cycle began.
    pub(crate) cycle: u64,
    /// Tick of the next half dot.
    pub(crate) next_half_dot: u64,
    pub(crate) vblank: bool,
    pub(crate) sound: u8,
    grid: Odyssey2Timebase,
    pub(crate) mixer: TiaMixer,
}

impl Console {
    fn keyboard_pins(&self) -> u8 {
        self.keyboard.port2_pins(self.port1, self.port2)
            & self
                .plus
                .as_ref()
                .map_or(0xff, |plus| plus.board.port2_pins(self.port1, self.port2))
    }

    fn t0(&self) -> bool {
        self.voice.as_ref().is_some_and(Voice::t0)
    }

    /// Runs the video chip through every half dot up to and including
    /// `tick`.
    fn run_video(&mut self, tick: u64, sink: &mut (impl Sink + ?Sized)) {
        while self.next_half_dot <= tick {
            let at = self.next_half_dot;
            self.run_voice(at, sink);
            self.run_chess(at);
            self.next_half_dot += self.grid.half_dot();
            let bright = if self.port1 & p1::LUMINANCE == 0 {
                BRIGHT
            } else {
                0
            };
            let mut colour = self.video.half_clock().map(|colour| colour | bright);
            let position = self.video.registers();
            let (line, x) = (position.line, position.half_dot);
            if let Some(plus) = &mut self.plus {
                if x == 0 {
                    plus.board.begin_line(&mut plus.chip, &plus.rom, line);
                }
                if let Some(video) = colour {
                    let mixed = plus.board.mix(x, video, plus.pin_b);
                    if mixed.cx {
                        self.video.assert_cx();
                    }
                    colour = Some(mixed.colour);
                }
            }
            sink.half_dot(at, line, x, colour);
            let signals = self.video.signals();
            if signals.sound != self.sound {
                self.sound = signals.sound;
                self.set_sound(at, sink);
            }
            if signals.vblank && !self.vblank {
                sink.field(at);
            }
            self.vblank = signals.vblank;
        }
        self.run_voice(tick, sink);
        self.run_chess(tick);
    }

    /// Runs the C7010 chess module's NSC800 through every T-state edge up to
    /// and including `tick`.
    fn run_chess(&mut self, tick: u64) {
        while self.next_chess <= tick {
            let Some(chess) = &mut self.chess else {
                return;
            };
            chess.step();
            self.next_chess = chess_t_due(self.grid, chess.board.clock);
        }
    }

    /// Runs The Voice through every sample up to and including `tick`.
    fn run_voice(&mut self, tick: u64, sink: &mut (impl Sink + ?Sized)) {
        while self.next_sample <= tick {
            let Some(voice) = &mut self.voice else {
                return;
            };
            let at = self.next_sample;
            let cartridge_speech = self
                .cartridge
                .as_ref()
                .and_then(Cartridge::speech)
                .unwrap_or(&[]);
            voice.sample(cartridge_speech);
            self.next_sample = sample_due(self.grid, at + 1);
            self.set_sound(at, sink);
        }
    }

    /// The output has the levels of the chip and The Voice from `tick` on.
    fn set_sound(&mut self, tick: u64, sink: &mut (impl Sink + ?Sized)) {
        let level = volume(self.sound, self.voice.as_ref().map(|voice| &voice.scalars));
        self.sound_output().set(tick, level, sink);
    }

    /// The sound path to the 48 kHz grid.
    const fn sound_output(&mut self) -> Sound<'_> {
        Sound {
            mixer: &mut self.mixer,
            grid: self.grid,
        }
    }

    /// Position in the cartridge dump that answers at a program address in
    /// the cartridge window.
    pub(crate) fn cartridge_offset(&self, address: u16) -> Option<usize> {
        let cartridge = self.cartridge.as_ref()?;
        cartridge
            .board
            .offset(cartridge.dump.len(), self.port1, self.bank_latch, address)
            .filter(|&offset| offset < cartridge.dump.len())
    }

    /// What the processor reads at a program address.
    pub(crate) fn program_byte(&self, address: u16) -> u8 {
        if address < CARTRIDGE_BASE {
            return self.firmware[usize::from(address)];
        }
        self.cartridge
            .as_ref()
            .and_then(|cartridge| cartridge.byte(self.cartridge_offset(address)))
            .unwrap_or(0xff)
    }

    /// Runs the video chip to a position in the current machine cycle.
    fn run_states(&mut self, states: u8, sink: &mut (impl Sink + ?Sized)) {
        let ticks = (self.grid.machine_cycle() / STATES) * u64::from(states);
        self.run_video(self.cycle + ticks, sink);
    }
}

/// The console and a receiver, as the processor sees them.
struct Wiring<'a, S: Sink + ?Sized> {
    console: &'a mut Console,
    sink: &'a mut S,
}

impl<S: Sink + ?Sized> Wiring<'_, S> {
    fn report(&mut self, space: Space, address: u16, data: u8, write: bool) {
        self.sink.access(Access {
            space,
            address,
            data,
            write,
        });
    }
}

impl<S: Sink + ?Sized> Bus for Wiring<'_, S> {
    fn inputs(&mut self) -> Inputs {
        self.console.run_states(SAMPLE_STATES, self.sink);
        let signals = self.console.video.signals();
        Inputs {
            t0: self.console.t0(),
            t1: signals.t1,
            int_low: signals.int_low,
        }
    }

    fn program(&mut self, address: u16, fetch: Fetch, _: ProgramSource) -> u8 {
        let data = self.console.program_byte(address);
        if matches!(fetch, Fetch::Table) {
            self.report(Space::Program, address, data, false);
        }
        data
    }

    fn read_external(&mut self, address: u8) -> u8 {
        self.console.run_states(EXTERNAL_STATES, self.sink);
        let console = &mut *self.console;
        // Whatever answers pulls lines low (`top-odyssey2` notes 4 and 9).
        let mut data = 0xff;
        // The Voice does not pass data accesses on (note 9).
        let cartridge = console.cartridge.as_ref();
        if console.voice.is_none() {
            if let Some(cartridge) = cartridge {
                let offset = cartridge
                    .board
                    .data_offset(console.port1, console.port2, address);
                data &= cartridge.byte(offset).unwrap_or(0xff);
            }
            if let Some(chess) = console.chess.as_ref() {
                data &= chess.read(console.port1, address).unwrap_or(0xff);
            }
        }
        let target = read_target(console.port1);
        let from_ram = matches!(target, ReadTarget::Ram | ReadTarget::Both);
        let from_ram = from_ram.then(|| console.ram.read(address)).flatten();
        data &= from_ram.unwrap_or(0xff);
        let from_video = matches!(target, ReadTarget::Video | ReadTarget::Both);
        if from_video {
            data &= console.video.read(address);
        }
        if let Some(plus) = &mut console.plus {
            data = plus.transfer(console.port1, address, data);
        }
        // The processor reads the whole bus, whoever drives it.
        if from_ram.is_some() {
            self.report(Space::External, address.into(), data, false);
        }
        if from_video {
            self.report(Space::Video, address.into(), data, false);
        }
        data
    }

    fn write_external(&mut self, address: u8, data: u8) {
        self.console.run_states(EXTERNAL_STATES, self.sink);
        let console = &mut *self.console;
        let target = write_target(console.port1);
        let to_ram = matches!(target, WriteTarget::Ram | WriteTarget::Both)
            && console.ram.write(address, data);
        let to_video = matches!(target, WriteTarget::Video | WriteTarget::Both);
        if to_video {
            console.video.write(address, data);
        }
        if let Some(voice) = &mut console.voice {
            voice.write(console.port1, address, data);
        } else {
            if let Some(chess) = &mut console.chess {
                chess.write(console.port1, address, data);
            }
            if let Some(cartridge) = &console.cartridge {
                if cartridge.board.loads_latch(console.port1, address) {
                    console.bank_latch = data;
                }
            }
        }
        if let Some(plus) = &mut console.plus {
            plus.transfer(console.port1, address, data);
        }
        if to_ram {
            self.report(Space::External, address.into(), data, true);
        }
        if to_video {
            self.report(Space::Video, address.into(), data, true);
        }
    }

    fn read_bus(&mut self) -> u8 {
        let console = &*self.console;
        console
            .joysticks
            .bus(console.port1, console.port2)
            .unwrap_or(0xff)
    }

    fn write_bus(&mut self, _: u8, _: u8) {}

    fn read_port(&mut self, port: Port) -> u8 {
        let console = &*self.console;
        match port {
            Port::P1 => 0xff,
            Port::P2 => console.keyboard_pins(),
        }
    }

    fn write_port(&mut self, port: Port, latch: u8, states: u8) {
        self.console.run_states(states, self.sink);
        let address = match port {
            Port::P1 => {
                self.console.port1 = latch;
                if let Some(chess) = &mut self.console.chess {
                    chess.write_p1(latch);
                }
                1
            }
            Port::P2 => {
                self.console.port2 = latch;
                2
            }
        };
        self.report(Space::Port, address, latch, true);
    }

    fn expander(&mut self, op: ExpanderOp, port: u8, data: u8) -> u8 {
        self.console.run_states(EXTERNAL_STATES, self.sink);
        if let Some(plus) = &mut self.console.plus {
            plus.expander(op, port, data);
        }
        // The low nibble is undriven on reads (plus note 3).
        0x0f
    }
}

/// An assembled base or Videopac+ console.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) cpu: Mcs48,
    pub(crate) console: Console,
}

/// The clock grid of a model.
pub(crate) const fn timebase(model: ConsoleModel) -> Odyssey2Timebase {
    Odyssey2Timebase::new(match model {
        ConsoleModel::Base(Model::Odyssey2 | Model::OdysseyBrazil) => Odyssey2TimingProfile::Ntsc,
        ConsoleModel::Base(Model::VideopacG7000) => Odyssey2TimingProfile::Pal,
        ConsoleModel::Base(Model::PhilipsC52) => Odyssey2TimingProfile::C52,
        ConsoleModel::Plus(PlusModel::VideopacG7400) => Odyssey2TimingProfile::G7400,
        ConsoleModel::Plus(PlusModel::Jopac) => Odyssey2TimingProfile::Jopac,
    })
}

/// The video chip of a model.
pub(crate) const fn video_model(model: ConsoleModel) -> top_i8244::Model {
    match model.video_standard() {
        VideoStandard::Ntsc | VideoStandard::PalM => top_i8244::Model::I8244,
        VideoStandard::Pal => top_i8244::Model::I8245,
    }
}

impl Machine {
    /// Assembles a console and switches it on. A cartridge goes into the
    /// slot as it is; [`CartridgePort`] puts The Voice between the two.
    #[must_use]
    pub fn new(
        model: Model,
        firmware: Box<Firmware>,
        characters: CharacterRom,
        port: impl Into<CartridgePort>,
    ) -> Self {
        Self::assemble(
            ConsoleModel::Base(model),
            firmware,
            &characters,
            port.into(),
            None,
        )
    }

    /// Assemble a Videopac+ with the selected 8048 firmware and both
    /// character ROMs. The extra ROM is mandatory even for base cartridges.
    #[must_use]
    pub fn new_plus(
        model: PlusModel,
        firmware: Box<Firmware>,
        characters: CharacterRom,
        ef_characters: ef934x::CharacterRom,
        port: impl Into<CartridgePort>,
    ) -> Self {
        let port = port.into();
        let pin_b = port.cartridge.as_ref().is_some_and(|cart| cart.pin_b);
        let plus = Box::new(Plus::new(&ef_characters, pin_b));
        Self::assemble(
            ConsoleModel::Plus(model),
            firmware,
            &characters,
            port,
            Some(plus),
        )
    }

    fn assemble(
        model: ConsoleModel,
        firmware: Box<Firmware>,
        characters: &CharacterRom,
        port: CartridgePort,
        plus: Option<Box<Plus>>,
    ) -> Self {
        let params = Parameters::new(model, &firmware, characters, &port, plus.as_deref());
        let video = I8244::new(video_model(model), *characters);
        let grid = timebase(model);
        let voice = port.voice.map(Voice::new);
        let chess = port
            .cartridge
            .as_ref()
            .and_then(|cartridge| cartridge.chess.clone())
            .map(Chess::new);
        let mut mixer = TiaMixer::SILENT;
        mixer.set_level(volume(0, voice.as_ref().map(|voice| &voice.scalars)));
        Self {
            params,
            cpu: Mcs48::new(top_mcs48::Model::I8048),
            console: Console {
                plus,
                firmware,
                cartridge: port.cartridge,
                next_sample: voice.as_ref().map_or(NEVER, |_| sample_due(grid, 0)),
                voice,
                next_chess: chess.as_ref().map_or(CHESS_NEVER, |_| chess_t_due(grid, 0)),
                chess,
                vblank: video.signals().vblank,
                video,
                ram: ExternalRam::new(),
                keyboard: Keyboard::new(),
                joysticks: Joysticks::new(),
                bank_latch: 0,
                port1: 0xff,
                port2: 0xff,
                cycle: 0,
                next_half_dot: 0,
                sound: 0,
                grid,
                mixer,
            },
        }
    }

    pub(crate) fn replace_rom_patches(&mut self, writes: &[(usize, u8)]) -> bool {
        match &mut self.console.cartridge {
            Some(cartridge) => cartridge.replace_patches(writes),
            None => writes.is_empty(),
        }
    }

    /// The cartridge's board and what it reads, ROM patches included.
    #[must_use]
    pub fn cartridge(&self) -> Option<(Board, &[u8])> {
        let cartridge = self.console.cartridge.as_ref()?;
        Some((cartridge.board, &cartridge.dump))
    }

    /// The bank of the cartridge that the program sees. Zero without one.
    #[must_use]
    pub fn cartridge_bank(&self) -> u8 {
        let console = &self.console;
        self.cartridge().map_or(0, |(board, dump)| {
            let bank = board.bank(dump.len(), console.port1, console.bank_latch);
            bank.to_le_bytes()[0]
        })
    }

    /// The levels on the port 2 pins, where the keyboard answers.
    #[must_use]
    pub fn port2_pins(&self) -> u8 {
        let console = &self.console;
        console.port2 & console.keyboard_pins()
    }

    /// Reads both RAMs as one block: the RAM inside the processor, then the
    /// one outside it. `None` past the end.
    #[must_use]
    pub fn ram(&self, address: u8) -> Option<u8> {
        match address.checked_sub(INTERNAL_RAM_LEN) {
            None => Some(self.cpu.registers().ram[usize::from(address)]),
            Some(outside) => self.console.ram.read(outside),
        }
    }

    /// Writes a byte of the same block. Past the end it does nothing.
    pub(crate) fn set_ram(&mut self, address: u8, value: u8) {
        if let Some(outside) = address.checked_sub(INTERNAL_RAM_LEN) {
            self.console.ram.write(outside, value);
            return;
        }
        let mut registers = self.cpu.snapshot();
        registers.ram[usize::from(address)] = value;
        let restored = self.cpu.restore(&registers);
        debug_assert!(restored.is_ok(), "a RAM byte has no invalid value");
    }

    /// The model.
    #[must_use]
    pub const fn model(&self) -> ConsoleModel {
        self.params.model
    }

    /// The clock grid of the model.
    #[must_use]
    pub const fn timebase(&self) -> Odyssey2Timebase {
        timebase(self.params.model)
    }

    /// The processor.
    #[must_use]
    pub const fn cpu(&self) -> &Mcs48 {
        &self.cpu
    }

    /// The video chip.
    #[must_use]
    pub const fn video(&self) -> &I8244 {
        &self.console.video
    }

    /// The extra character generator and display controller on Videopac+.
    #[must_use]
    pub fn ef934x(&self) -> Option<&ef934x::Ef934x> {
        Some(&self.console.plus.as_ref()?.chip)
    }

    /// The added keyboard, colour masks and glyph RAM on Videopac+.
    #[must_use]
    pub fn plus_board(&self) -> Option<&PlusBoard> {
        Some(&self.console.plus.as_ref()?.board)
    }

    /// Press or release a Videopac+ contact. Base boards have no such row.
    pub fn set_plus_key(&mut self, key: PlusKey, pressed: bool) {
        if let Some(plus) = &mut self.console.plus {
            plus.board.set_key(key, pressed);
        }
    }

    /// The reset latch and serial ROM counters, without advancing the stream.
    #[must_use]
    pub fn voice_board(&self) -> Option<&VoiceBoard> {
        Some(&self.console.voice.as_ref()?.scalars.module.board)
    }

    /// Level at the 8048's T0 pin. High while a speech command waits.
    #[must_use]
    pub fn t0(&self) -> bool {
        self.console.t0()
    }

    /// The speech processor of The Voice, if the module is plugged in.
    #[must_use]
    pub fn speech(&self) -> Option<&Sp0256> {
        let voice = self.console.voice.as_ref()?;
        Some(&voice.scalars.speech)
    }

    /// The C7010 chess module's latches and reset line, if present.
    #[must_use]
    pub fn chess_board(&self) -> Option<&ChessBoard> {
        Some(&self.console.chess.as_ref()?.board.board)
    }

    /// The C7010 chess module's NSC800 processor, if present.
    #[must_use]
    pub fn chess_cpu(&self) -> Option<&Z80> {
        Some(&self.console.chess.as_ref()?.cpu)
    }

    /// The C7010 chess module's 2 KiB static RAM, if present.
    #[must_use]
    pub fn chess_ram(&self) -> Option<&[u8]> {
        Some(self.console.chess.as_ref()?.ram.bytes())
    }

    /// The external RAM.
    #[must_use]
    pub const fn external_ram(&self) -> &ExternalRam {
        &self.console.ram
    }

    /// The keyboard matrix.
    #[must_use]
    pub const fn keyboard(&self) -> &Keyboard {
        &self.console.keyboard
    }

    /// Tick at which the next machine cycle begins.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.console.cycle
    }

    /// Presses or releases a key.
    pub fn set_key(&mut self, key: Key, pressed: bool) {
        self.console.keyboard.set_key(key, pressed);
    }

    /// Sets the closed contacts of joystick 0 (left) or 1 (right), bits as
    /// in [`crate::stick`].
    pub fn set_joystick(&mut self, joystick: usize, closed: u8) {
        self.console.joysticks.set(joystick, closed);
    }

    /// The RESET key (note 4).
    pub fn reset(&mut self) {
        self.cpu.reset();
        self.console.port1 = 0xff;
        self.console.port2 = 0xff;
        if let Some(chess) = &mut self.console.chess {
            chess.write_p1(0xff);
        }
    }

    /// Runs one machine cycle of the processor. The sound stays where it is
    /// until [`Machine::finish_sound`].
    pub(crate) fn cycle(&mut self, sink: &mut (impl Sink + ?Sized)) {
        self.cpu.cycle(&mut Wiring {
            console: &mut self.console,
            sink,
        });
        // The end of this cycle is the start of the next, whose first half
        // dot belongs to the next.
        self.console.cycle += self.console.grid.machine_cycle();
        self.console.run_video(self.console.cycle - 1, sink);
    }

    /// Runs whole machine cycles until the next would begin at or after
    /// `tick`.
    pub fn run_until(&mut self, tick: u64, sink: &mut (impl Sink + ?Sized)) {
        while self.now() < tick {
            self.cycle(sink);
        }
        self.finish_sound(sink);
    }

    /// Brings the sound path to the end of the last machine cycle.
    pub(crate) fn finish_sound(&mut self, sink: &mut (impl Sink + ?Sized)) {
        let cut = self.console.cycle;
        self.console.sound_output().finish(cut, sink);
    }
}
