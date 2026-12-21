// SPDX-License-Identifier: MPL-2.0
//! Incremental SCB renderer. The register, pen and timing contracts are in
//! the crate header, particularly quirks 1–7 (U-2230 through U-2247).
//! Each transition commits its RAM effects in order, then publishes its
//! debt. Only elapsed debt is batched, up to a caller-supplied exclusive cut.

use top_state::Pod;

use super::{STOP, Suzy};

const TILTACUM: usize = 0x02;
const HOFF: usize = 0x04;
const VOFF: usize = 0x06;
const VIDBAS: usize = 0x08;
const COLLBAS: usize = 0x0a;
const SCBNEXT: usize = 0x10;
const SPRDLINE: usize = 0x12;
const HPOSSTRT: usize = 0x14;
const VPOSSTRT: usize = 0x16;
const HSIZ: usize = 0x18;
const VSIZ: usize = 0x1a;
const STRETCH: usize = 0x1c;
const TILT: usize = 0x1e;
const SPRDOFF: usize = 0x20;
const SPRVPOS: usize = 0x22;
const COLLOFF: usize = 0x24;
const VSIZACUM: usize = 0x26;
const HSIZOFF: usize = 0x28;
const VSIZOFF: usize = 0x2a;
const SCBADR: usize = 0x2c;
const PROCADR: usize = 0x2e;

const SKIP: u8 = 4;
const REUSE_PENS: u8 = 8;
const DONT_COLLIDE: u8 = 0x20;
const VSTRETCH: u8 = 0x10;
const EVERON: u8 = 4;
const DMA_TICKS: u64 = 28;
const WIDTH: i32 = 160;
const HEIGHT: i32 = 102;

/// A physical DRAM access by the sprite engine, in issue order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamAccess {
    Read(u16),
    Write(u16, u8),
}

/// Passive facts from the sprite engine, emitted in execution order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteTrace {
    Begin(u16),
    /// A pixel store and the live register defining its destination.
    DrawWrite {
        address: u16,
        value: u8,
        base: u16,
        collision: bool,
    },
    Setup {
        sizes: [u16; 4],
        pens: [u8; 16],
    },
    Pixel {
        x: u8,
        y: u8,
        pen: u8,
        paints: bool,
    },
    /// A serial debt was opened. A skipped link can also restore 48
    /// control ticks to the preceding sprite, after its own prefix byte.
    Charge {
        work: SpriteWork,
        previous_offset: bool,
    },
    Spent {
        ticks: u32,
        pipeline: bool,
    },
    End {
        next: u16,
        stop_on_current: bool,
        collision: Option<u8>,
        everon_flag: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SpriteWork {
    Setup,
    Offset,
    Data,
}

/// A sprite strobe requiring a DRAM response, or an observation with no response.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteBusEvent {
    Ram(RamAccess),
    Trace(SpriteTrace),
}

fn draw_write<const TRACE: bool>(
    bus: &mut impl FnMut(SpriteBusEvent) -> u8,
    address: u16,
    value: u8,
    base: u16,
    collision: bool,
) {
    bus(SpriteBusEvent::Ram(RamAccess::Write(address, value)));
    if TRACE {
        bus(SpriteBusEvent::Trace(SpriteTrace::DrawWrite {
            address,
            value,
            base,
            collision,
        }));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    Header = 0,
    Setup = 1,
    Palette = 2,
    Quadrant = 3,
    Offset = 4,
    Row = 5,
    Decode = 6,
    Output = 7,
    Transform = 8,
    Deposit = 9,
    Link = 10,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpriteType {
    BackgroundShadow,
    BackgroundNoCollision,
    BoundaryShadow,
    Boundary,
    Normal,
    NonCollideable,
    XorShadow,
    Shadow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Collision {
    None,
    Replace,
    Preserve,
    Detect,
}

impl SpriteType {
    const fn decode(ctl: u8) -> Self {
        match ctl & 7 {
            0 => Self::BackgroundShadow,
            1 => Self::BackgroundNoCollision,
            2 => Self::BoundaryShadow,
            3 => Self::Boundary,
            4 => Self::Normal,
            5 => Self::NonCollideable,
            6 => Self::XorShadow,
            7 => Self::Shadow,
            _ => unreachable!(),
        }
    }

    const fn detects(self) -> bool {
        matches!(
            self,
            Self::BoundaryShadow | Self::Boundary | Self::Normal | Self::XorShadow | Self::Shadow
        )
    }

    const fn paints(self, pen: u8) -> bool {
        matches!(self, Self::BackgroundShadow | Self::BackgroundNoCollision)
            || (pen != 0 && !(pen == 15 && matches!(self, Self::BoundaryShadow | Self::Boundary)))
    }

    const fn collision(self, pen: u8) -> Collision {
        match self {
            Self::BackgroundShadow if pen == 14 => Collision::Preserve,
            Self::BackgroundShadow => Collision::Replace,
            Self::BackgroundNoCollision | Self::NonCollideable => Collision::None,
            Self::BoundaryShadow | Self::Shadow | Self::XorShadow if pen == 14 => {
                Collision::Preserve
            }
            Self::BoundaryShadow
            | Self::Boundary
            | Self::Normal
            | Self::Shadow
            | Self::XorShadow => {
                if pen == 0 {
                    Collision::None
                } else {
                    Collision::Detect
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent SCB and link latches.
pub(super) struct Engine {
    #[id(1)]
    phase: Phase,
    #[id(2)]
    debt: u32,
    #[id(3)]
    stolen: u8,
    #[id(4)]
    field: u8,
    #[id(5)]
    linked: bool,
    #[id(6)]
    history: bool,
    #[id(7)]
    first: u8,
    #[id(8)]
    quadrant: u8,
    #[id(9)]
    ctl: [u8; 3],
    #[id(10)]
    x: u16,
    #[id(11)]
    y: u16,
    #[id(12)]
    line: u8,
    #[id(13)]
    copies: u8,
    #[id(14)]
    copy: u8,
    #[id(15)]
    max_id: u8,
    #[id(16)]
    everon: bool,
    #[id(17)]
    row: Row,
    #[id(18)]
    subsequent: bool,
    #[id(19)]
    short_control: bool,
    #[id(20)]
    pipeline_debt: u32,
}

impl Engine {
    pub(super) const COLD: Self = Self {
        phase: Phase::Header,
        debt: 0,
        stolen: 0,
        field: 0,
        linked: false,
        history: false,
        first: 0,
        quadrant: 0,
        ctl: [0; 3],
        x: 0,
        y: 0,
        line: 0,
        copies: 0,
        copy: 0,
        max_id: 0,
        everon: false,
        row: Row::COLD,
        subsequent: false,
        short_control: false,
        pipeline_debt: 0,
    };

    pub(super) const fn phase_tag(&self) -> u8 {
        self.phase as u8
    }

    pub(super) const fn debt(&self) -> u32 {
        self.debt
    }

    pub(super) const fn stolen(&self) -> u8 {
        self.stolen
    }

    pub(super) const fn everon(&self) -> bool {
        self.everon
    }

    pub(super) const fn max_id(&self) -> u8 {
        self.max_id
    }

    const fn depth(&self) -> u8 {
        (self.ctl[0] >> 6) + 1
    }

    const fn reload(&self) -> u8 {
        (self.ctl[1] >> 4) & 3
    }

    fn setup_end(&self) -> u8 {
        [11, 15, 17, 19][usize::from(self.reload())]
    }

    const fn literal(&self) -> bool {
        self.ctl[1] & 0x80 != 0
    }

    const fn kind(&self) -> SpriteType {
        SpriteType::decode(self.ctl[0])
    }

    const fn corner(&self) -> u8 {
        (self.first + self.quadrant) & 3
    }

    const fn right(&self) -> bool {
        self.rightward(self.corner())
    }

    const fn rightward(&self, corner: u8) -> bool {
        (corner < 2) != (self.ctl[0] & 0x20 != 0)
    }

    const fn down(&self) -> bool {
        self.downward(self.corner())
    }

    const fn downward(&self, corner: u8) -> bool {
        matches!(corner, 0 | 3) != (self.ctl[0] & 0x10 != 0)
    }

    const fn warm(&self) -> bool {
        self.linked || self.history || self.copy != 0
    }

    const fn repeated(&self) -> bool {
        self.linked || self.copy != 0
    }

    const fn painting(&self) -> bool {
        matches!(self.phase, Phase::Decode | Phase::Output)
    }

    pub(super) fn valid(&self) -> bool {
        self.first < 4
            && self.quadrant <= 4
            && (self.quadrant < 4 || matches!(self.phase, Phase::Deposit | Phase::Link))
            && self.copy <= self.copies
            && self.max_id < 16
            && self.debt <= 2_000_000
            && self.pipeline_debt <= self.row.charged
            && self.stolen < 38
            && match self.phase {
                Phase::Header => self.field < 5,
                Phase::Setup => (5..self.setup_end()).contains(&self.field),
                Phase::Palette => self.field < 8,
                Phase::Row | Phase::Decode | Phase::Output | Phase::Transform => {
                    self.line >= 2 && self.copy < self.copies
                }
                Phase::Quadrant | Phase::Offset | Phase::Deposit | Phase::Link => true,
            }
            && self.row.valid()
            && (!self.painting()
                || (self.row.bytes < self.line
                    && (0..HEIGHT).contains(&self.row.y)
                    && ((self.phase == Phase::Output) == (self.row.repeats != 0))
                    && u32::from(self.row.first_x)
                        .checked_add(if self.right() { self.row.visible } else { 0 })
                        .is_some_and(|end| end <= 160)
                    && (self.right() || self.row.visible <= u32::from(self.row.first_x) + 1)))
    }
}

// One generated row. Counts are relative to traversal, unless named screen.
// The bit reservoir holds unread low bits and never fetches past the offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent decoder and merger latches.
struct Row {
    #[id(1)]
    bytes: u8,
    #[id(2)]
    reservoir: u16,
    #[id(3)]
    bits: u8,
    #[id(4)]
    packet: u8,
    #[id(5)]
    run: bool,
    #[id(6)]
    run_ready: bool,
    #[id(7)]
    pen: u8,
    #[id(8)]
    repeats: u16,
    #[id(9)]
    hsiz: u16,
    #[id(10)]
    fraction: u16,
    #[id(11)]
    x: i32,
    #[id(12)]
    y: i32,
    #[id(13)]
    decoded: u32,
    #[id(14)]
    outputs: u32,
    #[id(15)]
    visible: u32,
    #[id(16)]
    clipped: bool,
    #[id(17)]
    first_x: u8,
    #[id(18)]
    last_pen: u8,
    #[id(19)]
    lcd: bool,
    #[id(20)]
    vread: u32,
    #[id(21)]
    vwrite: u32,
    #[id(22)]
    slots: u32,
    #[id(23)]
    cread: u32,
    #[id(24)]
    cwrite: u32,
    #[id(25)]
    pipeline: u32,
    #[id(26)]
    detect: u32,
    #[id(27)]
    xor: u32,
    #[id(28)]
    bus: u32,
    #[id(29)]
    base: u32,
    #[id(30)]
    charged: u32,
    #[id(31)]
    headers: u32,
    #[id(32)]
    commands: u32,
    #[id(33)]
    seen_run: bool,
    #[id(34)]
    builder: i32,
    #[id(35)]
    stalls: u32,
    #[id(36)]
    packet_start: u32,
    #[id(37)]
    packet_visible: u32,
}

impl Row {
    const COLD: Self = Self {
        bytes: 0,
        reservoir: 0,
        bits: 0,
        packet: 0,
        run: false,
        run_ready: false,
        pen: 0,
        repeats: 0,
        hsiz: 0,
        fraction: 0,
        x: 0,
        y: 0,
        decoded: 0,
        outputs: 0,
        visible: 0,
        clipped: false,
        first_x: 0,
        last_pen: 0,
        lcd: false,
        vread: 0,
        vwrite: 0,
        slots: 0,
        cread: 0,
        cwrite: 0,
        pipeline: 0,
        detect: 0,
        xor: 0,
        bus: 0,
        base: 0,
        charged: 0,
        headers: 0,
        commands: 0,
        seen_run: false,
        builder: 0,
        stalls: 0,
        packet_start: 0,
        packet_visible: 0,
    };

    fn valid(&self) -> bool {
        self.bytes <= 254
            && self.bits <= 12
            && u32::from(self.reservoir) < (1 << self.bits)
            && self.packet <= 16
            && (!self.run_ready || self.run)
            && self.pen < 16
            && self.last_pen < 16
            && self.repeats <= 511
            && (-34_000..=34_000).contains(&self.x)
            && (-32_768..=32_768).contains(&self.y)
            && self.decoded <= 6_496
            && self.outputs <= 34_000
            && self.visible <= 160
            && self.visible <= self.outputs
            && self.first_x < 160
            && self.slots <= 81
            && (self.cread | self.cwrite | self.pipeline) & !0x000f_ffff == 0
            && self.detect & !self.pipeline == 0
            && self.xor <= self.visible
            && self.bus <= 2_000_000
            && self.charged <= 2_000_000
            && matches!(self.base, 0 | 24 | 70)
            && self.headers <= 406
            && self.commands <= 1_624
            && (-1_624..=1_624).contains(&self.builder)
            && self.stalls <= 1_624
            && self.packet_start <= self.outputs
            && self.packet_visible <= self.visible
    }

    fn shift(&mut self, count: u8) -> u8 {
        self.bits -= count;
        let result = self.reservoir >> self.bits;
        self.reservoir &= (1 << self.bits) - 1;
        u8::try_from(result).expect("sprite field is at most five bits")
    }
}

impl Suzy {
    fn put_word(&mut self, at: usize, value: u16) {
        self.words[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    /// Advance while Suzy owns the bus. The caller must bound the interval
    /// by the next competing event or observation. Returns true on completion.
    pub fn advance_sprites(&mut self, ticks: u32, mut ram: impl FnMut(RamAccess) -> u8) -> bool {
        self.advance_sprite_bus_counted::<false>(ticks, |event| match event {
            SpriteBusEvent::Ram(access) => ram(access),
            SpriteBusEvent::Trace(_) => 0,
        })
        .0
    }

    /// Play-mode sprite advance returning `(completed, ticks_consumed)`.
    pub fn advance_sprites_play(
        &mut self,
        ticks: u32,
        mut ram: impl FnMut(RamAccess) -> u8,
    ) -> (bool, u32) {
        self.advance_sprite_bus_counted::<false>(ticks, |event| match event {
            SpriteBusEvent::Ram(access) => ram(access),
            SpriteBusEvent::Trace(_) => 0,
        })
    }

    /// Advance with the same timing and RAM transactions, emitting passive SCB facts.
    pub fn advance_sprites_observed(
        &mut self,
        ticks: u32,
        bus: impl FnMut(SpriteBusEvent) -> u8,
    ) -> bool {
        self.advance_sprite_bus_counted::<true>(ticks, bus).0
    }

    fn advance_sprite_bus_counted<const TRACE: bool>(
        &mut self,
        mut ticks: u32,
        mut bus: impl FnMut(SpriteBusEvent) -> u8,
    ) -> (bool, u32) {
        let start = ticks;
        if !self.eligible() {
            return (false, 0);
        }
        while ticks != 0 {
            if self.sprite.lcd_debt != 0 {
                self.grant_lcd();
            }
            let e = &mut self.sprite.engine;
            if e.stolen != 0 {
                let elapsed = ticks.min(u32::from(e.stolen));
                ticks -= elapsed;
                e.stolen -= u8::try_from(elapsed).expect("bounded grant");
            } else if e.debt != 0 {
                let elapsed = ticks.min(e.debt);
                ticks -= elapsed;
                e.debt -= elapsed;
                if TRACE {
                    bus(SpriteBusEvent::Trace(SpriteTrace::Spent {
                        ticks: elapsed,
                        pipeline: false,
                    }));
                }
            } else if e.pipeline_debt != 0 {
                let elapsed = ticks.min(e.pipeline_debt);
                ticks -= elapsed;
                e.pipeline_debt -= elapsed;
                if TRACE {
                    bus(SpriteBusEvent::Trace(SpriteTrace::Spent {
                        ticks: elapsed,
                        pipeline: true,
                    }));
                }
            } else {
                let phase = if TRACE { e.phase } else { Phase::Header };
                let previous_offset = TRACE
                    && phase == Phase::Header
                    && e.field == 4
                    && e.short_control
                    && e.ctl[1] & SKIP != 0;
                if TRACE && let Some(trace) = self.sprite_trace_before_step(phase) {
                    bus(SpriteBusEvent::Trace(trace));
                }
                let done = self.sprite_step::<TRACE>(&mut bus);
                if TRACE && self.sprite.engine.debt != 0 {
                    let work = match phase {
                        Phase::Header | Phase::Setup | Phase::Palette => SpriteWork::Setup,
                        Phase::Offset | Phase::Deposit => SpriteWork::Offset,
                        Phase::Quadrant
                        | Phase::Row
                        | Phase::Decode
                        | Phase::Output
                        | Phase::Transform
                        | Phase::Link => SpriteWork::Data,
                    };
                    bus(SpriteBusEvent::Trace(SpriteTrace::Charge {
                        work,
                        previous_offset,
                    }));
                }
                if done {
                    self.sprite.go &= EVERON;
                    self.sprite.busy = false;
                    self.sprite.lcd_debt = 0;
                    self.sprite.engine = Engine::COLD;
                    return (true, start - ticks + 1);
                }
            }
        }
        (false, start)
    }

    fn sprite_trace_before_step(&self, phase: Phase) -> Option<SpriteTrace> {
        let e = &self.sprite.engine;
        match phase {
            Phase::Header if e.field == 0 => Some(SpriteTrace::Begin(self.sprite.scb)),
            Phase::Quadrant if e.quadrant == 0 => Some(SpriteTrace::Setup {
                sizes: [HSIZ, VSIZ, STRETCH, TILT].map(|reg| self.word(reg)),
                pens: self.sprite.pens,
            }),
            Phase::Output
                if !e.row.clipped
                    && (0..WIDTH).contains(&e.row.x)
                    && (0..HEIGHT).contains(&e.row.y) =>
            {
                Some(SpriteTrace::Pixel {
                    x: u8::try_from(e.row.x).expect("visible x"),
                    y: u8::try_from(e.row.y).expect("visible y"),
                    pen: e.row.pen,
                    paints: e.kind().paints(e.row.pen),
                })
            }
            Phase::Link => {
                let active = e.ctl[1] & SKIP == 0;
                Some(SpriteTrace::End {
                    next: self.word(SCBNEXT),
                    stop_on_current: self.system & STOP != 0,
                    collision: (active && e.kind().detects() && self.collision_enabled())
                        .then_some(e.max_id),
                    everon_flag: (active && self.sprite.go & EVERON != 0).then_some(!e.everon),
                })
            }
            Phase::Header
            | Phase::Setup
            | Phase::Palette
            | Phase::Quadrant
            | Phase::Offset
            | Phase::Row
            | Phase::Decode
            | Phase::Output
            | Phase::Transform
            | Phase::Deposit => None,
        }
    }

    fn sprite_step<const TRACE: bool>(
        &mut self,
        bus: &mut impl FnMut(SpriteBusEvent) -> u8,
    ) -> bool {
        let ram = &mut |access| bus(SpriteBusEvent::Ram(access));
        match self.sprite.engine.phase {
            Phase::Header => self.header(ram),
            Phase::Setup => self.setup(ram),
            Phase::Palette => self.palette(ram),
            Phase::Quadrant => self.quadrant(),
            Phase::Offset => self.offset(ram),
            Phase::Row => self.begin_row(),
            Phase::Decode => self.decode(ram),
            Phase::Output => self.output::<TRACE>(bus),
            Phase::Transform => self.transform(),
            Phase::Deposit => self.deposit(ram),
            Phase::Link => return self.link(),
        }
        false
    }

    fn header(&mut self, ram: &mut impl FnMut(RamAccess) -> u8) {
        let scb = self.sprite.scb;
        let field = self.sprite.engine.field;
        if field == 0 {
            self.put_word(SCBADR, scb);
        }
        let byte = ram(RamAccess::Read(scb.wrapping_add(u16::from(field))));
        if field < 3 {
            self.control[usize::from(field)] = byte;
            self.sprite.engine.ctl[usize::from(field)] = byte;
        } else {
            self.words[SCBNEXT + usize::from(field - 3)] = byte;
        }
        let e = &mut self.sprite.engine;
        e.field += 1;
        e.debt = 2;
        if e.field == 5 {
            if e.ctl[1] & SKIP != 0 {
                if e.short_control {
                    e.debt += 48;
                }
                e.phase = Phase::Link;
            } else {
                e.phase = Phase::Setup;
                if e.subsequent {
                    e.debt += 35;
                }
            }
            e.short_control = false;
        }
    }

    fn setup(&mut self, ram: &mut impl FnMut(RamAccess) -> u8) {
        let field = self.sprite.engine.field;
        let byte = ram(RamAccess::Read(
            self.sprite.scb.wrapping_add(u16::from(field)),
        ));
        self.words[SPRDLINE + usize::from(field - 5)] = byte;
        let e = &mut self.sprite.engine;
        e.field += 1;
        e.debt = 2;
        if e.field == e.setup_end() {
            let reload = e.reload();
            self.sprite.engine.phase = if e.ctl[1] & REUSE_PENS == 0 {
                Phase::Palette
            } else {
                Phase::Quadrant
            };
            self.sprite.engine.field = 0;
            if reload < 2 {
                self.put_word(STRETCH, 0);
            }
            if reload < 3 {
                self.put_word(TILT, 0);
            }
            self.put_word(TILTACUM, 0);
            let x = self.word(HPOSSTRT).wrapping_sub(self.word(HOFF));
            let y = self.word(VPOSSTRT).wrapping_sub(self.word(VOFF));
            self.sprite.engine.x = x;
            self.sprite.engine.y = y;
            self.put_word(HPOSSTRT, x);
            self.put_word(VPOSSTRT, y);
            self.sprite.engine.first = [0, 3, 1, 2][usize::from(self.sprite.engine.ctl[1] & 3)];
        }
    }

    fn palette(&mut self, ram: &mut impl FnMut(RamAccess) -> u8) {
        let e = &mut self.sprite.engine;
        let start = self.sprite.scb.wrapping_add(u16::from(e.setup_end()));
        let index = usize::from(e.field) * 2;
        let count = if start & 0xff == 0xfa { 6 } else { 8 };
        let address = start.wrapping_add(u16::from(e.field));
        let byte = ram(RamAccess::Read(address));
        self.sprite.pens[index] = byte >> 4;
        self.sprite.pens[index + 1] = byte & 15;
        e.field += 1;
        e.debt = 1;
        if e.field == count {
            e.debt += u32::from(8 - count);
            e.phase = Phase::Quadrant;
        }
        self.put_word(PROCADR, address.wrapping_add(1));
    }

    fn quadrant(&mut self) {
        let e = &self.sprite.engine;
        let y = offset_axis(e.y, e.down(), e.downward(e.first));
        let seed = if matches!(e.corner(), 0 | 3) {
            self.word(VSIZOFF)
        } else {
            0
        };
        self.put_word(SPRVPOS, y);
        self.put_word(VSIZACUM, seed);
        self.sprite.engine.phase = Phase::Offset;
    }

    fn offset(&mut self, ram: &mut impl FnMut(RamAccess) -> u8) {
        let cursor = self.word(SPRDLINE);
        let line = ram(RamAccess::Read(cursor));
        self.put_word(SPRDOFF, u16::from(line));
        self.put_word(PROCADR, cursor.wrapping_add(1));
        let linked = self.system & STOP == 0 && self.word(SCBNEXT) >= 0x100;
        let price = self.offset_cost(line);
        let e = &mut self.sprite.engine;
        e.debt = price;
        e.line = line;
        match line {
            0 => {
                e.phase = Phase::Deposit;
                e.short_control = linked;
                e.debt += if linked { 6 } else { 54 };
            }
            1 => {
                e.quadrant += 1;
                e.phase = if e.quadrant == 4 {
                    Phase::Deposit
                } else {
                    Phase::Quadrant
                };
                e.debt += 54;
                self.put_word(SPRDLINE, cursor.wrapping_add(1));
            }
            2..=255 => self.scale_record(),
        }
    }

    fn offset_cost(&self, line: u8) -> u32 {
        let e = &self.sprite.engine;
        let copies = self.word(VSIZACUM).wrapping_add(self.word(VSIZ)) >> 8;
        let x = signed(offset_axis(e.x, e.right(), e.rightward(e.first)));
        if line >= 2
            && e.literal()
            && e.depth() == 1
            && e.history
            && copies != 0
            && !away(x, WIDTH, e.right())
            && (0..HEIGHT).contains(&signed(self.word(SPRVPOS)))
        {
            5
        } else {
            2
        }
    }

    fn scale_record(&mut self) {
        let sum = self.word(VSIZACUM).wrapping_add(self.word(VSIZ));
        let [fraction, copies] = sum.to_le_bytes();
        self.put_word(VSIZACUM, u16::from(fraction));
        let e = &mut self.sprite.engine;
        e.copies = copies;
        e.copy = 0;
        if copies == 0 {
            e.debt += 18;
            self.finish_record();
        } else {
            e.phase = Phase::Row;
        }
    }

    fn begin_row(&mut self) {
        let e = &self.sprite.engine;
        let x = offset_axis(e.x, e.right(), e.rightward(e.first));
        let y = signed(self.word(SPRVPOS));
        let horizontal_away = away(signed(x), WIDTH, e.right());
        let vertical_away = away(y, HEIGHT, e.down());
        if vertical_away {
            // These copies have no source reads or waits. Fold size and Y
            // updates and preserve the signed tilt carry at every row.
            self.move_rows(e.copies - e.copy);
            self.finish_record();
            return;
        }
        if horizontal_away || !(0..HEIGHT).contains(&y) {
            self.sprite.engine.debt = 46;
            self.sprite.engine.row = Row::COLD;
            self.sprite.engine.phase = Phase::Transform;
            return;
        }
        let hsiz = self.word(HSIZ);
        let packed_fast = !e.literal() && (e.copy != 0 || (e.warm() && hsiz == 0x100));
        let span = if e.right() {
            WIDTH - signed(x)
        } else {
            signed(x) + 1
        };
        let scaled = (u32::from(4 * u16::from(e.line - 1) - 1) * u32::from(hsiz)) >> 8;
        let base = if packed_fast {
            24
        } else if e.literal()
            && ((e.depth() == 1 && e.warm())
                || (e.depth() == 3 && e.repeated())
                || (e.depth() == 2
                    && e.copy != 0
                    && i32::try_from(scaled).expect("scaled row") <= span))
        {
            70
        } else {
            0
        };
        let bus = if packed_fast { 12 } else { 60 };
        self.sprite.engine.row = Row {
            hsiz,
            fraction: if e.corner() < 2 {
                self.word(HSIZOFF)
            } else {
                0
            },
            x: signed(x),
            y,
            bus,
            base,
            ..Row::COLD
        };
        self.put_word(PROCADR, self.word(SPRDLINE).wrapping_add(1));
        self.sprite.engine.phase = Phase::Decode;
        self.charge_row(false);
    }
}

fn signed(word: u16) -> i32 {
    i32::from(i16::from_le_bytes(word.to_le_bytes()))
}

const fn offset_axis(origin: u16, forward: bool, initial: bool) -> u16 {
    if forward == initial {
        origin
    } else if forward {
        origin.wrapping_add(1)
    } else {
        origin.wrapping_sub(1)
    }
}

const fn away(position: i32, limit: i32, forward: bool) -> bool {
    if forward {
        position >= limit
    } else {
        position < 0
    }
}

impl Suzy {
    fn decode(&mut self, ram: &mut impl FnMut(RamAccess) -> u8) {
        let e = &self.sprite.engine;
        let width = if !e.literal() && e.row.packet == 0 {
            5
        } else {
            e.depth()
        };
        if !e.literal() && e.row.run_ready && e.row.packet != 0 {
            self.scale_pen();
        } else if remaining_bits(e) <= u16::from(width) {
            self.end_row();
        } else if e.row.bits < width {
            self.source_byte(ram);
        } else if !e.literal() && e.row.packet == 0 {
            self.packet();
        } else {
            let raw = self.sprite.engine.row.shift(width);
            let row = &mut self.sprite.engine.row;
            row.pen = self.sprite.pens[usize::from(raw)];
            row.run_ready = row.run;
            self.scale_pen();
        }
    }

    fn source_byte(&mut self, ram: &mut impl FnMut(RamAccess) -> u8) {
        let addr = self.word(PROCADR);
        let value = ram(RamAccess::Read(addr));
        self.put_word(PROCADR, addr.wrapping_add(1));
        let e = &mut self.sprite.engine;
        let warm_four = e.literal() && e.depth() == 4 && e.warm();
        let row = &mut e.row;
        if row.bytes % 4 == 0 {
            row.bus += 10;
        }
        row.bytes += 1;
        if warm_four && row.bytes >= 16 && row.bytes % 8 == 0 {
            row.bus += 1;
        }
        row.reservoir = (row.reservoir << 8) | u16::from(value);
        row.bits += 8;
        self.charge_row(false);
    }

    fn packet(&mut self) {
        let warm = self.sprite.engine.warm();
        let repeated = self.sprite.engine.copy != 0;
        let row = &mut self.sprite.engine.row;
        let header = row.shift(5);
        if header == 0 {
            self.end_row();
            return;
        }
        let previous_literal = row.headers != 0 && !row.run;
        row.headers += 1;
        row.commands += if repeated && row.hsiz > 0x100 {
            2 - row.headers % 2
        } else {
            4
        };
        row.packet = (header & 15) + 1;
        row.run = header < 16;
        row.run_ready = false;
        if row.run {
            if previous_literal {
                row.finish_literal_packet();
            }
            if warm && row.hsiz == 0x100 && !row.seen_run {
                row.bus += 60;
            }
            row.seen_run = true;
        } else {
            let count = u32::from(row.packet);
            let excess = i32::try_from(2 + builder(count)).expect("builder ticks")
                - i32::try_from(4 + 2 * count).expect("output ticks");
            row.builder += excess;
            if !previous_literal {
                row.packet_start = row.outputs;
                row.packet_visible = row.visible;
            }
        }
        self.charge_row(false);
    }

    fn scale_pen(&mut self) {
        let e = &mut self.sprite.engine;
        let literal = e.literal();
        let row = &mut e.row;
        if !literal {
            row.packet -= 1;
        }
        let size = u32::from(row.hsiz) + u32::from(row.fraction);
        let [fraction, low, high, _] = size.to_le_bytes();
        row.repeats = u16::from_le_bytes([low, high]);
        row.fraction = u16::from(fraction);
        row.decoded += 1;
        if row.clipped {
            row.repeats = 0;
        } else if row.repeats != 0 {
            e.phase = Phase::Output;
        }
        self.charge_row(false);
    }

    fn output<const TRACE: bool>(&mut self, bus: &mut impl FnMut(SpriteBusEvent) -> u8) {
        let e = &self.sprite.engine;
        let x = e.row.x;
        let forward = e.right();
        if !e.row.clipped {
            self.sprite.engine.row.outputs += 1;
            if (0..WIDTH).contains(&x) {
                self.pixel::<TRACE>(bus);
            } else if away(x, WIDTH, forward) {
                self.sprite.engine.row.clipped = true;
            }
            self.sprite.engine.row.x += if forward { 1 } else { -1 };
        }
        let row = &mut self.sprite.engine.row;
        row.repeats = if row.clipped { 0 } else { row.repeats - 1 };
        if row.repeats == 0 {
            self.sprite.engine.phase = Phase::Decode;
        }
        self.charge_row(false);
    }

    fn pixel<const TRACE: bool>(&mut self, bus: &mut impl FnMut(SpriteBusEvent) -> u8) {
        let e = &self.sprite.engine;
        let pen = e.row.pen;
        let kind = e.kind();
        let x = u16::try_from(e.row.x).expect("visible x");
        let y = u16::try_from(e.row.y).expect("visible y");
        let collision_id = e.ctl[2] & 15;
        let max_id = e.max_id;
        let index = 80 * y + x / 2;
        let video_base = self.word(VIDBAS);
        let collision_base = self.word(COLLBAS);
        let video = video_base.wrapping_add(index);
        let collision = collision_base.wrapping_add(index);
        let shift = if x & 1 == 0 { 4 } else { 0 };
        let merge = if self.collision_enabled() {
            kind.collision(pen)
        } else {
            Collision::None
        };
        if merge != Collision::None {
            let old = bus(SpriteBusEvent::Ram(RamAccess::Read(collision)));
            if merge == Collision::Detect {
                self.sprite.engine.max_id = max_id.max((old >> shift) & 15);
            }
            if merge != Collision::Preserve {
                draw_write::<TRACE>(
                    bus,
                    collision,
                    replace(old, collision_id, shift),
                    collision_base,
                    true,
                );
            }
        }
        let video_write = kind.paints(pen);
        let xor = video_write && kind == SpriteType::XorShadow;
        if video_write {
            let old = bus(SpriteBusEvent::Ram(RamAccess::Read(video)));
            let byte = if xor {
                old ^ (pen << shift)
            } else {
                replace(old, pen, shift)
            };
            draw_write::<TRACE>(bus, video, byte, video_base, false);
        }
        let e = &mut self.sprite.engine;
        e.everon = true;
        if e.row.visible == 0 {
            e.row.first_x = u8::try_from(x).expect("visible x");
        }
        e.row.last_pen = pen;
        e.video_cost(x, video_write);
        e.collision_cost(x, merge);
        if xor {
            e.row.xor += 1;
            if !(e.warm() && e.literal() && e.depth() == 4 && e.row.hsiz > 0x100) {
                e.debt += 2 * (e.row.xor % 2);
            }
        }
        e.row.visible += 1;
    }

    fn collision_enabled(&self) -> bool {
        (self.system | self.sprite.engine.ctl[2]) & DONT_COLLIDE == 0
    }

    fn charge_row(&mut self, end: bool) {
        let e = &mut self.sprite.engine;
        let ready = e.readiness(end).max(e.row.bus);
        e.pipeline_debt += ready.saturating_sub(e.row.charged);
        e.row.charged = e.row.charged.max(ready);
    }

    fn end_row(&mut self) {
        let e = &mut self.sprite.engine;
        e.row_end_cost();
        self.charge_row(true);
        self.sprite.engine.phase = Phase::Transform;
    }

    fn transform(&mut self) {
        let e = &mut self.sprite.engine;
        e.history |= e.row.decoded != 0;
        e.debt = match e.reload() {
            0 | 1 => 0,
            2 => 8,
            3 if e.row.lcd => 8,
            3 => 26,
            _ => unreachable!(),
        };
        self.move_rows(1);
        let e = &mut self.sprite.engine;
        e.copy += 1;
        if e.copy == e.copies {
            self.finish_record();
        } else {
            e.phase = Phase::Row;
        }
    }

    fn move_rows(&mut self, rows: u8) {
        let count = u16::from(rows);
        let step = if self.sprite.engine.down() {
            count
        } else {
            count.wrapping_neg()
        };
        self.put_word(SPRVPOS, self.word(SPRVPOS).wrapping_add(step));
        let delta = self.word(STRETCH).wrapping_mul(count);
        self.put_word(HSIZ, self.word(HSIZ).wrapping_add(delta));
        let tilt = self.word(TILT);
        let mut accumulator = self.word(TILTACUM);
        let mut x = self.sprite.engine.x;
        for _ in 0..rows {
            let [fraction, integer] = accumulator.wrapping_add(tilt).to_le_bytes();
            let step = i16::from(i8::from_ne_bytes([integer]));
            x = x.wrapping_add_signed(step);
            accumulator = u16::from(fraction);
        }
        self.sprite.engine.x = x;
        self.put_word(HPOSSTRT, x);
        self.put_word(TILTACUM, accumulator);
    }

    fn finish_record(&mut self) {
        let e = self.sprite.engine;
        if self.system & VSTRETCH != 0 {
            let stretch = self.word(STRETCH).wrapping_mul(u16::from(e.copies));
            self.put_word(VSIZ, self.word(VSIZ).wrapping_add(stretch));
        }
        self.put_word(
            SPRDLINE,
            self.word(SPRDLINE).wrapping_add(u16::from(e.line)),
        );
        self.sprite.engine.phase = Phase::Offset;
    }

    fn deposit(&mut self, ram: &mut impl FnMut(RamAccess) -> u8) {
        let e = self.sprite.engine;
        // STOPONCURRENT or SCBNEXT may have changed during an IRQ pause.
        if e.short_control && (self.system & STOP != 0 || self.word(SCBNEXT) < 0x100) {
            self.sprite.engine.short_control = false;
            self.sprite.engine.debt = 48;
            return;
        }
        let address = self.sprite.scb.wrapping_add(self.word(COLLOFF));
        if e.kind().detects() && self.collision_enabled() {
            ram(RamAccess::Write(address, e.max_id));
        }
        if self.sprite.go & EVERON != 0 {
            let byte = ram(RamAccess::Read(address));
            ram(RamAccess::Write(
                address,
                (byte & 127) | (u8::from(!e.everon) << 7),
            ));
        }
        self.sprite.engine.phase = Phase::Link;
    }

    fn link(&mut self) -> bool {
        let next = self.word(SCBNEXT);
        if next < 0x100 || self.system & STOP != 0 {
            return true;
        }
        let e = self.sprite.engine;
        self.sprite.scb = next;
        self.sprite.engine = Engine {
            linked: e.ctl[1] & SKIP == 0,
            subsequent: true,
            short_control: e.short_control && e.ctl[1] & SKIP == 0,
            ..Engine::COLD
        };
        false
    }

    fn grant_lcd(&mut self) {
        let e = &mut self.sprite.engine;
        if self.sprite.lcd_debt == 0 || e.stolen != 0 {
            return;
        }
        let granted = u8::try_from(self.sprite.lcd_debt.min(DMA_TICKS)).expect("DMA burst");
        let row = &e.row;
        let painting = e.painting();
        let merger = row.visible != 0 && row.visible % 8 == 0 && e.phase == Phase::Decode;
        let expanded = painting && row.hsiz > 0x100;
        let (overlap, overhead) = if expanded {
            let window = e.expansion_window();
            if window == 0 && e.phase == Phase::Decode && !merger {
                return;
            }
            (
                window.min(u32::from(granted)),
                if e.literal() && e.depth() == 4 && row.visible < 8 {
                    10_u32.saturating_sub(window)
                } else {
                    0
                },
            )
        } else if painting {
            if !e.warm() && e.phase == Phase::Decode && !merger {
                return;
            }
            (
                if e.warm() {
                    u32::from(granted) * 10 / 28
                } else {
                    0
                },
                if !e.warm() || (!row.lcd && e.literal() && e.depth() == 1 && row.hsiz == 0x100) {
                    10
                } else {
                    0
                },
            )
        } else {
            (0, if e.warm() { 0 } else { 10 })
        };
        self.sprite.lcd_debt -= u64::from(granted);
        e.stolen = granted + u8::try_from(overhead).expect("DMA handshake overhead");
        if painting {
            e.row.bus += overlap;
            // Credit internal work during the grant while the next RAM
            // effect waits for the full stolen interval.
            let previous = e.row.charged;
            e.row.charged = previous.max(e.row.bus);
            e.pipeline_debt = (e.pipeline_debt + e.row.charged - previous).saturating_sub(overlap);
        }
        if painting || e.phase == Phase::Transform {
            e.row.lcd = true;
        }
    }
}

fn remaining_bits(e: &Engine) -> u16 {
    u16::from(e.line.saturating_sub(1).saturating_sub(e.row.bytes)) * 8 + u16::from(e.row.bits)
}

const fn replace(byte: u8, pen: u8, shift: u8) -> u8 {
    (byte & !(15 << shift)) | (pen << shift)
}

const fn builder(count: u32) -> u32 {
    (5 * count).div_ceil(2)
}

impl Row {
    fn finish_literal_packet(&mut self) {
        if self.seen_run {
            let free = 8 - (self.outputs % 16).div_ceil(2);
            let limit = if self.packet_start == 0 { 9 } else { 8 };
            let excess = u32::try_from(self.builder.max(0)).expect("positive excess");
            if self.visible == self.packet_visible || excess > limit {
                self.stalls += excess.saturating_sub(free);
            }
        }
        self.builder = 0;
    }
}

impl Engine {
    fn video_cost(&mut self, x: u16, write: bool) {
        let literal = self.literal();
        let byte_slots = literal && self.depth() > 1;
        let first = first_nibble(x, self.right());
        let row = &mut self.row;
        let group = if byte_slots {
            row.slots / 4
        } else if literal {
            row.outputs.saturating_sub(1) / 8
        } else {
            row.visible / 8
        };
        if group < 32 {
            let mask = 1 << group;
            let read = !write || self.ctl[0] & 7 == 6 || (byte_slots && row.visible == 0 && !first);
            if !byte_slots && ((row.vread | row.vwrite) & mask == 0) && (!literal || group != 0) {
                row.bus += 10;
                if read && write {
                    row.bus += 8;
                }
            } else if !byte_slots
                && ((read && row.vread & mask == 0 && row.vwrite & mask != 0)
                    || (write && row.vwrite & mask == 0 && row.vread & mask != 0))
            {
                row.bus += 8;
            }
            if read {
                row.vread |= mask;
            }
            if write {
                row.vwrite |= mask;
            }
        }
        if byte_slots && !first {
            row.add_slot();
        }
    }

    fn collision_cost(&mut self, x: u16, merge: Collision) {
        if merge == Collision::None {
            return;
        }
        let kind = self.kind();
        let literal = self.literal();
        let low_depth = self.depth() < 4;
        let expanded = self.row.hsiz > 0x100;
        let repeated = self.copy != 0;
        let row = &mut self.row;
        let screen = 1 << (x / 8);
        let pipe = 1 << (row.visible / 8);
        let mut read = matches!(merge, Collision::Preserve | Collision::Detect);
        if merge == Collision::Preserve && kind != SpriteType::BackgroundShadow {
            read = (row.cread | row.cwrite) & screen == 0;
        }
        let write = matches!(merge, Collision::Replace | Collision::Detect);
        let added = u32::from(read && row.cread & screen == 0)
            + u32::from(write && row.cwrite & screen == 0);
        let occupied = (row.cread | row.cwrite) & screen != 0;
        if read {
            row.cread |= screen;
        }
        if write {
            row.cwrite |= screen;
        }
        row.pipeline |= pipe;
        if merge == Collision::Detect {
            row.detect |= pipe;
        }
        let charge = if added == 0 {
            0
        } else {
            8 * added + 2 * u32::from(!occupied)
        };
        let overlap =
            (literal && low_depth) || (repeated && (!low_depth && (expanded || !literal)));
        if overlap {
            if !low_depth || !expanded || row.screen_groups() <= row.pipeline.count_ones() {
                row.bus += if literal { charge } else { charge / 2 };
            }
        } else {
            self.debt += charge;
        }
    }

    fn readiness(&self, end: bool) -> u32 {
        let row = &self.row;
        let count = row.decoded.max(row.outputs);
        let depth = self.depth();
        let warm = self.warm();
        let mut ready = row.base + row.commands + builder(count);
        if self.literal() && warm {
            ready = match depth {
                1 => row.base + if count > 3 { 4 * (count / 2) } else { 0 },
                2 if self.repeated() => row.base + 2 * count + row.decoded / 6,
                3 if self.repeated() => {
                    row.base + 2 * count + row.decoded / 4 - 2 * u32::from(row.clipped)
                }
                4 => self.literal_four_ready(),
                2 | 3 => ready,
                _ => unreachable!(),
            };
        } else if warm && row.hsiz == 0x100 {
            ready = self.packed_ready(end);
        }
        if row.pipeline != 0 && (end || (self.literal() && warm && depth == 4)) {
            ready = ready.max(self.collision_ready());
        }
        ready
    }

    fn literal_four_ready(&self) -> u32 {
        let row = &self.row;
        let source = builder(row.decoded);
        let source = if row.visible != 0 && source >= 8 {
            source - 8
        } else {
            source
        };
        let output = if row.hsiz > 0x100 && row.outputs > row.decoded {
            72 + 2 * row.outputs
                + 2 * row.outputs.div_ceil(2) * u32::from(self.kind() == SpriteType::XorShadow)
        } else {
            60 + (u32::from(row.bytes) + 8) / 8 + builder(row.outputs)
        };
        source.max(output)
    }

    fn packed_ready(&self, end: bool) -> u32 {
        let row = &self.row;
        let mut ready = 72 + 2 * row.outputs + row.commands + row.stalls;
        if end {
            let phase = row.outputs % 8;
            ready += if phase % 2 == 1 {
                phase + 1
            } else {
                phase.saturating_sub(2)
            };
        }
        if !row.seen_run {
            let deduction = if !end || row.outputs % 8 == 0 {
                16_u32.saturating_sub(row.commands / 2)
            } else {
                0
            };
            ready = ready.max(72 + builder(row.decoded) + row.commands / 2 - deduction);
        }
        ready
    }

    fn collision_ready(&self) -> u32 {
        let row = &self.row;
        let full = (1 << (row.visible / 8)) - 1;
        let packed = if self.literal() {
            0
        } else if row.pipeline & 1 != 0 {
            3
        } else {
            10
        };
        78 + 2 * row.outputs
            + 5 * row.pipeline.count_ones()
            + 8 * (row.detect & full).count_ones()
            + packed
    }

    #[allow(clippy::too_many_lines)] // The row-end reconciliation is one timing stage.
    fn row_end_cost(&mut self) {
        let literal = self.literal();
        let depth = self.depth();
        let warm = self.warm();
        let right = self.right();
        let kind = self.kind();
        let row = &mut self.row;
        let natural = !row.clipped;
        let partial = row.visible != 0 && {
            let end = if right {
                u16::from(row.first_x) + u16::try_from(row.visible - 1).expect("visible width")
            } else {
                u16::from(row.first_x) - u16::try_from(row.visible - 1).expect("visible width")
            };
            first_nibble(end, right)
        };
        if warm {
            if literal && depth == 1 {
                let odd = row.decoded.max(row.outputs) % 2 == 1;
                self.debt += 2 * u32::from(odd && (natural || row.bytes >= 3));
                self.debt += if partial {
                    6
                } else if natural && !odd {
                    4
                } else {
                    0
                };
                if !natural && row.visible % 2 == 1 && ((row.visible - 1) / 16) % 2 == 1 {
                    self.debt += 6;
                }
            } else if literal && (row.vwrite | row.vread) != 0 {
                if partial {
                    row.vread |= 1 << (row.slots / 4);
                    row.add_slot();
                }
                let mixed = row.vread & row.vwrite & 0x000f_ffff;
                for group in 0..20 {
                    if mixed & (1 << group) != 0 {
                        row.bus += 2 * (row.slots.saturating_sub(group * 4)).min(4);
                    }
                }
                if depth == 4
                    && kind == SpriteType::XorShadow
                    && natural
                    && !partial
                    && row.outputs > 16
                    && !matches!(row.last_pen, 0 | 14)
                {
                    self.debt += 4;
                }
            } else if !literal {
                let final_group = 1 << (row.visible.saturating_sub(1) / 8);
                if partial && (row.vwrite & !row.vread) & final_group != 0 {
                    self.debt += 4;
                }
                if !natural {
                    self.debt += 6 + 5 * u32::from(
                        row.visible % 8 != 0
                            && row.cwrite != 0
                            && kind != SpriteType::BackgroundShadow,
                    );
                }
                if row.screen_groups() > row.pipeline.count_ones() {
                    let preserve = matches!(
                        kind,
                        SpriteType::BoundaryShadow | SpriteType::XorShadow | SpriteType::Shadow
                    );
                    row.bus += if kind == SpriteType::BackgroundShadow
                        || (preserve && row.last_pen == 14)
                    {
                        5
                    } else {
                        9
                    };
                }
            }
        }
        if !literal && row.lcd && !row.seen_run {
            let deduction = if row.outputs % 8 == 0 {
                16_u32.saturating_sub(row.commands / 2) / 2
            } else {
                0
            };
            row.bus += 38 + row.commands / 2 - deduction;
        }
        if literal
            && depth < 4
            && row.hsiz > 0x100
            && natural
            && row.pipeline != 0
            && row.first_x % 2 == 1
            && kind != SpriteType::BackgroundShadow
        {
            self.debt += 11;
        }
    }

    fn expansion_window(&self) -> u32 {
        let row = &self.row;
        let pending = u32::from(row.repeats)
            + if row.run_ready {
                u32::from(row.packet) * u32::from(row.hsiz >> 8)
            } else {
                0
            };
        let free = 8_u32.saturating_sub(pending.div_ceil(2));
        let output = if row.outputs != 0 && row.outputs % 16 == 0 && pending >= 16 {
            0
        } else {
            2 * pending.min(2 * free)
        };
        let bytes = (4 - row.bytes % 4).min(self.line - 1 - row.bytes);
        let bits = u32::from((u16::from(row.bits) + 8 * u16::from(bytes)).saturating_sub(1));
        let symbols = bits / u32::from(self.depth());
        let source = if self.literal() && row.repeats != 0 {
            0
        } else if self.literal() && self.depth() == 2 {
            (2 * symbols).min(10)
        } else {
            builder(symbols)
        };
        if self.literal() && self.depth() == 4 && row.outputs + pending <= 24 {
            let room = 8 - row.outputs % 8;
            let forecast = pending + symbols * u32::from(row.hsiz >> 8);
            return if forecast >= room { 2 * room } else { 0 };
        }
        output.max(source)
    }
}

impl Row {
    fn add_slot(&mut self) {
        self.bus += if self.slots % 4 == 0 { 4 } else { 2 };
        self.slots += 1;
    }

    const fn screen_groups(&self) -> u32 {
        (self.cread | self.cwrite).count_ones()
    }
}

const fn first_nibble(x: u16, right: bool) -> bool {
    (x % 2 == 0) == right
}

#[cfg(test)]
mod tests {
    extern crate std;
    use self::std::{vec, vec::Vec};
    use super::*;

    fn word(suzy: &mut Suzy, at: usize, value: u16) {
        let reg = u8::try_from(at).unwrap();
        let [lo, hi] = value.to_le_bytes();
        suzy.write(reg, lo, |_, _| unreachable!());
        suzy.write(reg + 1, hi, |_, _| unreachable!());
    }

    fn fixture(kind: u8) -> (Suzy, Vec<u8>) {
        let mut suzy = Suzy::power_on();
        let mut ram = vec![0; 65536];
        // Depth-1 SCB, with palette bytes C–F beyond the faulty page boundary.
        ram[0x02eb..0x0302].copy_from_slice(&[
            0xc0 | kind,
            0x90,
            5,
            0,
            0,
            0,
            0x30,
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            1,
            0x01,
            0x23,
            0x45,
            0x67,
            0x89,
            0xab,
            0x00,
            0x00,
        ]);
        ram[0x3000..0x3005].copy_from_slice(&[4, 0x1e, 0xf2, 0xc0, 0]);
        word(&mut suzy, SCBNEXT, 0x02eb);
        word(&mut suzy, VIDBAS, 0x3002);
        word(&mut suzy, COLLBAS, 0x3002);
        word(&mut suzy, COLLOFF, 0x3004 - 0x02eb);
        suzy.write(0x90, 1, |_, _| unreachable!());
        assert!(!suzy.write(0x91, 5, |_, _| unreachable!()));
        (suzy, ram)
    }

    fn advance(suzy: &mut Suzy, ram: &mut [u8], trace: &mut Vec<RamAccess>, ticks: u32) -> bool {
        suzy.advance_sprites(ticks, |op| {
            trace.push(op);
            match op {
                RamAccess::Read(addr) => ram[usize::from(addr)],
                RamAccess::Write(addr, byte) => {
                    ram[usize::from(addr)] = byte;
                    byte
                }
            }
        })
    }

    #[test]
    fn lynx_suzy_batch_equivalence_and_alias_order() {
        for kind in 0..8 {
            let (mut single, mut ram) = fixture(kind);
            let mut batched = single;
            let mut batched_ram = ram.clone();
            let mut trace = Vec::new();
            let mut batch_trace = Vec::new();
            // Simulation cuts at SCB/palette, row setup, DMA, permission
            // withdrawal and several possible frame/debugger horizons.
            for (index, span) in [5, 31, 40, 35, 1, 32, 127, 512].into_iter().enumerate() {
                if index == 3 {
                    single.queue_lcd_ticks(28);
                    batched.queue_lcd_ticks(28);
                }
                if index == 4 || index == 5 {
                    let enable = u8::from(index == 5);
                    single.write(0x90, enable, |_, _| unreachable!());
                    batched.write(0x90, enable, |_, _| unreachable!());
                }
                for _ in 0..span {
                    advance(&mut single, &mut ram, &mut trace, 1);
                    assert!(single.valid());
                }
                advance(&mut batched, &mut batched_ram, &mut batch_trace, span);
                assert_eq!(single.sprite.engine, batched.sprite.engine);
                assert_eq!(single.sprite.lcd_debt, batched.sprite.lcd_debt);
                assert_eq!(single.words, batched.words);
                assert_eq!(ram[..], batched_ram[..]);
                assert_eq!(trace, batch_trace);
            }
            assert!(!single.eligible());
            assert_eq!(single.sprite.pens[12..], [12, 13, 14, 15]);
            assert!(!trace.contains(&RamAccess::Read(0x0300)));
            if kind == 4 {
                let collision_write = trace
                    .iter()
                    .position(|op| *op == RamAccess::Write(0x3002, 0x52))
                    .unwrap();
                assert_eq!(trace[collision_write + 1], RamAccess::Read(0x3002));
                assert_eq!(trace[collision_write + 2], RamAccess::Write(0x3002, 0x12));
                assert_eq!(
                    &trace[trace.len() - 3..],
                    [
                        RamAccess::Write(0x3004, 15),
                        RamAccess::Read(0x3004),
                        RamAccess::Write(0x3004, 15),
                    ]
                );
            }
        }
    }

    #[test]
    fn first_scb_cost_and_stop_on_skip() {
        let (mut suzy, mut ram) = fixture(4);
        ram[0x3000] = 0;
        let mut trace = Vec::new();
        assert!(!advance(&mut suzy, &mut ram, &mut trace, 94));
        assert!(advance(&mut suzy, &mut ram, &mut trace, 1));
        assert_eq!(ram[0x3004], 0x80);
        ram[0x02ec] = SKIP;
        ram[0x02ee..0x02f0].copy_from_slice(&[0x10, 0x04]);
        word(&mut suzy, SCBNEXT, 0x02eb);
        suzy.write(0x91, 5, |_, _| unreachable!());
        suzy.write(0x92, STOP, |_, _| unreachable!());
        trace.clear();
        assert!(advance(&mut suzy, &mut ram, &mut trace, 11));
        assert_eq!(
            trace,
            (0x02eb..0x02f0).map(RamAccess::Read).collect::<Vec<_>>()
        );
        assert_eq!(suzy.word(SCBNEXT), 0x0410);
        assert_eq!(ram[0x3004], 0x80);
    }

    #[test]
    fn packed_repeat_and_literal_packet_keep_msb_order() {
        let (mut suzy, mut ram) = fixture(4);
        // 2 bpp in a packed stream. Header 00010 repeats pen 01 three
        // times. Header 10001 emits pens 10, 11. Terminator 00000.
        ram[0x02eb] = 0x44;
        ram[0x02ec] = 0x18;
        ram[0x3000..0x3005].copy_from_slice(&[4, 0x13, 0x1b, 0, 0]);
        word(&mut suzy, VIDBAS, 0x4000);
        word(&mut suzy, COLLBAS, 0x5000);
        assert!(advance(&mut suzy, &mut ram, &mut Vec::new(), 2000));
        assert_eq!(&ram[0x4000..0x4003], &[0x11, 0x12, 0x30]);
        assert_eq!(&ram[0x5000..0x5003], &[0x55, 0x55, 0x50]);
    }

    #[test]
    fn quadrant_order_retains_sizes_and_rebases_each_flip() {
        for (start, first) in [0_u8, 3, 1, 2].into_iter().enumerate() {
            for flip in [0_u8, 0x10, 0x20, 0x30] {
                let (mut suzy, mut ram) = fixture(4);
                ram[0x02eb] = 0xc4 | flip;
                ram[0x02ec] = 0x88 | u8::try_from(start).unwrap();
                ram[0x02ed] = DONT_COLLIDE;
                ram[0x02f2] = 20;
                ram[0x02f4] = 30;
                ram[0x3000..0x300c]
                    .copy_from_slice(&[2, 0x10, 1, 2, 0x20, 1, 2, 0x30, 1, 2, 0x40, 0]);
                for (reg, value) in [
                    (HOFF, 4),
                    (VOFF, 7),
                    (HSIZ, 0x100),
                    (VSIZ, 0x100),
                    (VIDBAS, 0x4000),
                ] {
                    word(&mut suzy, reg, value);
                }
                assert!(advance(&mut suzy, &mut ram, &mut Vec::new(), 2000));
                let first_right = (first < 2) != (flip & 0x20 != 0);
                let first_down = matches!(first, 0 | 3) != (flip & 0x10 != 0);
                for i in 0..4_u8 {
                    let corner = (first + i) % 4;
                    let right = (corner < 2) != (flip & 0x20 != 0);
                    let down = matches!(corner, 0 | 3) != (flip & 0x10 != 0);
                    let x = if right == first_right {
                        16
                    } else if right {
                        17
                    } else {
                        15
                    };
                    let y = if down == first_down {
                        23
                    } else if down {
                        24
                    } else {
                        22
                    };
                    let byte = ram[0x4000 + 80 * y + x / 2];
                    assert_eq!((byte >> if x % 2 == 0 { 4 } else { 0 }) & 15, i + 1);
                }
            }
        }
    }

    #[test]
    fn depository_rmw_precedes_aliased_next_header() {
        let (mut suzy, mut ram) = fixture(4);
        ram[0x3000] = 0;
        ram[0x02ee..0x02f0].copy_from_slice(&[0x00, 0x04]);
        ram[0x0400..0x0405].copy_from_slice(&[0xff, SKIP, 0, 0, 0]);
        word(&mut suzy, COLLOFF, 0x0400 - 0x02eb);
        let mut trace = Vec::new();
        assert!(advance(&mut suzy, &mut ram, &mut trace, 152));
        let write = trace
            .iter()
            .position(|op| *op == RamAccess::Write(0x0400, 0))
            .unwrap();
        assert_eq!(
            &trace[write..write + 4],
            [
                RamAccess::Write(0x0400, 0),
                RamAccess::Read(0x0400),
                RamAccess::Write(0x0400, 0x80),
                RamAccess::Read(0x0400),
            ]
        );
        assert_eq!(suzy.control[0], 0x80);
    }
}
