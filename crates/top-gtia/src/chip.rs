// SPDX-License-Identifier: MPL-2.0
//! The clocked chip. The behaviour notes cited here are in the crate docs.
//!
//! `clock_packed` uses the same plain spans as `clock_bulk` in place of
//! repeated `clock` calls. No pending effect, object pixel, trigger, held
//! colour, mode transition or window edge can intervene. Only the board's
//! position-independent packer may reuse the eight colours of such a span.
//! The trigger bitmap indexes the same HPOS matches as `step_objects` and
//! is rebuilt with the other derived object inputs on restore.
//! After `latch_resolution` samples the first clock, no other window can
//! start inside a plain span. Only its last AN 2 or 3 affects the next
//! window. `last_marker` checks eight independent codes per word.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::inspect::{Inspection, Signals};
use crate::priority::{self, Palette};

/// Colour clocks in a scan line.
pub const LINE_CLOCKS: u8 = 228;

/// First and one past the last colour clock of the displayable window.
const WINDOW_FIRST: u8 = 34;
const WINDOW_END: u8 = 222;

fn last_marker(mut codes: &[u8]) -> Option<u8> {
    while let Some((rest, tail)) = codes.split_last_chunk::<8>() {
        // AN 2 and 3 have bit 1 set and bit 2 clear. Masking after the
        // shift keeps each test within one byte, even for unmasked inputs.
        let word = u64::from_le_bytes(*tail);
        let markers = word & !(word >> 1) & 0x0202_0202_0202_0202;
        if markers != 0 {
            return Some(tail[7 - markers.leading_zeros() as usize / 8]);
        }
        codes = rest;
    }
    codes.iter().copied().rfind(|code| code & 6 == 2)
}

/// Delayed effects in flight. Board traffic needs at most nine: one register
/// write and one DMA byte per machine cycle over three cycles.
const QUEUE_LEN: usize = 16;
/// The longest effect delay of note 25, counted from the even clock.
const MAX_DELAY: u8 = 5;
/// `mode_age` at which a mode change has no transition left.
const SETTLED: u8 = 4;

const HPOSP0: u8 = 0x00;
const HPOSM0: u8 = 0x04;
const SIZEP0: u8 = 0x08;
const SIZEM: u8 = 0x0C;
const GRAFP0: u8 = 0x0D;
const GRAFM: u8 = 0x11;
const COLPM0: u8 = 0x12;
const COLPF0: u8 = 0x16;
const COLBK: u8 = 0x1A;
const PRIOR: u8 = 0x1B;
const VDELAY: u8 = 0x1C;
const GRACTL: u8 = 0x1D;
const HITCLR: u8 = 0x1E;
const CONSOL: u8 = 0x1F;

const FIFTH_PLAYER: u8 = 0x10;
const PF2: u8 = 0x04;
const PF3: u8 = 0x08;

/// `PRIOR` bits 7-6.
const OFF: u8 = 0;
const NINE: u8 = 1;
const TEN: u8 = 2;
const ELEVEN: u8 = 3;

/// Which part was fitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Variant {
    Gtia,
    /// No GTIA modes: `PRIOR` bits 7-6 are discarded (note 18).
    Ctia,
}

/// The television standard the `PAL` register reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Standard {
    Ntsc,
    Pal,
}

/// Construction options. They are not part of the saved state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub variant: Variant,
    pub standard: Standard,
}

/// The object a player/missile DMA cycle delivers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaSlot {
    /// All four missiles in one byte.
    Missiles,
    /// Player 0..3. Higher bits are ignored.
    Player(u8),
}

/// The resolved output of one colour clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColourClock {
    /// The colour clock on its line, 0..227.
    pub x: u8,
    /// Hue 0..15, shared by both halves.
    pub hue: u8,
    /// Luminance 0..15 of the left and right half clock.
    pub luma: [u8; 2],
    /// The clock is blanked. Hue and luminance are then 0.
    pub blank: bool,
    /// Vertical sync. A sync clock is always blanked too.
    pub vsync: bool,
}

impl ColourClock {
    /// The two 8-bit colour codes, left then right.
    #[must_use]
    pub const fn codes(self) -> [u8; 2] {
        [self.hue << 4 | self.luma[0], self.hue << 4 | self.luma[1]]
    }
}

/// The colour clocks completed by one call to [`Gtia::clock`], oldest first.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Resolved {
    /// The preceding clock, when it was waiting for this clock's code.
    pub held: Option<ColourClock>,
    /// This clock, unless it now waits for the next code.
    pub current: Option<ColourClock>,
}

impl IntoIterator for Resolved {
    type Item = ColourClock;
    type IntoIter =
        core::iter::Chain<core::option::IntoIter<ColourClock>, core::option::IntoIter<ColourClock>>;

    fn into_iter(self) -> Self::IntoIter {
        self.held.into_iter().chain(self.current)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Registers {
    #[id(1)]
    player_x: [u8; 4],
    #[id(2)]
    missile_x: [u8; 4],
    #[id(3)]
    player_size: [u8; 4],
    #[id(4)]
    missile_sizes: u8,
    #[id(5)]
    player_graphics: [u8; 4],
    #[id(6)]
    missile_graphics: u8,
    #[id(7)]
    player_colours: [u8; 4],
    #[id(8)]
    playfield_colours: [u8; 4],
    #[id(9)]
    background: u8,
    #[id(10)]
    prior: u8,
    #[id(11)]
    vdelay: u8,
    #[id(12)]
    gractl: u8,
}

impl Registers {
    const ZERO: Self = Self {
        player_x: [0; 4],
        missile_x: [0; 4],
        player_size: [0; 4],
        missile_sizes: 0,
        player_graphics: [0; 4],
        missile_graphics: 0,
        player_colours: [0; 4],
        playfield_colours: [0; 4],
        background: 0,
        prior: 0,
        vdelay: 0,
        gractl: 0,
    };

    const fn mode(&self) -> u8 {
        self.prior >> 6
    }
}

/// The shift register and size counter of one player or missile.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Object {
    #[id(1)]
    shift: u8,
    #[id(2)]
    count: u8,
}

impl Object {
    const IDLE: Self = Self { shift: 0, count: 0 };

    /// One colour clock of notes 2 and 3. Returns the pixel.
    const fn step(&mut self, trigger: bool, image: u8, size: u8) -> bool {
        if trigger {
            if self.count != 0 {
                self.count = 0;
                self.shift <<= 1;
            }
            self.shift |= image;
        }
        let pixel = self.shift & 0x80 != 0;
        self.count = (self.count + 1) & size;
        if self.count == 0 {
            self.shift <<= 1;
        }
        pixel
    }
}

/// The 60 collision latches, one nibble per object. A player's own bit in
/// `player_player` stays clear.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Hits {
    #[id(1)]
    missile_playfield: [u8; 4],
    #[id(2)]
    player_playfield: [u8; 4],
    #[id(3)]
    missile_player: [u8; 4],
    #[id(4)]
    player_player: [u8; 4],
}

impl Hits {
    const CLEAR: Self = Self {
        missile_playfield: [0; 4],
        player_playfield: [0; 4],
        missile_player: [0; 4],
        player_player: [0; 4],
    };
}

/// A write or DMA byte waiting for its effect clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Effect {
    /// Colour clocks still to pass before it applies.
    #[id(1)]
    delay: u8,
    #[id(2)]
    register: u8,
    #[id(3)]
    value: u8,
    /// The bits `GRAFM` and `PRIOR` take from `value`.
    #[id(4)]
    mask: u8,
}

impl Effect {
    const NONE: Self = Self {
        delay: 0,
        register: 0,
        value: 0,
        mask: 0,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
enum HeldKind {
    None = 0,
    Nine = 1,
    Eleven = 2,
    NineEntry = 3,
}

/// A mode 9 or 11 colour that still needs the low two bits of its value.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Held {
    #[id(1)]
    kind: HeldKind,
    #[id(2)]
    x: u8,
    /// The priority result before the value modifies it.
    #[id(3)]
    colour: u8,
    /// A player signal is present, so the value is ignored (note 20).
    #[id(4)]
    object: bool,
    /// The data bits that form the high half of the value.
    #[id(5)]
    data: u8,
    /// `COLPF1` luminance, for the mode 9 entry clock.
    #[id(6)]
    pf1_luma: u8,
}

impl Held {
    const EMPTY: Self = Self {
        kind: HeldKind::None,
        x: 0,
        colour: 0,
        object: false,
        data: 0,
        pf1_luma: 0,
    };

    /// Notes 20, 21 and 24, with `low` the low two bits of the value.
    fn resolve(self, low: u8) -> ColourClock {
        let value = self.data << 2 | low;
        let mut hue = self.colour >> 4;
        let mut luma = [self.colour & 0x0F; 2];
        if self.kind == HeldKind::NineEntry {
            if value & 8 != 0 {
                luma[0] = self.pf1_luma;
            }
            if value & 4 != 0 {
                luma[1] = self.pf1_luma;
            }
        }
        if !self.object {
            match self.kind {
                HeldKind::Nine | HeldKind::NineEntry => luma = luma.map(|half| half | value),
                HeldKind::Eleven if value == 0 => luma = [0; 2],
                HeldKind::Eleven => hue |= value,
                HeldKind::None => {}
            }
        }
        lit(self.x, hue, luma)
    }
}

/// The complete mutable state of a [`Gtia`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct State {
    #[id(1)]
    registers: Registers,
    /// Players 0..3, then missiles 0..3.
    #[id(2)]
    objects: [Object; 8],
    #[id(3)]
    hits: Hits,
    /// Oldest first. Entries past `queued` are zero.
    #[id(4)]
    queue: [Effect; QUEUE_LEN],
    #[id(5)]
    queued: u8,
    #[id(6)]
    held: Held,
    /// The colour clock expected next.
    #[id(7)]
    next_x: u8,
    /// The codes of the previous clock and of the one before it.
    #[id(8)]
    codes: [u8; 2],
    /// The last blank code was 3.
    #[id(9)]
    blank_hires: bool,
    /// `blank_hires` as sampled at the start of the window.
    #[id(10)]
    line_hires: bool,
    /// The high-resolution rendering latch of note 15.
    #[id(11)]
    hires: bool,
    /// The GTIA mode left by the last mode change.
    #[id(12)]
    previous_mode: u8,
    /// Colour clocks since the last mode change, saturating.
    #[id(13)]
    mode_age: u8,
    #[id(14)]
    trigger_lines: u8,
    #[id(15)]
    trigger_latches: u8,
    #[id(16)]
    console_latch: u8,
    #[id(17)]
    console_lines: u8,
}

impl State {
    /// Colour clock this continuation expects next, in beam order.
    #[must_use]
    pub const fn next_clock(&self) -> u8 {
        self.next_x
    }

    const POWER_ON: Self = Self {
        registers: Registers::ZERO,
        objects: [Object::IDLE; 8],
        hits: Hits {
            missile_playfield: [0; 4],
            player_playfield: [0; 4],
            missile_player: [0x0F; 4],
            player_player: [0x0E, 0x0D, 0x0B, 0x07],
        },
        queue: [Effect::NONE; QUEUE_LEN],
        queued: 0,
        held: Held::EMPTY,
        next_x: 0,
        codes: [0; 2],
        blank_hires: false,
        line_hires: false,
        hires: false,
        previous_mode: OFF,
        mode_age: SETTLED,
        trigger_lines: 0x0F,
        trigger_latches: 0x0F,
        console_latch: 0x0F,
        console_lines: 0x0F,
    };
}

/// How the current clock turns its inputs into a colour.
#[derive(Clone, Copy)]
enum Look {
    Off,
    /// Leaving mode 9 or 11: player and missile signals only.
    ObjectsOnly,
    NineEntry,
    /// Mode 9 with each clock's own data doubled.
    NineDouble,
    Nine,
    Ten,
    Eleven,
}

/// Register-derived object inputs and the objects whose saved state can change.
#[derive(Clone)]
struct ObjectInputs {
    triggers: [u8; LINE_CLOCKS as usize],
    occupied: [u64; 4],
    image: [u8; 8],
    size: [u8; 8],
    sized: u8,
    running: u8,
}

impl ObjectInputs {
    const POWER_ON: Self = {
        let mut triggers = [0; LINE_CLOCKS as usize];
        triggers[0] = 0xff;
        Self {
            triggers,
            occupied: [1, 0, 0, 0],
            image: [0; 8],
            size: [0; 8],
            sized: 0,
            running: 0,
        }
    };

    fn move_trigger(&mut self, n: usize, old: u8, new: u8) {
        let bit = 1 << n;
        if let Some(at) = self.triggers.get_mut(usize::from(old)) {
            *at &= !bit;
            if *at == 0 {
                self.occupied[usize::from(old / 64)] &= !(1 << (old % 64));
            }
        }
        if let Some(at) = self.triggers.get_mut(usize::from(new)) {
            *at |= bit;
            self.occupied[usize::from(new / 64)] |= 1 << (new % 64);
        }
    }

    fn before_trigger(&self, x: u8, limit: usize) -> usize {
        let start = usize::from(x);
        let mut base = start & !63;
        let mut bits = self.occupied[base / 64] & (u64::MAX << (x % 64));
        while bits == 0 && base + 64 < start + limit {
            base += 64;
            bits = self.occupied[base / 64];
        }
        limit.min(base + bits.trailing_zeros() as usize - start)
    }

    fn track(&mut self, n: usize, object: Object) {
        // A counter left over from a size write can still require one step.
        let running = object.shift != 0 || (object.count != 0 && self.size[n] == 0);
        self.running = self.running & !(1 << n) | (u8::from(running) << n);
    }

    fn set_size(&mut self, n: usize, size: u8, object: Object) {
        self.size[n] = size;
        self.sized = self.sized & !(1 << n) | (u8::from(size != 0) << n);
        self.track(n, object);
    }

    fn set_missile_sizes(&mut self, sizes: u8, objects: &[Object; 8]) {
        for n in 0..4 {
            self.set_size(n + 4, sizes >> (2 * n) & 3, objects[n + 4]);
        }
    }

    fn set_missile_images(&mut self, graphics: u8) {
        for n in 0..4 {
            self.image[n + 4] = (graphics >> (2 * n)) << 6;
        }
    }

    fn from_state(s: &State) -> Self {
        let mut inputs = Self::POWER_ON;
        let r = &s.registers;
        for n in 0..4 {
            inputs.move_trigger(n, 0, r.player_x[n]);
            inputs.move_trigger(n + 4, 0, r.missile_x[n]);
            inputs.set_size(n, r.player_size[n], s.objects[n]);
            inputs.image[n] = r.player_graphics[n];
        }
        inputs.set_missile_sizes(r.missile_sizes, &s.objects);
        inputs.set_missile_images(r.missile_graphics);
        inputs
    }
}

#[derive(Clone, Copy)]
struct PlainColour {
    hue: u8,
    luma: [u8; 2],
}

impl PlainColour {
    const ZERO: Self = Self {
        hue: 0,
        luma: [0; 2],
    };

    fn new(r: &Registers, hires: bool, code: u8) -> Self {
        let colour = match code {
            0..4 => r.background,
            _ if hires => r.playfield_colours[2],
            _ => r.playfield_colours[usize::from(data(code))],
        };
        let mut luma = [colour & 0x0f; 2];
        if hires {
            let pf1_luma = r.playfield_colours[1] & 0x0f;
            if data(code) & 2 != 0 {
                luma[0] = pf1_luma;
            }
            if data(code) & 1 != 0 {
                luma[1] = pf1_luma;
            }
        }
        Self {
            hue: colour >> 4,
            luma,
        }
    }
}

/// One GTIA or CTIA.
///
/// See the crate docs, "Interface", for the order of calls.
#[derive(Clone)]
pub struct Gtia {
    config: Config,
    state: State,
    objects: ObjectInputs,
    plain: [[PlainColour; 8]; 2],
}

impl core::fmt::Debug for Gtia {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Gtia")
            .field("config", &self.config)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Gtia {
    #[must_use]
    pub const fn power_on(config: Config) -> Self {
        Self {
            config,
            state: State::POWER_ON,
            objects: ObjectInputs::POWER_ON,
            plain: [[PlainColour::ZERO; 8]; 2],
        }
    }

    /// Current continuation for a board snapshot.
    #[must_use]
    pub const fn snapshot(&self) -> State {
        self.state
    }

    /// Processes colour clock `x` with ANTIC's 3-bit `code`.
    ///
    /// Call it once for every colour clock of every line, in beam order.
    /// `x` is taken modulo 228 and `code` modulo 8.
    pub fn clock(&mut self, x: u8, code: u8) -> Resolved {
        self.clock_tap(x, code, None::<fn(Signals)>)
    }

    /// Advance consecutive clocks, converting completed colours into output words.
    ///
    /// The batch stays within one line and is limited to the shorter slice.
    /// The final word stays untouched if its colour still needs the next AN
    /// code. A colour held before the batch is returned separately.
    pub fn clock_bulk<T>(
        &mut self,
        x: u8,
        codes: &[u8],
        words: &mut [T],
        pack: impl FnMut(ColourClock) -> T,
    ) -> Option<ColourClock> {
        self.clock_batch(x, codes, words, pack, |pack, chip, x, codes, words| {
            for (i, (&code, word)) in codes.iter().zip(words).enumerate() {
                *word = pack(chip.plain_clock(x + i.to_le_bytes()[0], code & 7));
            }
        })
    }

    /// Like [`Self::clock_bulk`] for a pure packer independent of the beam
    /// position. The packer may be called once per palette entry instead of
    /// once per pixel. Use [`Self::clock_bulk`] if the output includes `x`.
    pub fn clock_packed<T: Copy>(
        &mut self,
        x: u8,
        codes: &[u8],
        words: &mut [T],
        pack: impl Fn(ColourClock) -> T,
    ) -> Option<ColourClock> {
        self.clock_batch(x, codes, words, pack, |pack, chip, x, codes, words| {
            let palette = [0, 1, 2, 3, 4, 5, 6, 7].map(|code| pack(chip.plain_clock(x, code)));
            for (&code, word) in codes.iter().zip(words) {
                *word = palette[usize::from(code & 7)];
            }
        })
    }

    fn plain_clock(&self, x: u8, code: u8) -> ColourClock {
        if (WINDOW_FIRST..WINDOW_END).contains(&x) && (code == 0 || code >= 4) {
            let plain = self.plain[usize::from(self.state.hires)][usize::from(code)];
            lit(x, plain.hue, plain.luma)
        } else {
            blank(x, code)
        }
    }

    fn clock_batch<T, F: FnMut(ColourClock) -> T>(
        &mut self,
        x: u8,
        codes: &[u8],
        words: &mut [T],
        mut pack: F,
        draw: impl Fn(&mut F, &Self, u8, &[u8], &mut [T]),
    ) -> Option<ColourClock> {
        let x = x % LINE_CLOCKS;
        let start = usize::from(x);
        let len = codes
            .len()
            .min(words.len())
            .min(usize::from(LINE_CLOCKS) - start);
        let mut i = 0;
        let mut preceding = None;
        while i < len {
            let at = x + i.to_le_bytes()[0];
            let in_window = (WINDOW_FIRST..WINDOW_END).contains(&at);
            if self.state.queued == 0
                && self.state.mode_age == SETTLED
                && self.state.held.kind == HeldKind::None
                && self.objects.running == 0
                && (!in_window || self.state.registers.mode() == OFF)
            {
                let edge = if at < WINDOW_FIRST {
                    WINDOW_FIRST
                } else if in_window {
                    WINDOW_END
                } else {
                    LINE_CLOCKS
                };
                let limit = (len - i).min(usize::from(edge - at));
                let count = self.objects.before_trigger(at, limit);
                if count != 0 {
                    let span = &codes[i..i + count];
                    self.advance_plain(at, span);
                    draw(&mut pack, self, at, span, &mut words[i..i + count]);
                    i += count;
                    continue;
                }
            }

            let result = self.clock(at, codes[i]);
            if let Some(held) = result.held {
                if i == 0 {
                    preceding = Some(held);
                } else {
                    words[i - 1] = pack(held);
                }
            }
            if let Some(current) = result.current {
                words[i] = pack(current);
            }
            i += 1;
        }
        preceding
    }

    fn advance_plain(&mut self, x: u8, codes: &[u8]) {
        // The window samples the marker before decoding its first clock.
        self.latch_resolution(x, codes[0] & 7);
        let count = codes.len().to_le_bytes()[0];
        let end = x + count;
        // Later markers affect only the next window. Keep the last one.
        if let Some(marker) = last_marker(codes) {
            self.state.blank_hires = marker & 1 != 0;
        }
        self.state.codes = [
            codes[codes.len() - 1] & 7,
            if count == 1 {
                self.state.codes[0]
            } else {
                codes[codes.len() - 2] & 7
            },
        ];
        self.state.next_x = if end == LINE_CLOCKS { 0 } else { end };
        if self.objects.sized != 0 {
            for (object, size) in self.state.objects.iter_mut().zip(self.objects.size) {
                // With a zero shifter only the counter runs. Mask 2 reaches
                // a fixed point on the first step, unlike masks 1 and 3.
                let first = (object.count + 1) & size;
                object.count = if size == 2 {
                    first
                } else {
                    first.wrapping_add(count - 1) & size
                };
            }
        }
    }

    /// [`Gtia::clock`], also handing the debug render the priority inputs of
    /// this colour clock. Without a tap they are not computed.
    #[inline]
    pub fn clock_tap(&mut self, x: u8, code: u8, tap: Option<impl FnOnce(Signals)>) -> Resolved {
        let x = if x < LINE_CLOCKS { x } else { x - LINE_CLOCKS };
        let code = code & 7;
        if self.state.queued != 0 {
            self.apply_due();
        }
        let (players, missiles) = self.step_objects(x);
        self.latch_resolution(x, code);

        let held = (self.state.held.kind != HeldKind::None).then(|| {
            let clock = self.state.held.resolve(data(code));
            self.state.held = Held::EMPTY;
            clock
        });
        let active = (WINDOW_FIRST..WINDOW_END).contains(&x) && (code == 0 || code >= 4);
        if let Some(tap) = tap {
            tap(self.signals(x, code, players, missiles, !active));
        }
        let current = if active {
            if players | missiles != 0 {
                self.collide(x, code, players, missiles);
            }
            self.colour(x, code, players, missiles)
        } else {
            Some(blank(x, code))
        };

        self.state.codes = [code, self.state.codes[0]];
        if self.state.mode_age != SETTLED {
            self.state.mode_age = (self.state.mode_age + 1).min(SETTLED);
        }
        self.state.next_x = if x == LINE_CLOCKS - 1 { 0 } else { x + 1 };
        Resolved { held, current }
    }

    fn signals(&self, x: u8, code: u8, players: u8, missiles: u8, blank: bool) -> Signals {
        let gtia_data = matches!(self.data_mode(), NINE | ELEVEN);
        let playfields = if blank {
            0
        } else if self.data_mode() == OFF && self.state.hires && code >= 4 {
            PF2
        } else {
            self.collision_field(x, code)
        };
        Signals {
            players,
            missiles,
            playfields,
            prior: self.state.registers.prior,
            mode_data: gtia_data && !blank && data(code) != 0,
            blank,
        }
    }

    /// Registers and latches without any side effect.
    #[must_use]
    pub fn inspect(&self) -> Inspection {
        let s = &self.state;
        let r = &s.registers;
        Inspection {
            player_colours: r.player_colours,
            playfield_colours: r.playfield_colours,
            background: r.background,
            player_x: r.player_x,
            missile_x: r.missile_x,
            player_size: r.player_size,
            missile_sizes: r.missile_sizes,
            player_graphics: r.player_graphics,
            missile_graphics: r.missile_graphics,
            prior: r.prior,
            vdelay: r.vdelay,
            gractl: r.gractl,
            missile_playfield: s.hits.missile_playfield,
            player_playfield: s.hits.player_playfield,
            missile_player: s.hits.missile_player,
            player_player: s.hits.player_player,
            triggers: (0..4).fold(0, |levels, n| levels | self.read(0x10 + n) << n),
            console_latch: s.console_latch,
            console_lines: s.console_lines,
        }
    }

    /// Delivers the byte of a player/missile DMA slot in machine cycle
    /// `cycle`. `odd_line` is bit 0 of ANTIC's line counter. `GRACTL` and
    /// `VDELAY` are tested now (notes 6 and 7).
    pub fn dma(&mut self, cycle: u8, slot: DmaSlot, byte: u8, odd_line: bool) {
        let Registers { gractl, vdelay, .. } = self.state.registers;
        let delayed = if odd_line { 0 } else { vdelay };
        match slot {
            DmaSlot::Missiles => {
                if gractl & 1 == 0 {
                    return;
                }
                let mask = (0..4)
                    .filter(|n| delayed & (1 << n) == 0)
                    .fold(0, |mask, n| mask | 3 << (2 * n));
                if mask != 0 {
                    self.schedule(cycle, 3, GRAFM, byte, mask);
                }
            }
            DmaSlot::Player(n) => {
                let n = n & 3;
                if gractl & 2 != 0 && delayed & (0x10 << n) == 0 {
                    self.schedule(cycle, 3, GRAFP0 + n, byte, 0xFF);
                }
            }
        }
    }

    /// A CPU write in machine cycle `cycle`. Only the low five address bits
    /// are decoded. Returns the console output latch if the write changed it.
    pub fn write(&mut self, cycle: u8, address: u16, value: u8) -> Option<u8> {
        let register = address.to_le_bytes()[0] & 0x1F;
        match register {
            HPOSP0..SIZEP0 => self.schedule(cycle, 5, register, value, 0xFF),
            SIZEP0..COLPM0 => self.schedule(cycle, 3, register, value, 0xFF),
            COLPM0..PRIOR => self.schedule(cycle, 1, register, value & 0xFE, 0xFF),
            PRIOR => {
                let modes = match self.config.variant {
                    Variant::Gtia => 0xC0,
                    Variant::Ctia => 0,
                };
                self.schedule(cycle, 1, PRIOR, value, 0x2F | modes);
                self.schedule(cycle, 2, PRIOR, value, FIFTH_PLAYER);
            }
            VDELAY => self.state.registers.vdelay = value,
            GRACTL => {
                if self.state.registers.gractl & 4 == 0 && value & 4 != 0 {
                    self.state.trigger_latches = self.state.trigger_lines;
                }
                self.state.registers.gractl = value & 7;
            }
            HITCLR => self.schedule(cycle, 3, HITCLR, 0, 0),
            CONSOL.. => {
                let latch = value & 0x0F;
                if latch != self.state.console_latch {
                    self.state.console_latch = latch;
                    return Some(latch);
                }
            }
        }
        None
    }

    /// Reads a register. No read has a side effect, so this also serves as
    /// the peek. A read in machine cycle `c` follows the call to `clock` for
    /// colour clock `2c + 1` (note 25).
    #[must_use]
    pub fn read(&self, address: u16) -> u8 {
        let register = address.to_le_bytes()[0] & 0x1F;
        let n = usize::from(register & 3);
        let s = &self.state;
        match register {
            0x00..=0x03 => s.hits.missile_playfield[n],
            0x04..=0x07 => s.hits.player_playfield[n],
            0x08..=0x0B => s.hits.missile_player[n],
            0x0C..=0x0F => s.hits.player_player[n],
            0x10..=0x13 => {
                let levels = if s.registers.gractl & 4 == 0 {
                    s.trigger_lines
                } else {
                    s.trigger_latches
                };
                (levels >> n) & 1
            }
            0x14 => match self.config.standard {
                Standard::Ntsc => 0x0F,
                Standard::Pal => 0x01,
            },
            0x15..=0x1E => 0x0F,
            _ => s.console_lines & !s.console_latch & 0x0F,
        }
    }

    /// Sets the four trigger line levels, bit `n` for `TRIGn`, 1 = released.
    /// Call it at every level change so the latches see short presses.
    pub const fn set_triggers(&mut self, levels: u8) {
        self.state.trigger_lines = levels & 0x0F;
        if self.state.registers.gractl & 4 != 0 {
            self.state.trigger_latches &= levels;
        }
    }

    /// Sets the four console input levels, 1 when not driven.
    pub const fn set_console_inputs(&mut self, levels: u8) {
        self.state.console_lines = levels & 0x0F;
    }

    /// The console output latch. A 1 bit pulls its line low. See note 1 for
    /// what a board shows before the first change.
    #[must_use]
    pub const fn console_output(&self) -> u8 {
        self.state.console_latch
    }

    /// The colour clock still waiting for the next code, if any.
    #[must_use]
    pub fn held_clock(&self) -> Option<u8> {
        (self.state.held.kind != HeldKind::None).then_some(self.state.held.x)
    }

    fn schedule(&mut self, cycle: u8, after: u8, register: u8, value: u8, mask: u8) {
        let line = u16::from(LINE_CLOCKS);
        let target = (2 * u16::from(cycle) + u16::from(after)) % line;
        let ahead = (target + line - u16::from(self.state.next_x)) % line;
        // A target that has already passed applies on the next clock.
        let delay = u8::try_from(ahead)
            .ok()
            .filter(|&delay| delay <= MAX_DELAY)
            .unwrap_or(0);
        if usize::from(self.state.queued) == QUEUE_LEN {
            // Unreachable with bus traffic. Stay total by applying the oldest.
            let oldest = self.state.queue[0];
            self.state.queue.copy_within(1.., 0);
            self.state.queued -= 1;
            self.apply(oldest);
        }
        self.state.queue[usize::from(self.state.queued)] = Effect {
            delay,
            register,
            value,
            mask,
        };
        self.state.queued += 1;
    }

    #[cold]
    fn apply_due(&mut self) {
        let queued = self.state.queued;
        let mut kept = 0_u8;
        for i in 0..usize::from(queued) {
            let mut effect = self.state.queue[i];
            if effect.delay == 0 {
                self.apply(effect);
            } else {
                effect.delay -= 1;
                self.state.queue[usize::from(kept)] = effect;
                kept += 1;
            }
        }
        self.state.queue[usize::from(kept)..usize::from(queued)].fill(Effect::NONE);
        self.state.queued = kept;
    }

    fn apply(&mut self, effect: Effect) {
        let Effect {
            register,
            value,
            mask,
            ..
        } = effect;
        let r = &mut self.state.registers;
        let index = |base: u8| usize::from(register - base);
        match register {
            HPOSP0..HPOSM0 => {
                let n = index(HPOSP0);
                self.objects.move_trigger(n, r.player_x[n], value);
                r.player_x[n] = value;
            }
            HPOSM0..SIZEP0 => {
                let n = index(HPOSM0);
                self.objects.move_trigger(n + 4, r.missile_x[n], value);
                r.missile_x[n] = value;
            }
            SIZEP0..SIZEM => {
                let n = index(SIZEP0);
                r.player_size[n] = value & 3;
                self.objects.set_size(n, value & 3, self.state.objects[n]);
            }
            SIZEM => {
                r.missile_sizes = value;
                self.objects.set_missile_sizes(value, &self.state.objects);
            }
            GRAFP0..GRAFM => {
                let n = index(GRAFP0);
                r.player_graphics[n] = value;
                self.objects.image[n] = value;
            }
            GRAFM => {
                r.missile_graphics = (r.missile_graphics & !mask) | (value & mask);
                self.objects.set_missile_images(r.missile_graphics);
            }
            COLPM0..COLPF0 => r.player_colours[index(COLPM0)] = value,
            COLPF0..COLBK => {
                let field = index(COLPF0);
                r.playfield_colours[field] = value;
                self.plain[0][field + 4] = PlainColour::new(r, false, register - COLPF0 + 4);
                // Hires takes its luminance from PF1 and its hue from PF2.
                if matches!(field, 1 | 2) {
                    for code in 4..8 {
                        self.plain[1][usize::from(code)] = PlainColour::new(r, true, code);
                    }
                }
            }
            COLBK => {
                r.background = value;
                let background = PlainColour::new(r, false, 0);
                self.plain[0][..4].fill(background);
                self.plain[1][..4].fill(background);
            }
            PRIOR => {
                let old = r.mode();
                r.prior = (r.prior & !mask) | (value & mask);
                if r.mode() != old {
                    self.state.previous_mode = old;
                    self.state.mode_age = 0;
                }
            }
            HITCLR => self.state.hits = Hits::CLEAR,
            // VDELAY, GRACTL and CONSOL act at once and are never queued.
            _ => {}
        }
    }

    fn refresh_plain(&mut self) {
        self.plain = [false, true].map(|hires| {
            [0, 1, 2, 3, 4, 5, 6, 7]
                .map(|code| PlainColour::new(&self.state.registers, hires, code))
        });
    }

    /// Returns the player and missile pixel masks of clock `x`.
    #[inline]
    fn step_objects(&mut self, x: u8) -> (u8, u8) {
        let triggers = self.objects.triggers[usize::from(x)];
        let running = triggers | self.objects.running;
        if running == 0 {
            if self.objects.sized != 0 {
                self.advance_idle_counts();
            }
            return (0, 0);
        }
        let mut pending = running | self.objects.sized;
        let mut pixels = 0;
        while pending != 0 {
            let n = pending.trailing_zeros() as usize;
            pending &= pending - 1;
            let bit = 1 << n;
            let object = &mut self.state.objects[n];
            if object.step(
                triggers & bit != 0,
                self.objects.image[n],
                self.objects.size[n],
            ) {
                pixels |= bit;
            }
            self.objects.track(n, *object);
        }
        (pixels & 0x0f, pixels >> 4)
    }

    fn advance_idle_counts(&mut self) {
        // Each counter is at most 3, so adding one cannot carry into its neighbour.
        let counts = u64::from_le_bytes(self.state.objects.map(|object| object.count));
        let next = (counts + 0x0101_0101_0101_0101) & u64::from_le_bytes(self.objects.size);
        for (object, count) in self.state.objects.iter_mut().zip(next.to_le_bytes()) {
            object.count = count;
        }
    }

    /// The mode that decodes this clock's data (note 23).
    const fn data_mode(&self) -> u8 {
        if self.state.mode_age == 0 {
            self.state.previous_mode
        } else {
            self.state.registers.mode()
        }
    }

    fn latch_resolution(&mut self, x: u8, code: u8) {
        if code == 2 || code == 3 {
            self.state.blank_hires = code == 3;
        }
        if x == WINDOW_FIRST {
            self.state.line_hires = self.state.blank_hires;
            self.state.hires = self.state.blank_hires;
        }
        if self.state.hires && self.data_mode() != OFF {
            self.state.hires = false;
        }
    }

    /// Mode 10's value at this clock and the code that supplied its low half.
    fn ten_value(&self, x: u8, code: u8) -> (u8, u8) {
        let [last, before] = self.state.codes;
        let entering = self.state.previous_mode == OFF && self.state.registers.mode() == TEN;
        match self.state.mode_age {
            1 | 2 if entering => (data(last) << 2 | data(code), code),
            3 if entering => (data(last) * 5, last),
            // The steady pairing, one clock late (note 22).
            _ if x & 1 != 0 => (data(last) << 2 | data(code), code),
            _ => (data(before) << 2 | data(last), last),
        }
    }

    /// Mode 10's player and playfield signals (note 22).
    fn ten_signals(&self, x: u8, code: u8) -> (u8, u8) {
        let (value, low_code) = self.ten_value(x, code);
        let player = if value < 4 { 1 << value } else { 0 };
        let background = !self.state.line_hires && low_code == 0;
        let playfield = if value & 4 != 0 && !background {
            1 << (value & 3)
        } else {
            0
        };
        (player, playfield)
    }

    /// The playfield signals the collision latches see (note 13).
    fn collision_field(&self, x: u8, code: u8) -> u8 {
        match self.data_mode() {
            OFF => {
                let field = match code {
                    0..4 => 0,
                    _ if !self.state.hires => 1 << (code - 4),
                    _ if data(code) != 0 => PF2,
                    _ => 0,
                };
                // The first clock decoded as off after a GTIA mode (note 24).
                let leaving = self.state.mode_age == 1 && self.state.previous_mode != OFF;
                if leaving && field != 0 {
                    1 << data(self.state.codes[0])
                } else {
                    field
                }
            }
            TEN => self.ten_signals(x, code).1,
            _ => 0,
        }
    }

    fn collide(&mut self, x: u8, code: u8, players: u8, missiles: u8) {
        let field = self.collision_field(x, code);
        let hits = &mut self.state.hits;
        for n in 0..4 {
            let bit = 1 << n;
            if missiles & bit != 0 {
                hits.missile_playfield[n] |= field;
                hits.missile_player[n] |= players;
            }
            if players & bit != 0 {
                hits.player_playfield[n] |= field;
                hits.player_player[n] |= players & !bit;
            }
        }
    }

    /// The interpretation of notes 23 and 24 for the colour output.
    const fn look(&self) -> Look {
        let mode = self.state.registers.mode();
        let previous = self.state.previous_mode;
        let age = self.state.mode_age;
        match (previous, mode, age) {
            (TEN, OFF, 0 | 1) => Look::Ten,
            (NINE | ELEVEN, OFF, 0 | 1) => Look::ObjectsOnly,
            (_, OFF, _) | (OFF, TEN | ELEVEN, 0) => Look::Off,
            (OFF, NINE, 0) => Look::NineEntry,
            (OFF, NINE, 1 | 2) => Look::NineDouble,
            (_, NINE, _) => Look::Nine,
            (_, TEN, _) => Look::Ten,
            _ => Look::Eleven,
        }
    }

    /// The colour of an active clock, or `None` if it has to wait.
    #[inline]
    fn colour(&mut self, x: u8, code: u8, players: u8, missiles: u8) -> Option<ColourClock> {
        if players | missiles == 0 && self.state.registers.mode() == OFF && self.state.mode_age >= 2
        {
            // With a single field and no objects, priority always selects that field.
            let plain = self.plain[usize::from(self.state.hires)][usize::from(code)];
            return Some(lit(x, plain.hue, plain.luma));
        }
        self.colour_mixed(x, code, players, missiles)
    }

    fn colour_mixed(&mut self, x: u8, code: u8, players: u8, missiles: u8) -> Option<ColourClock> {
        let r = &self.state.registers;
        let palette = Palette {
            players: r.player_colours,
            playfields: r.playfield_colours,
            background: r.background,
        };
        let fifth = r.prior & FIFTH_PLAYER != 0;
        let objects = players | if fifth { 0 } else { missiles };
        let fifth_pf3 = if fifth && missiles != 0 { PF3 } else { 0 };
        let mix = |players, field| priority::mix(players, field, r.prior, palette);
        let pf1_luma = r.playfield_colours[1] & 0x0F;
        let plain = |colour: u8| Some(lit(x, colour >> 4, [colour & 0x0F; 2]));
        let held = |kind, colour, data| Held {
            kind,
            x,
            colour,
            object: objects != 0,
            data,
            pf1_luma,
        };

        match self.look() {
            Look::Off => {
                let hires = self.state.hires;
                let field = match code {
                    0..4 => 0,
                    _ if hires => PF2,
                    _ => 1 << (code - 4),
                };
                let colour = mix(objects, field | fifth_pf3);
                let mut luma = [colour & 0x0F; 2];
                if hires {
                    if data(code) & 2 != 0 {
                        luma[0] = pf1_luma;
                    }
                    if data(code) & 1 != 0 {
                        luma[1] = pf1_luma;
                    }
                }
                Some(lit(x, colour >> 4, luma))
            }
            Look::ObjectsOnly => plain(mix(objects, 0)),
            Look::NineEntry => {
                let field = if code == 7 && !self.state.hires {
                    PF3
                } else {
                    0
                };
                let colour = mix(objects, field | fifth_pf3);
                self.state.held = held(HeldKind::NineEntry, colour, data(code));
                None
            }
            Look::NineDouble => {
                let colour = mix(objects, fifth_pf3);
                Some(held(HeldKind::Nine, colour, data(code)).resolve(data(code)))
            }
            look @ (Look::Nine | Look::Eleven) => {
                let kind = if matches!(look, Look::Nine) {
                    HeldKind::Nine
                } else {
                    HeldKind::Eleven
                };
                let colour = mix(objects, fifth_pf3);
                if x & 1 == 0 {
                    self.state.held = held(kind, colour, data(code));
                    None
                } else {
                    let high = data(self.state.codes[0]);
                    Some(held(kind, colour, high).resolve(data(code)))
                }
            }
            Look::Ten => {
                let (player, field) = self.ten_signals(x, code);
                plain(mix(objects | player, field | fifth_pf3))
            }
        }
    }
}

/// The two data bits of a playfield code, 0 for any other code (note 19).
const fn data(code: u8) -> u8 {
    code.saturating_sub(4)
}

const fn blank(x: u8, code: u8) -> ColourClock {
    ColourClock {
        x,
        hue: 0,
        luma: [0; 2],
        blank: true,
        vsync: code == 1,
    }
}

const fn lit(x: u8, hue: u8, luma: [u8; 2]) -> ColourClock {
    ColourClock {
        x,
        hue,
        luma,
        blank: false,
        vsync: false,
    }
}

fn nibbles(values: &[u8]) -> bool {
    values.iter().all(|&value| value <= 0x0F)
}

impl Stateful for Gtia {
    type Scalars = State;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"GTIA";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.state = *src;
        self.objects = ObjectInputs::from_state(src);
        self.refresh_plain();
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let r = &s.registers;
        let queued = usize::from(s.queued);
        let queue_ok = queued <= QUEUE_LEN
            && s.queue.iter().enumerate().all(|(i, effect)| {
                if i < queued {
                    effect.delay <= MAX_DELAY && effect.register <= HITCLR
                } else {
                    *effect == Effect::NONE
                }
            });
        let registers_ok = r.player_size.iter().all(|&size| size <= 3)
            && r.gractl <= 7
            && (config.variant == Variant::Gtia || r.mode() == OFF);
        let held_ok = if s.held.kind == HeldKind::None {
            s.held == Held::EMPTY
        } else {
            s.held.x < LINE_CLOCKS && s.held.data <= 3 && s.held.pf1_luma <= 0x0F
        };
        let hits = &s.hits;
        let hits_ok = nibbles(&hits.missile_playfield)
            && nibbles(&hits.player_playfield)
            && nibbles(&hits.missile_player)
            && nibbles(&hits.player_player)
            && (0..4).all(|n| hits.player_player[n] & (1 << n) == 0);
        if !queue_ok
            || !registers_ok
            || !held_ok
            || !hits_ok
            || s.objects.iter().any(|object| object.count > 3)
            || s.next_x >= LINE_CLOCKS
            || s.codes.iter().any(|&code| code > 7)
            || s.previous_mode > ELEVEN
            || s.mode_age > SETTLED
            || !nibbles(&[
                s.trigger_lines,
                s.trigger_latches,
                s.console_latch,
                s.console_lines,
            ])
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "reference.rs"]
mod reference;
