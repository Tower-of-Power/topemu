// SPDX-License-Identifier: MPL-2.0
use top_6502::Snapshot;
use top_state::{
    MemBlock, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, PowerOn, Schema, Visitor,
    },
};

use super::{
    A2600BoardState,
    audio::TiaSound,
    cart::{Geometry, Latches},
};
use super::{
    CART_PATH, COLOUR_TICKS, CPU_PATH, CPU_TICKS, Config, Cpu, Direction, DomainId, InputPins,
    Lines, M6507, MAX_CUT, Machine, RIOT_PATH, Registers, TIA_PATH, Time, Timing, VideoStandard,
    eeprom,
    io::{A2600InputChange, Controller, mates},
    plugged, sensors,
};
use top_tia::Tia;

pub(super) const POLICY: &[u8] =
    b"A2600/6507/TIA-video-v2/6532/phase-v1/frame-cut-2/tier-a-v1/tier2-v1/tia-audio-v1";
const BOARD_CHUNK: [u8; 4] = *b"A260";
const TIA_CHUNK: [u8; 4] = *b"TIA ";
const RIOT_CHUNK: [u8; 4] = *b"RIOT";
const CART_CHUNK: [u8; 4] = *b"A26C";
const LEFT_PATH: [u8; 4] = [5, 0, 0, 0];
const RIGHT_PATH: [u8; 4] = [6, 0, 0, 0];
const INPUT_PATH: [u8; 4] = [8, 0, 0, 0];
const SOUND_PATH: [u8; 4] = [9, 0, 0, 0];
const SOUND_CHUNK: [u8; 4] = *b"A26S";
const JACK_CHUNK: [u8; 4] = *b"A26J";
const GUN_PATH: [u8; 4] = [10, 0, 0, 0];
const GUN_CHUNK: [u8; 4] = *b"A26G";
const INPUT_CHUNK: [u8; 4] = *b"A26I";
const SERIAL_CHUNK: [u8; 4] = *b"A26E";
const BOARD_VERSION: u16 = 5;
const CART_VERSION: u16 = 6;
const CPU_CHUNK: [u8; 4] = Cpu::<M6507>::CHUNK;

pub struct Parameters {
    pub(super) config: Config,
    pub(super) bank_count: u16,
    pub(super) ram_banks: u16,
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: A2600BoardState,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    tia: Tia,
    #[id(4)]
    riot: top_riot::Registers,
    #[id(5)]
    // Spelled with the crate path so the arch-lint C6 rule can resolve the moved type.
    cart: top_a2600::cart::Latches,
    #[id(6)]
    jacks: [top_a2600::io::Jack; 2],
    #[id(7)]
    pins: InputPins,
    #[id(8)]
    serial: eeprom::Serial,
    #[id(9)]
    sound: TiaSound,
    #[id(10)]
    guns: GunScalars,
}

/// The XG-1 in each jack (`A26G`). The jack chunk cannot name the gun, because
/// the Atari 7800 saves the same jacks: see `Controller` in `top-a2600`.
#[derive(Clone, Copy, Pod)]
struct GunScalars {
    #[id(1)]
    left: Option<top_a2600::gun::Gun>,
    #[id(2)]
    right: Option<top_a2600::gun::Gun>,
}

impl GunScalars {
    const fn both(self) -> [Option<top_a2600::gun::Gun>; 2] {
        [self.left, self.right]
    }
}

impl Machine {
    /// Full cartridge identity (all games of a multicart), or the combined
    /// tape and loader identity of a Supercharger.
    #[must_use]
    pub fn medium(&self) -> file::Medium {
        file::Medium {
            hash: self.medium.hash,
            len: self.medium.len,
        }
    }

    pub(super) fn scalars(&self) -> Scalars {
        Scalars {
            board: self.board,
            cpu: self.cpu.snapshot(),
            tia: self.tia,
            riot: self.riot.registers,
            cart: self.cart.latches,
            jacks: self.ports.jacks,
            pins: self.ports.pins,
            serial: self.ports.serial,
            sound: self.sound,
            guns: GunScalars {
                left: self.ports.guns[0],
                right: self.ports.guns[1],
            },
        }
    }
}

/// The identity entry of the machine-altering fast tape load (cartridge note
/// 20). A console without it has no such entry, so its identity is the one it
/// always had.
pub(super) const FAST_LOAD_IDENTITY: &[u8] = b"A2600 Supercharger fast tape load v1";
/// The identity entry of the machine-altering ELF fast Arm (header section 6.1).
/// A console without it has no such entry, so its identity is the one it always had.
pub(super) const ELF_FAST_IDENTITY: &[u8] = b"A2600 ELF fast Arm v1";
/// The identity entry when both machine-altering options are set. The launcher
/// never sets both (the fast load is for a Supercharger, the fast Arm for an ELF
/// cartridge), but a hand-built configuration gets a distinct, stable identity.
pub(super) const FAST_LOAD_AND_ELF_FAST_IDENTITY: &[u8] =
    b"A2600 Supercharger fast tape load v1 + A2600 ELF fast Arm v1";

pub(super) fn with_identity<T>(
    config: Config,
    medium: file::Medium,
    host: Option<super::CartridgeHost>,
    f: impl FnOnce(&Identity<'_>) -> T,
) -> T {
    let bytes = config_bytes(config);
    let media = [
        medium,
        file::Medium {
            hash: host.map_or([0; 32], |h| h.firmware_hash),
            len: host.map_or(0, |h| h.firmware_len),
        },
    ];
    // Keep the two optional fields at the ends. A standalone File starts
    // with "composition" and keeps its original field order and bytes.
    let fields = [
        IdentityField {
            name: "cartridge host",
            bytes: host.as_ref().map_or(&[], |h| &h.fingerprint),
        },
        IdentityField {
            name: "composition",
            bytes: POLICY,
        },
        IdentityField {
            name: "console and cartridge configuration",
            bytes: &bytes,
        },
        IdentityField {
            name: "machine-altering enhancements",
            bytes: match (config.fast_tape_load, config.elf_fast) {
                (true, true) => FAST_LOAD_AND_ELF_FAST_IDENTITY,
                (false, true) => ELF_FAST_IDENTITY,
                _ => FAST_LOAD_IDENTITY,
            },
        },
    ];
    let first = usize::from(host.is_none());
    let end = if config.fast_tape_load || config.elf_fast {
        4
    } else {
        3
    };
    f(&Identity {
        major: 0,
        release: 3,
        power: PowerOn {
            seed: config.seed,
            ..PowerOn::default()
        },
        fields: &fields[first..end],
        manifest: if host.is_some() { &media } else { &media[..1] },
    })
}

pub(super) fn config_bytes(config: Config) -> [u8; 28] {
    let console = match config.standard {
        VideoStandard::Ntsc => 0,
        VideoStandard::Pal => 1,
        VideoStandard::Secam => 2,
        VideoStandard::PalM => 3,
    };
    let mut bytes = [0; 28];
    bytes[..4].copy_from_slice(&[
        console,
        config.scheme as u8,
        config.switch_pins(),
        config.boot_banks as u8,
    ]);
    bytes[4..12].copy_from_slice(&config.ticks_per_second().to_le_bytes());
    let r = config.revision;
    bytes[12..15].copy_from_slice(&r.inverted.map(u8::from));
    bytes[15..18].copy_from_slice(&r.late_reset.map(u8::from));
    bytes[18..24].copy_from_slice(
        &[
            r.short_late_motion,
            r.slow_pf,
            r.slow_colupf,
            r.slow_colubk,
            r.early_score,
            r.slow_capture,
        ]
        .map(u8::from),
    );
    bytes[24..26].copy_from_slice(&config.controllers.map(Controller::code));
    bytes[26] = u8::from(config.has_eeprom_slot());
    bytes[27] = config.game;
    bytes
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.parameters
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.board = src.board;
        self.cpu.load_scalars(&src.cpu);
        self.tia = src.tia;
        self.riot.registers = src.riot;
        self.cart.restore(&src.cart);
        self.ports.jacks = src.jacks;
        self.ports.pins = src.pins;
        self.ports.serial = src.serial;
        self.sound = src.sound;
        self.ports.guns = src.guns.both();
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<A2600BoardState, _>(w, [0; 4], BOARD_CHUNK);
        describe::<Snapshot, _>(w, CPU_PATH, CPU_CHUNK);
        describe::<Tia, _>(w, TIA_PATH, TIA_CHUNK);
        describe::<top_riot::Registers, _>(w, RIOT_PATH, RIOT_CHUNK);
        describe::<Latches, _>(w, CART_PATH, CART_CHUNK);
        describe::<top_a2600::io::Jack, _>(w, LEFT_PATH, JACK_CHUNK);
        describe::<top_a2600::io::Jack, _>(w, RIGHT_PATH, JACK_CHUNK);
        describe::<InputPins, _>(w, INPUT_PATH, INPUT_CHUNK);
        describe::<eeprom::Serial, _>(w, eeprom::PATH, SERIAL_CHUNK);
        describe::<TiaSound, _>(w, SOUND_PATH, SOUND_CHUNK);
        describe::<GunScalars, _>(w, GUN_PATH, GUN_CHUNK);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        hash(&mut f, [0; 4], BOARD_CHUNK, &s.board);
        hash(&mut f, CPU_PATH, CPU_CHUNK, &s.cpu);
        hash(&mut f, TIA_PATH, TIA_CHUNK, &s.tia);
        hash(&mut f, RIOT_PATH, RIOT_CHUNK, &s.riot);
        hash(&mut f, CART_PATH, CART_CHUNK, &s.cart);
        hash(&mut f, LEFT_PATH, JACK_CHUNK, &s.jacks[0]);
        hash(&mut f, RIGHT_PATH, JACK_CHUNK, &s.jacks[1]);
        hash(&mut f, INPUT_PATH, INPUT_CHUNK, &s.pins);
        hash(&mut f, eeprom::PATH, SERIAL_CHUNK, &s.serial);
        hash(&mut f, SOUND_PATH, SOUND_CHUNK, &s.sound);
        hash(&mut f, GUN_PATH, GUN_CHUNK, &s.guns);
    }

    fn validate(s: &Scalars, parameters: &Parameters) -> Result<(), StateError> {
        Cpu::<M6507>::validate(&s.cpu, &())?;
        if !s.riot.valid()
            || !s.tia.valid()
            || !s.sound.valid(parameters.config.ticks_per_second())
            || !s.cart.valid(
                parameters.config.scheme,
                Geometry {
                    banks: parameters.bank_count,
                    ram_banks: parameters.ram_banks,
                },
            )
            || s.board.switch_pins & 0x34 != 0x34
            || (parameters.config.standard == VideoStandard::Secam && s.board.switch_pins & 8 != 0)
            || s.board
                .tia_write
                .is_some_and(|[register, _]| register > 0x2c)
        {
            return Err(StateError::InvalidScalar);
        }
        let guns = s.guns.both();
        if s.jacks.iter().zip(guns).any(|(jack, gun)| {
            gun.is_some_and(|gun| !gun.valid() || jack.device != Controller::Disconnected)
        }) {
            return Err(StateError::InvalidScalar);
        }
        let [left, right] = plugged(&s.jacks, &guns);
        let slot = parameters.config.has_eeprom_slot();
        if left.has_eeprom()
            || (right.has_eeprom() && !slot)
            || (left == Controller::CompuMate) != (right == Controller::CompuMate)
        {
            return Err(StateError::InvalidScalar);
        }
        let queued = s.board.events.iter().take_while(|event| event.at.is_some());
        if !A2600InputChange::queue_valid([left, right], slot, queued.copied()) {
            return Err(StateError::InvalidScalar);
        }
        let mut previous = Some(0);
        for event in s.board.events {
            let valid = match event.at {
                Some(tick) => previous.is_some_and(|at| tick >= at) && tick < MAX_CUT,
                None => {
                    event.kind == A2600InputChange::VACANT.kind
                        && event.port == 0
                        && event.data == [0; 5]
                }
            };
            if !valid {
                return Err(StateError::InvalidScalar);
            }
            previous = event.at;
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, parameters: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, parameters)?;
        let at = cut.edge;
        if cut.domain != DomainId::Md
            || at > MAX_CUT
            || u64::from(s.tia.timing.h()) % 3 != (at / COLOUR_TICKS) % 3
            || s.board.events[0].at.is_some_and(|tick| tick < at)
            || s.sound.at() != at
            || s.tia.timing.boundary().is_some_and(|b| {
                b.at > at || b.at % CPU_TICKS != 0 || b.sequence > b.at / CPU_TICKS
            })
        {
            return Err(StateError::InvalidScalar);
        }
        let outputs = s.riot.port_a_outputs();
        let [left_jack, right_jack] = s.jacks;
        let right = right_jack.device;
        let blank = s.tia.timing.vblank_pins();
        let dumped = blank & 0x80 != 0;
        let [left_mate, right_mate] = mates(&s.jacks);
        let live = (u8::from(left_jack.trigger_high(outputs >> 4, left_mate))
            | (u8::from(right_jack.trigger_high(outputs & 15, right_mate)) << 1))
            & sensors(&s.guns.both());
        let serial_valid = if right.has_eeprom() {
            s.serial.valid(
                outputs,
                at / CPU_TICKS,
                eeprom::busy_cycles(parameters.config),
            )
        } else {
            s.serial == eeprom::Serial::COLD
        };
        if !s.pins.triggers.valid(blank)
            || s.pins.triggers.levels(0) != live
            || !left_jack.valid(outputs >> 4, dumped, at, left_mate)
            || !right_jack.valid(outputs & 15, dumped, at, right_mate)
            || !serial_valid
        {
            return Err(StateError::InvalidScalar);
        }
        validate_bus(s, at)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.riot.ram);
        if let Some(ram) = &self.cart.ram {
            f(ram);
        }
        if let Some(flash) = &self.cart.flash {
            f(flash);
        }
        self.cart.elf_blocks(&mut f);
        if let Some(image) = &self.ports.image {
            f(&image.working);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.riot.ram);
        if let Some(ram) = &mut self.cart.ram {
            f(ram);
        }
        if let Some(flash) = &mut self.cart.flash {
            f(flash);
        }
        self.cart.elf_blocks_mut(&mut f);
        if let Some(image) = &mut self.ports.image {
            f(&mut image.working);
        }
    }
}

fn describe<T: Pod, W: Put>(w: &mut W, path: [u8; 4], tag: [u8; 4]) {
    w.put(&path);
    w.put(&tag);
    version(tag).put(w);
    T::describe(w);
}

fn hash<T: Pod>(f: &mut impl FnMut([u8; 4], [u8; 4], u64), path: [u8; 4], tag: [u8; 4], value: &T) {
    f(path, tag, top_state::scalar_hash(path, tag, value));
}

fn validate_bus(s: &Scalars, at: u64) -> Result<(), StateError> {
    let mut cpu = Cpu::<M6507>::new(Registers::ZERO);
    cpu.load_scalars(&s.cpu);
    let Some((cycle, grant, timing)) = cpu.in_flight() else {
        let held = cpu
            .proposal()
            .is_some_and(top_6502::Proposal::would_read_now)
            && cpu.was_held()
            && (s.tia.timing.held() || (at % CPU_TICKS == 0 && s.tia.timing.h() == 0));
        return if s.board.tia_write.is_none()
            && match s.board.requested_at {
                Some(request) => held && request < at && request % CPU_TICKS == 0,
                None => at == 0 && cpu.proposal().is_some() && !cpu.was_held(),
            } {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        };
    };
    let end = grant
        .checked_add(CPU_TICKS)
        .ok_or(StateError::InvalidScalar)?;
    let strobe = end - 1;
    if grant % CPU_TICKS != 0
        || !(grant < at && at <= end)
        || timing != Timing::timed(strobe, strobe, end)
        || s.board
            .requested_at
            .is_none_or(|r| r > grant || r % CPU_TICKS != 0 || (r < grant) != cpu.was_held())
    {
        return Err(StateError::InvalidScalar);
    }
    let pending = match cycle.direction {
        Direction::Write(data) if at == end && cycle.pin_address & 0x10bf <= 0x2c => {
            Some([(cycle.pin_address & 0x3f) as u8, data])
        }
        _ => None,
    };
    if s.board.tia_write != pending {
        return Err(StateError::InvalidScalar);
    }
    // Before the strobe both callbacks remain due. At completion both must
    // already be captured. Exercise the frozen API on disposable state.
    let ready = at == end;
    let sample_due = cpu.sample(cycle.id, strobe, Lines::default()).is_ok();
    let effect_due = cpu.effect(cycle.id, strobe, |_| 0).is_ok();
    if sample_due == ready || effect_due == ready || cpu.complete(cycle.id, end).is_err() {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        visit(v, [0; 4], BOARD_CHUNK, &mut s.board)?;
        visit(v, CPU_PATH, CPU_CHUNK, &mut s.cpu)?;
        visit(v, TIA_PATH, TIA_CHUNK, &mut s.tia)?;
        visit(v, RIOT_PATH, RIOT_CHUNK, &mut s.riot)?;
        visit(v, CART_PATH, CART_CHUNK, &mut s.cart)?;
        visit(v, LEFT_PATH, JACK_CHUNK, &mut s.jacks[0])?;
        visit(v, RIGHT_PATH, JACK_CHUNK, &mut s.jacks[1])?;
        visit(v, INPUT_PATH, INPUT_CHUNK, &mut s.pins)?;
        visit(v, eeprom::PATH, SERIAL_CHUNK, &mut s.serial)?;
        visit(v, SOUND_PATH, SOUND_CHUNK, &mut s.sound)?;
        visit(v, GUN_PATH, GUN_CHUNK, &mut s.guns)
    }
}

fn visit<T: Pod, V: Visitor>(
    v: &mut V,
    path: [u8; 4],
    tag: [u8; 4],
    value: &mut T,
) -> Result<(), Error> {
    v.instance(
        path,
        &Schema {
            tag,
            version: version(tag),
            previous: None,
        },
        value,
    )
}

fn version(tag: [u8; 4]) -> u16 {
    match tag {
        BOARD_CHUNK => BOARD_VERSION,
        CART_CHUNK => CART_VERSION,
        TIA_CHUNK | INPUT_CHUNK => 2,
        JACK_CHUNK => 3,
        _ => 1,
    }
}

/// Reusable File staging and directory for an Atari 2600 console.
pub struct A2600FileTools {
    pub(super) scratch: Scratch<Machine>,
    pub(super) directory: Directory,
    pub(super) bound: usize,
}

impl A2600FileTools {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::super::{A2600, System, owner, prelude::*};
    use super::*;
    use crate::a2600::{
        ConsoleSwitch,
        tests::{boot, file, play, positional, program, tamper},
    };

    const PENDING_WRITE: u64 = 12 * CPU_TICKS;
    #[test]
    fn a2600_controller_chunks_are_locked_at_their_versions() {
        for (tag, digest) in [
            (BOARD_CHUNK, file::layout::<A2600BoardState>()),
            (JACK_CHUNK, file::layout::<top_a2600::io::Jack>()),
            (SOUND_CHUNK, file::layout::<TiaSound>()),
            (GUN_CHUNK, file::layout::<GunScalars>()),
        ] {
            top_state::file::assert_locked_layout(tag, version(tag), digest);
        }
    }

    #[test]
    fn a2600_malformed_images_leave_live_state_unchanged() {
        // LDA #0, STA VSYNC, STA $80, JAM. Stop the source with VSYNC pending.
        let rom = program(&[0xa9, 0, 0x85, 0, 0x85, 0x80, 0x02]);
        let config = Config::default();
        let mut live = boot(config, &rom);
        play(&mut live, PENDING_WRITE + 4 * CPU_TICKS);
        live.a2600_submit_switch(
            Time::md(PENDING_WRITE + 5 * CPU_TICKS),
            ConsoleSwitch::Reset,
            true,
        )
        .unwrap();
        let before = positional(&live);

        for (case, corrupt) in [
            (
                "horizontal counter",
                corrupt_horizontal_counter as fn(&mut System<A2600>),
            ),
            ("TIA write register", corrupt_tia_write),
            ("switch queue order", corrupt_switch_order),
            ("off-grid 6507 grant", corrupt_grant),
        ] {
            let mut source = boot(config, &rom);
            corrupt(&mut source);
            // Use the ordinary encoders so the malformed continuation has
            // correct framing and File checksums.
            assert_eq!(
                live.a2600_decode(&positional(&source), &mut live.state_scratch()),
                Err(StateError::InvalidScalar),
                "{case}: Positional decoder"
            );
            assert_eq!(positional(&live), before, "{case}: Positional rollback");
            assert_eq!(
                live.a2600_load_file(&file(&source), &mut live.a2600_file_tools().unwrap()),
                Err(file::Error::Scalar(StateError::InvalidScalar)),
                "{case}: File decoder"
            );
            assert_eq!(positional(&live), before, "{case}: File rollback");
        }
    }

    fn corrupt_horizontal_counter(source: &mut System<A2600>) {
        struct Bytes(Vec<u8>);
        impl Put for Bytes {
            fn put(&mut self, bytes: &[u8]) {
                self.0.extend_from_slice(bytes);
            }
        }
        let mut bytes = Bytes(Vec::new());
        tamper(source, |m| {
            m.tia.put(&mut bytes);
            // Horizontal count is the leading u16 in the TIA Positional scalar.
            bytes.0[..2].copy_from_slice(&top_tia::LINE_CLOCKS.to_be_bytes());
            m.tia.get(&mut bytes.0.as_slice()).unwrap();
        });
    }

    fn corrupt_tia_write(source: &mut System<A2600>) {
        play(source, PENDING_WRITE);
        tamper(source, |m| m.board.tia_write.as_mut().unwrap()[0] = 4);
    }

    fn corrupt_switch_order(source: &mut System<A2600>) {
        source
            .a2600_submit_switch(Time::md(2), ConsoleSwitch::Reset, true)
            .unwrap();
        source
            .a2600_submit_switch(Time::md(3), ConsoleSwitch::Reset, false)
            .unwrap();
        tamper(source, |m| m.board.events.swap(0, 1));
    }

    fn corrupt_grant(source: &mut System<A2600>) {
        let mut access = source.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let board = pass.machine_mut();
        let cycle = board.cpu.proposal().unwrap();
        board.cpu.hold(cycle.id, Lines::default()).unwrap();
        board
            .cpu
            .grant(
                cycle.id,
                1,
                Timing::timed(CPU_TICKS, CPU_TICKS, CPU_TICKS + 1),
            )
            .unwrap();
        board.board.requested_at = Some(0);
        pass.commit(Time::md(2));
    }
}
