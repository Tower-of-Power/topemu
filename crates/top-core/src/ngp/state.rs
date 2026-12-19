// SPDX-License-Identifier: MPL-2.0
//! ADR-0019. Keep board receipts and CPU continuations in separate instances.
use super::{
    Config, Cpu, EPOCH, Grid, Machine, Mcu, Ngp, Off, OffState, Source, System, Time, Z80,
    board::{Board, FLASH_PATH, PATH},
    sound,
};
use sha2::{Digest, Sha256};
use top_audio::ngp::NgpMixer;
use top_bus::RecordPhase;
use top_cart::ngp::Flash;
use top_ngp::{TICKS_PER_SECOND, rtc::Rtc};
use top_psg::t6w28::{T6w28, T6w28State};
use top_state::{
    Form, MemBlock, Pod, Put, Scratch, StateError, Stateful, describe_instance,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Schema, Visitor,
    },
    scalar_hash,
};

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: Board,
    #[id(2)]
    mcu: Mcu,
    #[id(3)]
    cpu: top_tlcs900::Scalars,
    #[id(4)]
    sound: top_z80::Z80State,
    #[id(5)]
    rtc: Rtc,
    #[id(6)]
    psg: T6w28State,
    #[id(7)]
    mixer: NgpMixer,
    #[id(8)]
    flash: Flash,
    #[id(9)]
    off: OffState,
}

impl Machine {
    pub(super) fn scalars(&self) -> Scalars {
        let mut s = Scalars {
            board: self.board,
            rtc: self.rtc,
            mcu: self.mcu,
            cpu: top_tlcs900::Scalars::COLD,
            sound: *self.sound.state(),
            psg: *self.audio.psg.state(),
            mixer: self.audio.mixer,
            flash: self.flash,
            off: self.off.state(),
        };
        self.save_scalars(&mut s);
        s
    }
}
impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"NGP ";
    const VERSION: u16 = 5;
    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, s: &mut Scalars) {
        s.board = self.board;
        s.rtc = self.rtc;
        s.mcu = self.mcu;
        self.cpu.save_scalars(&mut s.cpu);
        self.sound.save_scalars(&mut s.sound);
        self.audio.psg.save_scalars(&mut s.psg);
        self.audio.mixer.save_scalars(&mut s.mixer);
        s.flash = self.flash;
        self.off.save_scalars(&mut s.off);
    }
    fn load_scalars(&mut self, s: &Scalars) {
        self.board = s.board;
        self.rtc = s.rtc;
        self.mcu = s.mcu;
        self.cpu.load_scalars(&s.cpu);
        self.sound.load_scalars(&s.sound);
        self.audio.psg.load_scalars(&s.psg);
        self.audio.mixer.load_scalars(&s.mixer);
        self.flash = s.flash;
        self.off.load_scalars(&s.off);
        // A retained run replays from its recovery image. Pairs captured by the
        // withdrawn attempt must not be published twice.
        if let Some(capture) = &mut self.audio.output {
            capture.frames.clear();
        }
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.memory.work);
        f(&self.memory.shared);
        f(&self.memory.video);
        self.memory.flash.iter().flatten().for_each(f);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.memory.work);
        f(&mut self.memory.shared);
        f(&mut self.memory.video);
        self.memory.flash.iter_mut().flatten().for_each(f);
    }
    fn describe_instances<W: Put>(w: &mut W) {
        describe_seat_instances(b'N', w);
    }
    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        seat_scalar_instances(s, b'N', &mut f);
    }
    fn validate(s: &Scalars, c: &Config) -> Result<(), StateError> {
        validate_seat(s, c.model, &c.profile)
    }
    fn validate_cut(s: &Scalars, c: &Config, cut: Time) -> Result<(), StateError> {
        validate_seat_cut(s, c.model, &c.profile, cut)
    }
}

pub(super) fn validate_seat(
    s: &Scalars,
    model: super::Model,
    profile: &top_cart::ngp::Profile,
) -> Result<(), StateError> {
    Rtc::validate(&s.rtc, &())?;
    Off::validate(&s.off, &())?;
    Cpu::validate(&s.cpu, &())?;
    let mut cpu = Cpu::default();
    cpu.load_scalars(&s.cpu);
    s.mcu.validate_cpu(&cpu)?;
    Z80::validate(&s.sound, &sound::CONFIG)?;
    T6w28::validate(&s.psg, &())?;
    NgpMixer::validate(&s.mixer, &())?;
    s.flash.check(profile, None)?;
    let b = &s.board;
    let tx = &b.sound;
    Z80::validate_transaction(&s.sound, tx, 0)?;
    if b.pad > 127
        // Power is active low on the NMI pin, and the alarm line is INT0.
        || s.mcu.level(Source::Nmi) == b.power
        || s.mcu.level(Source::Int0) != s.rtc.line()
        || b.io[0] > 1
        || b.io[1] & !4 != 0
        || b.events.iter().flatten().any(|e| !e.valid())
        || b.events
            .windows(2)
            .any(|p| p[1].is_some_and(|e| p[0].is_none_or(|a| a.at > e.at)))
        || !tx.is_valid()
        || tx.phase() == RecordPhase::Effected
        || (tx.phase() == RecordPhase::Posted) != (b.retry != 0)
        || tx.phase() == RecordPhase::Posted && !sound::shared(tx.req())
        || !b.enabled && tx.phase() != RecordPhase::Idle && !tx.is_abandoned()
        || tx.phase() != RecordPhase::Idle
            && (tx.req().master != 1 || !Grid.is_live(tx.req().request))
        || tx.phase() == RecordPhase::Granted
            && (sound::timing(tx.req(), tx.timing().grant) != (tx.timing(), tx.charged())
                || sound::shared(tx.req()) && tx.timing().end != Some(b.shared_until))
        || b.beat.is_some_and(|beat| {
            !matches!(beat.req.bytes, 1 | 2)
                || beat.req.gear > 7
                || beat.req.address > 0xff_ffff
                || beat.req.states != 2 + u16::from(beat.req.descriptor.waits)
                || top_tlcs900::beat(beat.req.address, beat.req.bytes, beat.req.descriptor.wide)
                    != (beat.req.bytes, beat.req.lanes)
                || beat.mode_write
                    && (model != super::Model::Ngpc
                        || !beat.req.write
                        || beat.req.address != 0x87e2)
                || !beat.req.valid_end(beat.end)
                || b.grant(beat.req).checked_add(
                    top_tlcs900::period(beat.req.gear) * u64::from(beat.req.states),
                ) != Some(beat.end)
        })
        || b.beat
            .filter(|beat| !beat.abandoned)
            .map(|beat| (beat.req, beat.end))
            != s.mcu.outstanding().or_else(|| cpu.outstanding())
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

pub(super) fn validate_seat_cut(
    s: &Scalars,
    model: super::Model,
    profile: &top_cart::ngp::Profile,
    cut: Time,
) -> Result<(), StateError> {
    validate_seat(s, model, profile)?;
    let b = &s.board;
    let t = cut.edge;
    s.flash.check(profile, Some(t))?;
    let mut cpu = Cpu::default();
    cpu.load_scalars(&s.cpu);
    let sound_phase = Z80::validate_transaction(&s.sound, &b.sound, 0)?;
    let shared_grant = b.sound.phase() == RecordPhase::Granted && sound::shared(b.sound.req());
    if !Grid.is_live(cut)
        || !s.mcu.valid_at(t)
        || s.rtc.next < t
        || s.rtc.next - t > TICKS_PER_SECOND
        || !s.off.valid_at(t)
        || !b.kge.valid_at(t, model.kind())
        || s.mixer.frontier() != t
        || b.shared_until > t && !shared_grant && b.shared_m1_tail.is_none()
        || b.shared_m1_tail.is_some_and(|edge| {
            shared_grant || edge >= t || edge.saturating_add(sound::M1_TAIL) != b.shared_until
        })
        || b.retry.saturating_sub(t) >= u64::from(Grid::Z80.get())
        || b.events[0].is_some_and(|e| e.at < t)
        || b.beat
            .is_some_and(|beat| b.grant(beat.req) >= t || beat.end < t)
        || b.main_deadline(&s.mcu, &cpu).is_some_and(|next| next < t)
        || b.sound
            .pending_effect()
            .is_some_and(|effect| effect < t || b.sound.timing().grant >= t)
        || b.enabled && sound_phase.max(b.retry) < t
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        visit_seat(s, b'N', v)
    }
}

/// Build the 4-byte instance path for a seat prefix (`b'N'` standalone, `b'A'`/`b'B'` paired).
pub(super) const fn seat_path(prefix: u8, base: [u8; 4]) -> [u8; 4] {
    [prefix, base[1], base[2], base[3]]
}

pub(super) fn describe_seat_instances<W: Put>(prefix: u8, w: &mut W) {
    w.put(&seat_path(prefix, PATH));
    w.put(&Machine::CHUNK);
    Machine::VERSION.put(w);
    Board::describe(w);
    describe_instance::<Mcu, W>(seat_path(prefix, *b"NPMC"), w);
    describe_instance::<Rtc, W>(seat_path(prefix, *b"NPRT"), w);
    describe_instance::<Cpu, W>(seat_path(prefix, *b"NPTL"), w);
    describe_instance::<Z80, W>(seat_path(prefix, *b"NPZ8"), w);
    describe_instance::<T6w28, W>(seat_path(prefix, T6w28::PATH), w);
    describe_instance::<NgpMixer, W>(seat_path(prefix, NgpMixer::PATH), w);
    describe_instance::<Flash, W>(seat_path(prefix, FLASH_PATH), w);
    describe_instance::<Off, W>(seat_path(prefix, OFF_PATH), w);
}

pub(super) fn seat_scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(
    s: &Scalars,
    prefix: u8,
    mut f: F,
) {
    let p = |base| seat_path(prefix, base);
    f(
        p(PATH),
        Machine::CHUNK,
        scalar_hash(p(PATH), Machine::CHUNK, &s.board),
    );
    f(
        p(*b"NPMC"),
        Mcu::CHUNK,
        scalar_hash(p(*b"NPMC"), Mcu::CHUNK, &s.mcu),
    );
    f(
        p(*b"NPRT"),
        Rtc::CHUNK,
        scalar_hash(p(*b"NPRT"), Rtc::CHUNK, &s.rtc),
    );
    f(
        p(*b"NPTL"),
        Cpu::CHUNK,
        scalar_hash(p(*b"NPTL"), Cpu::CHUNK, &s.cpu),
    );
    f(
        p(*b"NPZ8"),
        Z80::CHUNK,
        scalar_hash(p(*b"NPZ8"), Z80::CHUNK, &s.sound),
    );
    f(
        p(T6w28::PATH),
        T6w28::CHUNK,
        scalar_hash(p(T6w28::PATH), T6w28::CHUNK, &s.psg),
    );
    f(
        p(NgpMixer::PATH),
        NgpMixer::CHUNK,
        scalar_hash(p(NgpMixer::PATH), NgpMixer::CHUNK, &s.mixer),
    );
    f(
        p(FLASH_PATH),
        Flash::CHUNK,
        scalar_hash(p(FLASH_PATH), Flash::CHUNK, &s.flash),
    );
    f(
        p(OFF_PATH),
        Off::CHUNK,
        scalar_hash(p(OFF_PATH), Off::CHUNK, &s.off),
    );
}

pub(super) fn visit_seat<V: Visitor>(s: &mut Scalars, prefix: u8, v: &mut V) -> Result<(), Error> {
    let p = |base| seat_path(prefix, base);
    v.instance(
        p(PATH),
        &Schema {
            tag: Machine::CHUNK,
            version: Machine::VERSION,
            previous: None,
        },
        &mut s.board,
    )?;
    v.instance(
        p(*b"NPMC"),
        &Schema {
            tag: Mcu::CHUNK,
            version: Mcu::VERSION,
            previous: None,
        },
        &mut s.mcu,
    )?;
    v.instance(
        p(*b"NPRT"),
        &Schema {
            tag: Rtc::CHUNK,
            version: Rtc::VERSION,
            previous: None,
        },
        &mut s.rtc,
    )?;
    s.cpu.visit_file(p(*b"NPTL"), v)?;
    s.sound.visit_file(p(*b"NPZ8"), v)?;
    v.instance(
        p(T6w28::PATH),
        &Schema {
            tag: T6w28::CHUNK,
            version: T6w28::VERSION,
            previous: None,
        },
        &mut s.psg,
    )?;
    v.instance(
        p(NgpMixer::PATH),
        &Schema {
            tag: NgpMixer::CHUNK,
            version: NgpMixer::VERSION,
            previous: None,
        },
        &mut s.mixer,
    )?;
    v.instance(
        p(FLASH_PATH),
        &Schema {
            tag: Flash::CHUNK,
            version: Flash::VERSION,
            previous: None,
        },
        &mut s.flash,
    )?;
    v.instance(
        p(OFF_PATH),
        &Schema {
            tag: Off::CHUNK,
            version: Off::VERSION,
            previous: None,
        },
        &mut s.off,
    )
}

/// Instance path of the BIOS off path tracker (ADR-0019 Power and shutdown sequence).
const OFF_PATH: [u8; 4] = *b"NPSD";

struct Media {
    board: [u8; 2],
    boot: [u8; 59],
    profile: [u8; 40],
    normalized: [u8; 32],
    bios: [u8; 20],
    images: [file::Medium; 2],
}
impl Media {
    fn new(c: &Config) -> Self {
        Self {
            boot: c.boot.bytes(),
            board: [c.model as u8, u8::from(c.synthetic)],
            bios: sha1::Sha1::digest(&c.bios).into(),
            profile: c.profile.identity(),
            normalized: c.images,
            images: [&c.bios, &c.cart].map(|image| file::Medium {
                hash: Sha256::digest(image).into(),
                len: image.len() as u64,
            }),
        }
    }
    fn with<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 1,
            release: EPOCH,
            power: file::PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "NGP board and fixture",
                    bytes: &self.board,
                },
                IdentityField {
                    name: "NGP RTC inputs, start calendar and initial profile",
                    bytes: &self.boot,
                },
                IdentityField {
                    name: "NGP firmware SHA-1",
                    bytes: &self.bios,
                },
                IdentityField {
                    name: "NGP cartridge flash geometry and timing",
                    bytes: &self.profile,
                },
                IdentityField {
                    name: "NGP normalized cartridge image SHA-256",
                    bytes: &self.normalized,
                },
                IdentityField {
                    name: "NGP tie, cut, input and audio revisions",
                    bytes: &[1, 1, 1, 1],
                },
            ],
            manifest: &self.images,
        })
    }
}

impl System<Ngp> {
    #[must_use]
    pub const fn ngp_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.machine.configuration_fingerprint(),
            self.machine.behaviour_epoch(),
            self.machine.schema_digest(),
        )
    }
    #[must_use]
    pub const fn ngp_positional_size(&self) -> usize {
        top_state::size_bound(&self.machine)
    }
    /// # Errors
    /// Reports short buffers and provisional states.
    pub fn save_ngp_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }
    /// # Errors
    /// Rejects an incompatible image before changing the machine.
    pub fn load_ngp_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        if bytes.len() != self.ngp_positional_size() {
            return Err(StateError::Envelope);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            bytes,
            scratch,
            Machine::validate_cut,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
    /// # Errors
    /// Reports size overflow or layout errors.
    pub fn ngp_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), Error> {
        Media::new(&self.machine.sys.config)
            .with(|id| file::buffer_requirements(&self.machine, id, scratch))
    }
    /// # Errors
    /// Reports incompatible layouts and short buffers.
    pub fn save_ngp_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, Error> {
        Media::new(&self.machine.sys.config)
            .with(|id| file::encode(&self.machine, id, out, scratch))
    }
    /// Save a File with frontend slot metadata chunks.
    /// # Errors
    /// Reports incompatible layouts, invalid chunks and short buffers.
    pub fn save_ngp_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        Media::new(&self.machine.sys.config)
            .with(|id| file::encode_with_session(&self.machine, id, out, scratch, chunks))
    }
    /// # Errors
    /// Rejects invalid files without importing partial state.
    pub fn load_ngp_file(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
        dir: &mut Directory,
    ) -> Result<LoadReport, Error> {
        let report = Media::new(&self.machine.sys.config).with(|id| {
            file::decode(
                &mut self.machine,
                id,
                bytes,
                scratch,
                dir,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}
