// SPDX-License-Identifier: MPL-2.0
//! The host's pad action path (ADR-0024 §5, issue #1050).
//!
//! # Overview
//!
//! [`PadRouter`] is a pure state machine between SDL's controller events and
//! their two consumers: the guest's pads and the UI's semantic
//! [`PadAction`]s. It reads no clock: every call takes the host's frame
//! clock in milliseconds, so tests drive it with synthetic frames.
//!
//! # Contract
//!
//! 1. **Guide first.** Guide becomes [`PadAction::QuickMenu`] at once, in
//!    game or in the UI, and never reaches the guest. Held for
//!    [`GUIDE_HOLD_MS`] it also sends [`PadAction::QuickMenuHold`] once.
//!    Both are edges: sent pressed, never released.
//! 2. **The chord** (pads without Guide). Select (SDL `Back`) and Start
//!    form the chord when both go down within [`CHORD_WINDOW_MS`] of each
//!    other and stay down for [`CHORD_HOLD_MS`]. While the chord is
//!    possible the first press is held back; if the window lapses, or the
//!    button is released alone, the held press is delivered in its original
//!    order, at most [`CHORD_WINDOW_MS`] late (one frame of tick
//!    granularity aside). When both are down but one is released before the
//!    hold completes, both presses are delivered in order, then the release.
//!    A completed chord sends `QuickMenu`, delivers neither button and
//!    swallows both releases. Another button pressed while the first chord
//!    button is held back flushes it first, to keep the order.
//! 3. **Ownership.** The owner is the pad whose Guide or chord opened the
//!    UI, else the last pad to press a button. Every pad may move focus;
//!    every event carries the owner's glyph set, so hints follow the owner.
//!    The opener is forgotten when the UI closes or the opener disconnects.
//! 4. **Neutral.** [`PadRouter::reset_neutral`] runs on every overlay
//!    transition, UI ownership change, window focus loss, disconnect and
//!    remapping. It releases what the guest holds, releases every UI action
//!    still held, drops a pending chord, the Guide hold and every repeat,
//!    swallows the next release of every button still down, and makes each
//!    deflected axis wait for its centre before it acts again.
//! 5. **Sticks.** The left stick engages a direction above
//!    [`STICK_ENGAGE`] and releases it below [`STICK_RELEASE`], on the
//!    dominant axis only; triggers use the same thresholds for page actions.
//!    The right stick sends [`PadAction::Scroll`] every frame while past
//!    [`SCROLL_DEAD_ZONE`], scaled to the deflection beyond it.
//! 6. **Repeat.** A held direction (D-pad or stick) repeats after
//!    [`REPEAT_DELAY_MS`], every [`REPEAT_INTERVAL_MS`], and every
//!    [`REPEAT_FAST_INTERVAL_MS`] once held for [`REPEAT_FAST_AFTER_MS`].
//!    At most one repeat per frame per direction.
//! 7. **Routing.** With the UI inactive, every button but Guide reaches the
//!    guest (subject to the chord); sticks and triggers produce nothing.
//!    With the UI active nothing reaches the guest and buttons map to the
//!    ADR-0024 §5.3 table.
//!
//! # Known unknowns
//!
//! * The timings are ADR-0024's starting values; the owner may tune them on
//!   real pads (ADR-0024 "Open questions").
//! * SDL's gamepad type can misreport third-party pads; those get the family
//!   SDL reports.
//!
//! # References
//!
//! * `docs/adr/0024-living-room.md` §5.1–§5.4.
//! * `crates/top-platform-sdl/src/events.rs` (`SdlPlatform::translate`).
//! * `sdl3` 0.23.0 `gamepad::{Button, Axis, GamepadType}`.
use sdl3::gamepad::{Axis, Button, GamepadType};
use std::time::Duration;
use top_ui::{PadAction, PadActionEvent, PadDeviceId, PadGlyphSet};

/// The chord's second button must come within this of the first.
const CHORD_WINDOW_MS: u64 = 150;
/// Both chord buttons held this long complete the chord.
const CHORD_HOLD_MS: u64 = 400;
/// Guide held this long sends `QuickMenuHold`.
const GUIDE_HOLD_MS: u64 = 1000;
const REPEAT_DELAY_MS: u64 = 400;
const REPEAT_INTERVAL_MS: u64 = 80;
const REPEAT_FAST_AFTER_MS: u64 = 2000;
const REPEAT_FAST_INTERVAL_MS: u64 = 40;
/// Fraction of full deflection that engages a direction or trigger.
const STICK_ENGAGE: f32 = 0.5;
/// Fraction below which an engaged direction or trigger releases.
const STICK_RELEASE: f32 = 0.35;
/// The right stick's dead zone for scrolling.
const SCROLL_DEAD_ZONE: f32 = 0.2;

/// SDL's gamepad type as the family of labels the pad wears.
#[must_use]
pub(crate) const fn glyphs_for(kind: GamepadType) -> PadGlyphSet {
    match kind {
        GamepadType::Xbox360 | GamepadType::XboxOne => PadGlyphSet::Xbox,
        GamepadType::PS3 | GamepadType::PS4 | GamepadType::PS5 => PadGlyphSet::PlayStation,
        GamepadType::NintendoSwitchPro
        | GamepadType::NintendoSwitchJoyconLeft
        | GamepadType::NintendoSwitchJoyconRight
        | GamepadType::NintendoSwitchJoyconPair => PadGlyphSet::Switch,
        GamepadType::Unknown | GamepadType::Standard => PadGlyphSet::Generic,
    }
}

/// An SDL axis value as a fraction of full deflection, in `-1.0..=1.0`.
#[must_use]
pub(crate) fn axis_value(raw: i16) -> f32 {
    (f32::from(raw) / f32::from(i16::MAX)).clamp(-1., 1.)
}

/// A button transition for the guest's pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GuestButton {
    pub device: PadDeviceId,
    pub button: Button,
    pub pressed: bool,
    pub dequeued: Option<Duration>,
}

/// What one router call produced, in order.
#[derive(Debug, Default)]
pub(crate) struct RouterOutput {
    pub ui: Vec<PadActionEvent>,
    pub guest: Vec<GuestButton>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Chord {
    Idle,
    First {
        button: Button,
        at: u64,
        dequeued: Option<Duration>,
    },
    Both {
        first: Button,
        second: Button,
        at: u64,
        dequeued: [Option<Duration>; 2],
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RepeatSource {
    Button(Button),
    Stick,
}

#[derive(Clone, Copy, Debug)]
struct Repeat {
    source: RepeatSource,
    action: PadAction,
    since: u64,
    next: u64,
}

#[derive(Clone, Copy, Debug)]
struct GuideHold {
    at: u64,
    fired: bool,
}

/// Fixed context for one delivery.
#[derive(Clone, Copy)]
struct Ctx {
    now: u64,
    /// Host clock of the original SDL transition, independent of the
    /// router's millisecond deadlines.
    dequeued: Option<Duration>,
    device: PadDeviceId,
    glyphs: PadGlyphSet,
    ui_active: bool,
}

impl Ctx {
    fn event(self, action: PadAction, repeat: bool, pressed: bool) -> PadActionEvent {
        PadActionEvent {
            device: self.device,
            glyphs: self.glyphs,
            action,
            repeat,
            pressed,
        }
    }
}

#[derive(Debug)]
struct Pad {
    glyphs: PadGlyphSet,
    /// Select+Start stands in for Guide on this pad.
    chord: bool,
    /// Buttons physically down.
    down: Vec<Button>,
    /// Buttons whose next release nobody sees.
    swallow: Vec<Button>,
    /// Buttons whose press reached the guest.
    guest_held: Vec<Button>,
    /// UI actions held, one entry per holding source (a D-pad button, the
    /// stick, a trigger). The UI sees a press when the first source takes
    /// an action and a release when the last lets go.
    ui_held: Vec<(PadAction, Option<RepeatSource>)>,
    pending: Chord,
    guide: Option<GuideHold>,
    repeats: Vec<Repeat>,
    left: [f32; 2],
    right: [f32; 2],
    triggers: [f32; 2],
    stick: Option<PadAction>,
    trigger_on: [bool; 2],
    /// Wait for the left stick to centre after a reset.
    stick_center: bool,
    /// Wait for the right stick to centre after a reset.
    right_center: bool,
    trigger_center: [bool; 2],
}

fn insert(set: &mut Vec<Button>, button: Button) -> bool {
    if set.contains(&button) {
        false
    } else {
        set.push(button);
        true
    }
}

fn remove<T: PartialEq>(set: &mut Vec<T>, item: &T) -> bool {
    let Some(at) = set.iter().position(|held| held == item) else {
        return false;
    };
    set.remove(at);
    true
}

/// The UI action a button sends while the UI owns the pads (ADR-0024 §5.3).
/// Select alone has none; it only forms the chord.
const fn ui_action(button: Button) -> Option<PadAction> {
    Some(match button {
        Button::DPadUp => PadAction::Up,
        Button::DPadDown => PadAction::Down,
        Button::DPadLeft => PadAction::Left,
        Button::DPadRight => PadAction::Right,
        Button::South => PadAction::Confirm,
        Button::East => PadAction::Back,
        Button::West => PadAction::Details,
        Button::North => PadAction::Search,
        Button::LeftShoulder => PadAction::PrevTab,
        Button::RightShoulder => PadAction::NextTab,
        Button::Start => PadAction::Menu,
        _ => return None,
    })
}

/// How far `(x, y)` points along `direction`; SDL's y grows downwards.
fn along(direction: PadAction, [x, y]: [f32; 2]) -> f32 {
    match direction {
        PadAction::Left => -x,
        PadAction::Right => x,
        PadAction::Up => -y,
        PadAction::Down => y,
        _ => 0.,
    }
}

/// The left stick's direction after this sample, with hysteresis on the
/// held direction and the dominant axis deciding a new one.
fn stick_direction(held: Option<PadAction>, stick: [f32; 2]) -> Option<PadAction> {
    let [x, y] = stick;
    let (dominant, size) = if x.abs() >= y.abs() {
        (
            if x < 0. {
                PadAction::Left
            } else {
                PadAction::Right
            },
            x.abs(),
        )
    } else {
        (
            if y < 0. {
                PadAction::Up
            } else {
                PadAction::Down
            },
            y.abs(),
        )
    };
    if let Some(held) = held {
        let kept = along(held, stick);
        if dominant != held && size >= STICK_ENGAGE && size > kept {
            return Some(dominant);
        }
        if kept >= STICK_RELEASE {
            return Some(held);
        }
    }
    (size >= STICK_ENGAGE).then_some(dominant)
}

/// The scroll speed of one right-stick axis past the dead zone.
fn scroll_speed(value: f32) -> f32 {
    let size = value.abs();
    if size <= SCROLL_DEAD_ZONE {
        0.
    } else {
        ((size - SCROLL_DEAD_ZONE) / (1. - SCROLL_DEAD_ZONE)).copysign(value)
    }
}

const fn repeat_interval(held: u64) -> u64 {
    if held >= REPEAT_FAST_AFTER_MS {
        REPEAT_FAST_INTERVAL_MS
    } else {
        REPEAT_INTERVAL_MS
    }
}

impl Pad {
    const fn new(glyphs: PadGlyphSet, chord: bool) -> Self {
        Self {
            glyphs,
            chord,
            down: Vec::new(),
            swallow: Vec::new(),
            guest_held: Vec::new(),
            ui_held: Vec::new(),
            pending: Chord::Idle,
            guide: None,
            repeats: Vec::new(),
            left: [0.; 2],
            right: [0.; 2],
            triggers: [0.; 2],
            stick: None,
            trigger_on: [false; 2],
            stick_center: false,
            right_center: false,
            trigger_center: [false; 2],
        }
    }

    fn press_ui(
        &mut self,
        ctx: Ctx,
        action: PadAction,
        source: Option<RepeatSource>,
        out: &mut RouterOutput,
    ) {
        let already = self.ui_held.iter().any(|(held, _)| *held == action);
        self.ui_held.push((action, source));
        if already {
            // Another source holds it: no second edge, no second repeat.
            return;
        }
        out.ui.push(ctx.event(action, false, true));
        if let Some(source) = source {
            self.repeats.push(Repeat {
                source,
                action,
                since: ctx.now,
                next: ctx.now + REPEAT_DELAY_MS,
            });
        }
    }

    fn release_ui(
        &mut self,
        ctx: Ctx,
        action: PadAction,
        source: Option<RepeatSource>,
        out: &mut RouterOutput,
    ) {
        if !remove(&mut self.ui_held, &(action, source)) {
            return;
        }
        let repeat = source.and_then(|source| {
            let at = self.repeats.iter().position(|r| r.source == source)?;
            Some(self.repeats.remove(at))
        });
        let other = self
            .ui_held
            .iter()
            .find(|(held, _)| *held == action)
            .map(|&(_, other)| other);
        if let Some(other) = other {
            // Still held by another source: it keeps the repeat's timing.
            if let (Some(repeat), Some(other)) = (repeat, other) {
                self.repeats.push(Repeat {
                    source: other,
                    ..repeat
                });
            }
        } else {
            out.ui.push(ctx.event(action, false, false));
        }
    }

    /// Deliver a button transition that passed Guide and the chord.
    fn deliver(&mut self, ctx: Ctx, button: Button, pressed: bool, out: &mut RouterOutput) {
        if ctx.ui_active {
            let Some(action) = ui_action(button) else {
                return;
            };
            let source = action
                .is_direction()
                .then_some(RepeatSource::Button(button));
            if pressed {
                self.press_ui(ctx, action, source, out);
            } else {
                self.release_ui(ctx, action, source, out);
            }
        } else if pressed {
            if insert(&mut self.guest_held, button) {
                out.guest.push(GuestButton {
                    device: ctx.device,
                    button,
                    pressed,
                    dequeued: ctx.dequeued,
                });
            }
        } else if remove(&mut self.guest_held, &button) {
            out.guest.push(GuestButton {
                device: ctx.device,
                button,
                pressed,
                dequeued: ctx.dequeued,
            });
        }
    }

    /// Deliver a chord press held back so far, if any.
    fn flush_chord(&mut self, ctx: Ctx, out: &mut RouterOutput) {
        match std::mem::replace(&mut self.pending, Chord::Idle) {
            Chord::Idle => {}
            Chord::First {
                button, dequeued, ..
            } => self.deliver(Ctx { dequeued, ..ctx }, button, true, out),
            Chord::Both {
                first,
                second,
                dequeued,
                ..
            } => {
                for (button, dequeued) in [first, second].into_iter().zip(dequeued) {
                    self.deliver(Ctx { dequeued, ..ctx }, button, true, out);
                }
            }
        }
    }

    /// Select or Start on a chord pad.
    fn chord_button(&mut self, ctx: Ctx, button: Button, pressed: bool, out: &mut RouterOutput) {
        let other = if button == Button::Back {
            Button::Start
        } else {
            Button::Back
        };
        match (self.pending, pressed) {
            (Chord::Idle, true) if self.down.contains(&other) => {
                // The other one is already down and delivered: no chord.
                self.deliver(ctx, button, true, out);
            }
            (Chord::Idle, true) => {
                self.pending = Chord::First {
                    button,
                    at: ctx.now,
                    dequeued: ctx.dequeued,
                };
            }
            (
                Chord::First {
                    button: first,
                    at,
                    dequeued,
                },
                true,
            ) if ctx.now.saturating_sub(at) <= CHORD_WINDOW_MS => {
                self.pending = Chord::Both {
                    first,
                    second: button,
                    at: ctx.now,
                    dequeued: [dequeued, ctx.dequeued],
                };
            }
            (Chord::First { .. }, true) => {
                self.flush_chord(ctx, out);
                self.pending = Chord::First {
                    button,
                    at: ctx.now,
                    dequeued: ctx.dequeued,
                };
            }
            (Chord::First { .. } | Chord::Both { .. }, false) => {
                self.flush_chord(ctx, out);
                self.deliver(ctx, button, false, out);
            }
            (Chord::Both { .. }, true) | (Chord::Idle, false) => {
                self.deliver(ctx, button, pressed, out);
            }
        }
    }

    fn reset(&mut self, ctx: Ctx, out: &mut RouterOutput) {
        for button in self.guest_held.drain(..) {
            out.guest.push(GuestButton {
                device: ctx.device,
                button,
                pressed: false,
                dequeued: None,
            });
        }
        let mut released: Vec<PadAction> = Vec::new();
        for (action, _) in self.ui_held.drain(..) {
            if !released.contains(&action) {
                released.push(action);
                out.ui.push(ctx.event(action, false, false));
            }
        }
        self.swallow.clone_from(&self.down);
        self.pending = Chord::Idle;
        self.guide = None;
        self.repeats.clear();
        self.stick = None;
        self.trigger_on = [false; 2];
        self.stick_center = self.left.iter().any(|v| v.abs() >= STICK_RELEASE);
        self.right_center = self.right.iter().any(|v| v.abs() > SCROLL_DEAD_ZONE);
        self.trigger_center = self.triggers.map(|v| v >= STICK_RELEASE);
    }
}

/// The pad action path. See the module header for the contract.
#[derive(Debug, Default)]
pub(crate) struct PadRouter {
    pads: std::collections::BTreeMap<PadDeviceId, Pad>,
    ui_active: bool,
    overlay: bool,
    remapping: bool,
    opened_by: Option<PadDeviceId>,
    last_pressed: Option<PadDeviceId>,
}

impl PadRouter {
    /// A pad connected. `chord` turns Select+Start into Guide for pads
    /// without one. Reconnecting the same id keeps its state.
    pub fn device_added(&mut self, device: PadDeviceId, glyphs: PadGlyphSet, chord: bool) {
        self.pads
            .entry(device)
            .and_modify(|pad| {
                pad.glyphs = glyphs;
                pad.chord = chord;
            })
            .or_insert_with(|| Pad::new(glyphs, chord));
    }

    /// SDL remapped a known pad: its labels or its Guide button may have
    /// changed. Unknown pads are ignored.
    pub fn device_remapped(&mut self, device: PadDeviceId, glyphs: PadGlyphSet, chord: bool) {
        if let Some(pad) = self.pads.get_mut(&device) {
            pad.glyphs = glyphs;
            pad.chord = chord;
        }
    }

    /// A pad disconnected: everything returns to neutral first.
    pub fn device_removed(&mut self, device: PadDeviceId, out: &mut RouterOutput) {
        self.reset_neutral(out);
        self.pads.remove(&device);
        if self.opened_by == Some(device) {
            self.opened_by = None;
        }
        if self.last_pressed == Some(device) {
            self.last_pressed = None;
        }
    }

    /// The pad that owns UI focus, if any.
    #[must_use]
    pub fn owner(&self) -> Option<PadDeviceId> {
        self.opened_by
            .or(self.last_pressed)
            .filter(|device| self.pads.contains_key(device))
    }

    fn owner_glyphs(&self) -> Option<PadGlyphSet> {
        self.owner()
            .and_then(|device| self.pads.get(&device))
            .map(|pad| pad.glyphs)
    }

    /// Whether the UI owns the pads. A change returns to neutral; turning
    /// the UI off forgets which pad opened it.
    pub fn set_ui_active(&mut self, on: bool, out: &mut RouterOutput) {
        if on != self.ui_active {
            self.reset_neutral(out);
            self.ui_active = on;
            if !on {
                self.opened_by = None;
            }
        }
    }

    /// An overlay (quick menu, dialog) opened or closed over the UI or game.
    pub fn set_overlay_active(&mut self, on: bool, out: &mut RouterOutput) {
        if on != self.overlay {
            self.overlay = on;
            self.reset_neutral(out);
        }
    }

    /// Remapping started or finished.
    pub fn set_remapping(&mut self, on: bool, out: &mut RouterOutput) {
        if on != self.remapping {
            self.remapping = on;
            self.reset_neutral(out);
        }
    }

    /// Return every pad to neutral (module header, item 4).
    pub fn reset_neutral(&mut self, out: &mut RouterOutput) {
        let owner = self.owner_glyphs();
        let ui_active = self.ui_active;
        for (&device, pad) in &mut self.pads {
            let ctx = Ctx {
                dequeued: None,
                now: 0,
                device,
                glyphs: owner.unwrap_or(pad.glyphs),
                ui_active,
            };
            pad.reset(ctx, out);
        }
    }

    fn ctx(&self, now: u64, device: PadDeviceId, fallback: PadGlyphSet) -> Ctx {
        Ctx {
            dequeued: None,
            now,
            device,
            glyphs: self.owner_glyphs().unwrap_or(fallback),
            ui_active: self.ui_active,
        }
    }

    /// A button went down or up on `device` at `now` milliseconds.
    pub fn button(
        &mut self,
        now: u64,
        device: PadDeviceId,
        button: Button,
        pressed: bool,
        dequeued: Option<Duration>,
        out: &mut RouterOutput,
    ) {
        let Some(pad) = self.pads.get_mut(&device) else {
            return;
        };
        if pressed {
            if !insert(&mut pad.down, button) {
                return;
            }
        } else if !remove(&mut pad.down, &button) || remove(&mut pad.swallow, &button) {
            return;
        }
        let fallback = pad.glyphs;
        if pressed {
            self.last_pressed = Some(device);
            if button == Button::Guide {
                self.opened_by = Some(device);
            }
        }
        let ctx = Ctx {
            dequeued,
            ..self.ctx(now, device, fallback)
        };
        let Some(pad) = self.pads.get_mut(&device) else {
            return;
        };
        if button == Button::Guide {
            if pressed {
                pad.guide = Some(GuideHold {
                    at: now,
                    fired: false,
                });
                out.ui.push(ctx.event(PadAction::QuickMenu, false, true));
            } else {
                pad.guide = None;
            }
            return;
        }
        if pad.chord && matches!(button, Button::Back | Button::Start) {
            pad.chord_button(ctx, button, pressed, out);
            return;
        }
        if pressed {
            // Keep the order: a held-back chord press goes first.
            pad.flush_chord(ctx, out);
        }
        pad.deliver(ctx, button, pressed, out);
    }

    /// An axis moved on `device`; `value` is a fraction of full deflection.
    pub fn axis(
        &mut self,
        now: u64,
        device: PadDeviceId,
        axis: Axis,
        value: f32,
        out: &mut RouterOutput,
    ) {
        let Some(fallback) = self.pads.get(&device).map(|pad| pad.glyphs) else {
            return;
        };
        let ctx = self.ctx(now, device, fallback);
        let Some(pad) = self.pads.get_mut(&device) else {
            return;
        };
        match axis {
            Axis::LeftX | Axis::LeftY => {
                pad.left[usize::from(axis == Axis::LeftY)] = value;
                if pad.stick_center {
                    if pad.left.iter().all(|v| v.abs() < STICK_RELEASE) {
                        pad.stick_center = false;
                    }
                    return;
                }
                if !ctx.ui_active {
                    return;
                }
                let next = stick_direction(pad.stick, pad.left);
                if next != pad.stick {
                    if let Some(held) = pad.stick.take() {
                        pad.release_ui(ctx, held, Some(RepeatSource::Stick), out);
                    }
                    if let Some(action) = next {
                        pad.stick = Some(action);
                        pad.press_ui(ctx, action, Some(RepeatSource::Stick), out);
                    }
                }
            }
            Axis::RightX | Axis::RightY => {
                pad.right[usize::from(axis == Axis::RightY)] = value;
                if pad.right_center && pad.right.iter().all(|v| v.abs() <= SCROLL_DEAD_ZONE) {
                    pad.right_center = false;
                }
            }
            Axis::TriggerLeft | Axis::TriggerRight => {
                let side = usize::from(axis == Axis::TriggerRight);
                pad.triggers[side] = value;
                if pad.trigger_center[side] {
                    if value < STICK_RELEASE {
                        pad.trigger_center[side] = false;
                    }
                    return;
                }
                if !ctx.ui_active {
                    return;
                }
                let on = pad.trigger_on[side];
                let want = value >= if on { STICK_RELEASE } else { STICK_ENGAGE };
                if want != on {
                    pad.trigger_on[side] = want;
                    let action = if side == 0 {
                        PadAction::PagePrev
                    } else {
                        PadAction::PageNext
                    };
                    if want {
                        pad.press_ui(ctx, action, None, out);
                    } else {
                        pad.release_ui(ctx, action, None, out);
                    }
                }
            }
        }
    }

    /// One frame of the host's clock: chord deadlines, the Guide hold,
    /// repeats and scrolling.
    pub fn tick(&mut self, now: u64, out: &mut RouterOutput) {
        let owner = self.owner_glyphs();
        let ui_active = self.ui_active;
        let mut opened = None;
        for (&device, pad) in &mut self.pads {
            let ctx = Ctx {
                dequeued: None,
                now,
                device,
                glyphs: owner.unwrap_or(pad.glyphs),
                ui_active,
            };
            match pad.pending {
                Chord::First { at, .. } if now.saturating_sub(at) >= CHORD_WINDOW_MS => {
                    pad.flush_chord(ctx, out);
                }
                Chord::Both {
                    first, second, at, ..
                } if now.saturating_sub(at) >= CHORD_HOLD_MS => {
                    pad.pending = Chord::Idle;
                    pad.swallow.push(first);
                    pad.swallow.push(second);
                    opened = Some(device);
                    let ctx = Ctx {
                        glyphs: pad.glyphs,
                        ..ctx
                    };
                    out.ui.push(ctx.event(PadAction::QuickMenu, false, true));
                }
                _ => {}
            }
            if let Some(hold) = &mut pad.guide
                && !hold.fired
                && now.saturating_sub(hold.at) >= GUIDE_HOLD_MS
            {
                hold.fired = true;
                out.ui
                    .push(ctx.event(PadAction::QuickMenuHold, false, true));
            }
        }
        if let Some(device) = opened {
            self.opened_by = Some(device);
            self.last_pressed = Some(device);
        }
        if !ui_active {
            return;
        }
        let owner = self.owner_glyphs();
        for (&device, pad) in &mut self.pads {
            let ctx = Ctx {
                dequeued: None,
                now,
                device,
                glyphs: owner.unwrap_or(pad.glyphs),
                ui_active,
            };
            for repeat in &mut pad.repeats {
                if now >= repeat.next {
                    out.ui.push(ctx.event(repeat.action, true, true));
                    let interval = repeat_interval(repeat.next - repeat.since);
                    repeat.next += interval;
                    if repeat.next <= now {
                        repeat.next = now + interval;
                    }
                }
            }
            if !pad.right_center {
                let [x, y] = pad.right.map(scroll_speed);
                if x.abs() + y.abs() > 0. {
                    out.ui.push(ctx.event(PadAction::Scroll(x, y), false, true));
                }
            }
        }
    }
}

/// The OS cursor hides on pad or keyboard input while the UI is in front
/// and returns when the mouse moves (ADR-0024 §5.4).
#[derive(Debug, Default)]
pub(crate) struct CursorVisibility {
    hidden: bool,
    living_room: bool,
}

impl CursorVisibility {
    /// The living room is in front: keyboard input hides the cursor too.
    pub fn set_living_room(&mut self, on: bool) {
        self.living_room = on;
        if !on {
            self.hidden = false;
        }
    }

    #[must_use]
    pub const fn living_room(&self) -> bool {
        self.living_room
    }

    /// Pad or keyboard input arrived; `ui_in_front` says the UI owns it.
    pub fn input(&mut self, ui_in_front: bool) {
        if ui_in_front {
            self.hidden = true;
        }
    }

    pub fn mouse_moved(&mut self) {
        self.hidden = false;
    }

    /// Whether to show the cursor the frame asks for.
    #[must_use]
    pub const fn visible(&self, wanted: bool) -> bool {
        wanted && !self.hidden
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P1: PadDeviceId = PadDeviceId(1);
    const P2: PadDeviceId = PadDeviceId(2);

    fn router(ui: bool) -> PadRouter {
        let mut router = PadRouter::default();
        router.device_added(P1, PadGlyphSet::Xbox, true);
        router.device_added(P2, PadGlyphSet::PlayStation, true);
        router.set_ui_active(ui, &mut RouterOutput::default());
        router
    }

    fn press(r: &mut PadRouter, now: u64, device: PadDeviceId, button: Button) -> RouterOutput {
        let mut out = RouterOutput::default();
        r.button(now, device, button, true, None, &mut out);
        out
    }

    fn release(r: &mut PadRouter, now: u64, device: PadDeviceId, button: Button) -> RouterOutput {
        let mut out = RouterOutput::default();
        r.button(now, device, button, false, None, &mut out);
        out
    }

    fn tick(r: &mut PadRouter, now: u64) -> RouterOutput {
        let mut out = RouterOutput::default();
        r.tick(now, &mut out);
        out
    }

    fn axis(
        r: &mut PadRouter,
        now: u64,
        device: PadDeviceId,
        axis: Axis,
        value: f32,
    ) -> RouterOutput {
        let mut out = RouterOutput::default();
        r.axis(now, device, axis, value, &mut out);
        out
    }

    fn guest(device: PadDeviceId, button: Button, pressed: bool) -> GuestButton {
        GuestButton {
            device,
            button,
            pressed,
            dequeued: None,
        }
    }

    fn actions(out: &RouterOutput) -> Vec<(PadAction, bool, bool)> {
        out.ui
            .iter()
            .map(|event| (event.action, event.repeat, event.pressed))
            .collect()
    }

    #[test]
    fn guide_opens_the_quick_menu_before_the_guest_and_reports_a_hold() {
        let mut r = router(false);
        let out = press(&mut r, 0, P1, Button::Guide);
        assert!(out.guest.is_empty(), "Guide never reaches the guest");
        assert_eq!(actions(&out), [(PadAction::QuickMenu, false, true)]);
        assert_eq!(r.owner(), Some(P1));
        assert!(tick(&mut r, 999).ui.is_empty());
        assert_eq!(
            actions(&tick(&mut r, 1000)),
            [(PadAction::QuickMenuHold, false, true)]
        );
        assert!(tick(&mut r, 1500).ui.is_empty(), "the hold fires once");
        let out = release(&mut r, 1600, P1, Button::Guide);
        assert!(out.ui.is_empty() && out.guest.is_empty());
    }

    #[test]
    fn guide_tap_sends_no_hold() {
        let mut r = router(true);
        press(&mut r, 0, P2, Button::Guide);
        release(&mut r, 100, P2, Button::Guide);
        assert!(tick(&mut r, 2000).ui.is_empty());
    }

    #[test]
    fn select_start_chord_opens_the_quick_menu_and_hides_both_from_the_guest() {
        let mut r = router(false);
        assert!(press(&mut r, 0, P1, Button::Back).guest.is_empty());
        assert!(press(&mut r, 100, P1, Button::Start).guest.is_empty());
        assert!(tick(&mut r, 300).ui.is_empty(), "held 200 ms of 400");
        let out = tick(&mut r, 500);
        assert_eq!(actions(&out), [(PadAction::QuickMenu, false, true)]);
        assert!(out.guest.is_empty());
        assert_eq!(r.owner(), Some(P1));
        let out = release(&mut r, 600, P1, Button::Start);
        assert!(out.guest.is_empty() && out.ui.is_empty());
        let out = release(&mut r, 610, P1, Button::Back);
        assert!(out.guest.is_empty() && out.ui.is_empty());
        // The next Start is an ordinary one again.
        press(&mut r, 1000, P1, Button::Start);
        assert_eq!(tick(&mut r, 1150).guest, [guest(P1, Button::Start, true)]);
    }

    #[test]
    fn latency_keeps_the_original_dequeue_through_chord_resolution() {
        let mut r = router(false);
        let mut out = RouterOutput::default();
        let press = Some(Duration::from_millis(10));
        let release = Some(Duration::from_millis(60));
        r.button(0, P1, Button::Start, true, press, &mut out);
        assert!(out.guest.is_empty());
        r.button(50, P1, Button::Start, false, release, &mut out);
        assert_eq!(out.guest[0].dequeued, press);
        assert_eq!(out.guest[1].dequeued, release);
        r.button(100, P1, Button::Back, true, release, &mut out);
        assert_eq!(tick(&mut r, 250).guest[0].dequeued, release);
    }

    #[test]
    fn solo_select_or_start_reaches_the_guest_at_most_one_window_late() {
        let mut r = router(false);
        assert!(press(&mut r, 0, P1, Button::Start).guest.is_empty());
        assert!(tick(&mut r, 149).guest.is_empty());
        assert_eq!(tick(&mut r, 150).guest, [guest(P1, Button::Start, true)]);
        assert_eq!(
            release(&mut r, 200, P1, Button::Start).guest,
            [guest(P1, Button::Start, false)]
        );

        // A quick tap is delivered whole, in order, on its release.
        press(&mut r, 1000, P1, Button::Back);
        assert_eq!(
            release(&mut r, 1050, P1, Button::Back).guest,
            [
                guest(P1, Button::Back, true),
                guest(P1, Button::Back, false)
            ]
        );
    }

    #[test]
    fn a_late_second_button_or_a_broken_hold_is_no_chord() {
        let mut r = router(false);
        press(&mut r, 0, P1, Button::Back);
        assert_eq!(tick(&mut r, 160).guest, [guest(P1, Button::Back, true)]);
        // Start after the window, with Select already delivered: plain.
        assert_eq!(
            press(&mut r, 200, P1, Button::Start).guest,
            [guest(P1, Button::Start, true)]
        );
        release(&mut r, 300, P1, Button::Start);
        release(&mut r, 300, P1, Button::Back);

        // Both within the window but released before the hold: delivered.
        press(&mut r, 1000, P1, Button::Start);
        press(&mut r, 1050, P1, Button::Back);
        let out = release(&mut r, 1200, P1, Button::Back);
        assert_eq!(
            out.guest,
            [
                guest(P1, Button::Start, true),
                guest(P1, Button::Back, true),
                guest(P1, Button::Back, false)
            ]
        );
        assert!(out.ui.is_empty());
        assert!(tick(&mut r, 2000).ui.is_empty(), "no late quick menu");
    }

    #[test]
    fn another_button_flushes_a_held_back_chord_press_in_order() {
        let mut r = router(false);
        press(&mut r, 0, P1, Button::Start);
        assert_eq!(
            press(&mut r, 20, P1, Button::South).guest,
            [
                guest(P1, Button::Start, true),
                guest(P1, Button::South, true)
            ]
        );
    }

    #[test]
    fn pads_with_guide_skip_the_chord() {
        let mut r = PadRouter::default();
        r.device_added(P1, PadGlyphSet::Xbox, false);
        assert_eq!(
            press(&mut r, 0, P1, Button::Start).guest,
            [guest(P1, Button::Start, true)]
        );
        press(&mut r, 10, P1, Button::Back);
        assert!(tick(&mut r, 1000).ui.is_empty());
    }

    #[test]
    fn ui_buttons_map_to_the_adr_table_and_never_reach_the_guest() {
        let mut r = router(true);
        for (button, action) in [
            (Button::South, PadAction::Confirm),
            (Button::East, PadAction::Back),
            (Button::West, PadAction::Details),
            (Button::North, PadAction::Search),
            (Button::LeftShoulder, PadAction::PrevTab),
            (Button::RightShoulder, PadAction::NextTab),
        ] {
            let out = press(&mut r, 0, P1, button);
            assert!(out.guest.is_empty());
            assert_eq!(actions(&out), [(action, false, true)], "{button:?}");
            let out = release(&mut r, 10, P1, button);
            assert_eq!(actions(&out), [(action, false, false)], "{button:?}");
        }
        // Start goes through the chord window, then opens the Home menu.
        press(&mut r, 100, P1, Button::Start);
        assert_eq!(
            actions(&tick(&mut r, 250)),
            [(PadAction::Menu, false, true)]
        );
    }

    #[test]
    fn ownership_follows_the_opener_then_the_last_pad_and_survives_disconnect() {
        let mut r = router(true);
        press(&mut r, 0, P2, Button::South);
        assert_eq!(r.owner(), Some(P2));
        release(&mut r, 1, P2, Button::South);
        let out = press(&mut r, 10, P1, Button::South);
        assert_eq!(r.owner(), Some(P1), "without an opener the last pad owns");
        assert_eq!(out.ui[0].glyphs, PadGlyphSet::Xbox);
        release(&mut r, 11, P1, Button::South);

        press(&mut r, 20, P2, Button::Guide);
        assert_eq!(r.owner(), Some(P2));
        let out = press(&mut r, 30, P1, Button::DPadDown);
        assert_eq!(r.owner(), Some(P2), "a second pad does not take over");
        assert_eq!(out.ui[0].device, P1, "but it may still move focus");
        assert_eq!(
            out.ui[0].glyphs,
            PadGlyphSet::PlayStation,
            "hints follow the owner"
        );

        let mut out = RouterOutput::default();
        r.device_removed(P2, &mut out);
        assert_eq!(
            actions(&out),
            [(PadAction::Down, false, false)],
            "the held direction is released"
        );
        assert_eq!(r.owner(), Some(P1), "ownership falls back to the last pad");
        assert!(tick(&mut r, 2000).ui.is_empty(), "no stuck repeat");
        // P1's D-pad release is swallowed.
        assert!(release(&mut r, 2100, P1, Button::DPadDown).ui.is_empty());
    }

    #[test]
    fn closing_the_ui_forgets_the_opener() {
        let mut r = router(true);
        press(&mut r, 0, P2, Button::Guide);
        release(&mut r, 10, P2, Button::Guide);
        r.set_ui_active(false, &mut RouterOutput::default());
        press(&mut r, 20, P1, Button::South);
        assert_eq!(r.owner(), Some(P1));
    }

    #[test]
    fn dpad_repeats_after_the_delay_then_faster() {
        let mut r = router(true);
        assert_eq!(
            actions(&press(&mut r, 0, P1, Button::DPadRight)),
            [(PadAction::Right, false, true)]
        );
        assert!(tick(&mut r, 399).ui.is_empty());
        assert_eq!(
            actions(&tick(&mut r, 400)),
            [(PadAction::Right, true, true)]
        );
        assert!(tick(&mut r, 479).ui.is_empty());
        assert_eq!(actions(&tick(&mut r, 480)).len(), 1);
        // A long frame gap yields one repeat, not a burst.
        assert_eq!(actions(&tick(&mut r, 1000)).len(), 1);
        assert!(tick(&mut r, 1079).ui.is_empty());
        assert_eq!(actions(&tick(&mut r, 1080)).len(), 1);
        // Past two seconds held, every 40 ms.
        let mut at = 1080;
        while at < 2000 {
            at += 80;
            tick(&mut r, at);
        }
        let next = at + 40;
        assert!(tick(&mut r, next - 1).ui.is_empty());
        assert_eq!(
            actions(&tick(&mut r, next)),
            [(PadAction::Right, true, true)]
        );
        assert_eq!(
            actions(&release(&mut r, next + 5, P1, Button::DPadRight)),
            [(PadAction::Right, false, false)]
        );
        assert!(tick(&mut r, next + 500).ui.is_empty());
    }

    #[test]
    fn left_stick_hysteresis_does_not_chatter() {
        let mut r = router(true);
        assert!(axis(&mut r, 0, P1, Axis::LeftY, 0.49).ui.is_empty());
        assert_eq!(
            actions(&axis(&mut r, 10, P1, Axis::LeftY, 0.5)),
            [(PadAction::Down, false, true)]
        );
        // Noise between the two thresholds changes nothing.
        for (at, value) in [(20, 0.36), (30, 0.49), (40, 0.35), (50, 0.6), (60, 0.4)] {
            assert!(
                axis(&mut r, at, P1, Axis::LeftY, value).ui.is_empty(),
                "{value}"
            );
        }
        assert_eq!(
            actions(&axis(&mut r, 70, P1, Axis::LeftY, 0.34)),
            [(PadAction::Down, false, false)]
        );
        assert!(axis(&mut r, 80, P1, Axis::LeftY, 0.45).ui.is_empty());
        // Up is negative in SDL.
        assert_eq!(
            actions(&axis(&mut r, 90, P1, Axis::LeftY, -0.8)),
            [(PadAction::Up, false, true)]
        );
    }

    #[test]
    fn dpad_and_stick_on_one_direction_make_one_press_and_one_release() {
        let mut r = router(true);
        assert_eq!(
            actions(&press(&mut r, 0, P1, Button::DPadRight)),
            [(PadAction::Right, false, true)]
        );
        assert!(
            axis(&mut r, 100, P1, Axis::LeftX, 0.9).ui.is_empty(),
            "a second source adds no press"
        );
        assert_eq!(
            actions(&tick(&mut r, 400)),
            [(PadAction::Right, true, true)],
            "one repeat, not one per source"
        );
        assert!(
            release(&mut r, 450, P1, Button::DPadRight).ui.is_empty(),
            "the stick still holds Right"
        );
        // The stick inherits the repeat's timing: next at 480.
        assert_eq!(
            actions(&tick(&mut r, 480)),
            [(PadAction::Right, true, true)]
        );
        assert_eq!(
            actions(&axis(&mut r, 500, P1, Axis::LeftX, 0.)),
            [(PadAction::Right, false, false)]
        );
        assert!(tick(&mut r, 2000).ui.is_empty(), "no repeat after release");

        // The other order: stick first, D-pad released last.
        axis(&mut r, 3000, P1, Axis::LeftX, 0.9);
        press(&mut r, 3010, P1, Button::DPadRight);
        assert!(axis(&mut r, 3020, P1, Axis::LeftX, 0.).ui.is_empty());
        assert_eq!(
            actions(&release(&mut r, 3030, P1, Button::DPadRight)),
            [(PadAction::Right, false, false)]
        );
    }

    #[test]
    fn a_reset_releases_a_doubly_held_action_once() {
        let mut r = router(true);
        press(&mut r, 0, P1, Button::DPadUp);
        axis(&mut r, 0, P1, Axis::LeftY, -1.);
        let mut out = RouterOutput::default();
        r.reset_neutral(&mut out);
        assert_eq!(actions(&out), [(PadAction::Up, false, false)]);
    }

    #[test]
    fn remapping_updates_the_chord_flag() {
        let mut r = router(false);
        r.device_remapped(P1, PadGlyphSet::Xbox, false);
        assert_eq!(
            press(&mut r, 0, P1, Button::Start).guest,
            [guest(P1, Button::Start, true)],
            "a pad that gained Guide skips the chord"
        );
        r.device_remapped(PadDeviceId(9), PadGlyphSet::Switch, true);
        assert!(
            press(&mut r, 0, PadDeviceId(9), Button::South)
                .guest
                .is_empty()
        );
    }

    #[test]
    fn left_stick_follows_the_dominant_axis_and_repeats() {
        let mut r = router(true);
        axis(&mut r, 0, P1, Axis::LeftX, 0.6);
        // A weaker vertical component does not steal the direction.
        assert!(axis(&mut r, 10, P1, Axis::LeftY, 0.55).ui.is_empty());
        assert_eq!(
            actions(&axis(&mut r, 20, P1, Axis::LeftY, 0.9)),
            [
                (PadAction::Right, false, false),
                (PadAction::Down, false, true)
            ]
        );
        assert!(tick(&mut r, 419).ui.is_empty());
        assert_eq!(actions(&tick(&mut r, 420)), [(PadAction::Down, true, true)]);
    }

    #[test]
    fn right_stick_scrolls_past_its_dead_zone_every_frame() {
        let mut r = router(true);
        axis(&mut r, 0, P1, Axis::RightY, 0.2);
        assert!(tick(&mut r, 16).ui.is_empty(), "inside the dead zone");
        axis(&mut r, 20, P1, Axis::RightY, 0.6);
        axis(&mut r, 20, P1, Axis::RightX, -1.);
        for at in [33, 50] {
            let out = tick(&mut r, at);
            let [event] = out.ui.as_slice() else {
                panic!("one scroll per frame: {:?}", out.ui);
            };
            let PadAction::Scroll(x, y) = event.action else {
                panic!("{event:?}");
            };
            assert!((x + 1.).abs() < 1e-6, "{x}");
            assert!((y - 0.5).abs() < 1e-6, "{y}");
            assert!(event.pressed && !event.repeat);
        }
        assert!(
            axis(&mut r, 60, P1, Axis::RightY, 0.).ui.is_empty(),
            "no focus move"
        );
    }

    #[test]
    fn triggers_page_with_hysteresis() {
        let mut r = router(true);
        assert_eq!(
            actions(&axis(&mut r, 0, P1, Axis::TriggerRight, 0.7)),
            [(PadAction::PageNext, false, true)]
        );
        assert!(axis(&mut r, 10, P1, Axis::TriggerRight, 0.4).ui.is_empty());
        assert_eq!(
            actions(&axis(&mut r, 20, P1, Axis::TriggerRight, 0.1)),
            [(PadAction::PageNext, false, false)]
        );
        assert_eq!(
            actions(&axis(&mut r, 30, P1, Axis::TriggerLeft, 1.)),
            [(PadAction::PagePrev, false, true)]
        );
    }

    #[test]
    fn sticks_and_triggers_do_nothing_in_game() {
        let mut r = router(false);
        let out = axis(&mut r, 0, P1, Axis::LeftX, 1.);
        assert!(out.ui.is_empty() && out.guest.is_empty());
        axis(&mut r, 0, P1, Axis::RightY, 1.);
        axis(&mut r, 0, P1, Axis::TriggerLeft, 1.);
        assert!(tick(&mut r, 100).ui.is_empty());
    }

    /// Run `transition` with P1 holding Confirm, Right on the D-pad and the
    /// left stick up, and check that nothing stays stuck afterwards.
    fn neutral_after(transition: impl FnOnce(&mut PadRouter, &mut RouterOutput)) {
        let mut r = router(true);
        press(&mut r, 0, P1, Button::South);
        press(&mut r, 0, P1, Button::DPadRight);
        axis(&mut r, 0, P1, Axis::LeftY, -1.);
        axis(&mut r, 0, P1, Axis::RightX, 1.);
        let mut out = RouterOutput::default();
        transition(&mut r, &mut out);
        let mut released = actions(&out);
        released.retain(|(_, _, pressed)| !pressed);
        assert_eq!(
            released.len(),
            3,
            "every held UI action released: {released:?}"
        );
        // No repeat, no scroll, no phantom confirm or release afterwards.
        let after = tick(&mut r, 5000);
        assert!(after.ui.is_empty(), "{:?}", after.ui);
        if r.ui_active {
            assert!(release(&mut r, 5001, P1, Button::South).ui.is_empty());
            assert!(release(&mut r, 5002, P1, Button::DPadRight).ui.is_empty());
            // The stick stays latched off until it centres.
            assert!(axis(&mut r, 5003, P1, Axis::LeftY, -0.9).ui.is_empty());
            axis(&mut r, 5004, P1, Axis::LeftY, 0.);
            assert_eq!(
                actions(&axis(&mut r, 5005, P1, Axis::LeftY, -0.9)),
                [(PadAction::Up, false, true)]
            );
            assert!(
                tick(&mut r, 5006).ui.is_empty(),
                "the right stick waits to centre"
            );
        }
    }

    #[test]
    fn overlay_transitions_return_to_neutral() {
        neutral_after(|r, out| r.set_overlay_active(true, out));
    }

    #[test]
    fn focus_loss_and_remapping_return_to_neutral() {
        // The platform calls `reset_neutral` on focus loss.
        neutral_after(PadRouter::reset_neutral);
        neutral_after(|r, out| r.set_remapping(true, out));
    }

    #[test]
    fn ui_handover_returns_to_neutral() {
        neutral_after(|r, out| r.set_ui_active(false, out));
    }

    #[test]
    fn disconnect_releases_what_the_guest_holds() {
        let mut r = router(false);
        press(&mut r, 0, P1, Button::South);
        press(&mut r, 0, P2, Button::East);
        let mut out = RouterOutput::default();
        r.device_removed(P1, &mut out);
        assert_eq!(
            out.guest,
            [
                guest(P1, Button::South, false),
                guest(P2, Button::East, false)
            ]
        );
        // P2's release was already sent; its physical release is swallowed.
        assert!(release(&mut r, 10, P2, Button::East).guest.is_empty());
        // A removed pad's events are ignored.
        assert!(press(&mut r, 20, P1, Button::South).guest.is_empty());
    }

    #[test]
    fn a_pending_chord_press_never_reaches_anyone_after_a_reset() {
        let mut r = router(false);
        press(&mut r, 0, P1, Button::Start);
        let mut out = RouterOutput::default();
        r.reset_neutral(&mut out);
        assert!(out.guest.is_empty());
        assert!(tick(&mut r, 500).guest.is_empty());
        assert!(release(&mut r, 600, P1, Button::Start).guest.is_empty());
    }

    #[test]
    fn sdl_gamepad_types_map_to_glyph_sets() {
        use GamepadType as T;
        for (kind, glyphs) in [
            (T::Xbox360, PadGlyphSet::Xbox),
            (T::XboxOne, PadGlyphSet::Xbox),
            (T::PS3, PadGlyphSet::PlayStation),
            (T::PS4, PadGlyphSet::PlayStation),
            (T::PS5, PadGlyphSet::PlayStation),
            (T::NintendoSwitchPro, PadGlyphSet::Switch),
            (T::NintendoSwitchJoyconLeft, PadGlyphSet::Switch),
            (T::NintendoSwitchJoyconRight, PadGlyphSet::Switch),
            (T::NintendoSwitchJoyconPair, PadGlyphSet::Switch),
            (T::Standard, PadGlyphSet::Generic),
            (T::Unknown, PadGlyphSet::Generic),
        ] {
            assert_eq!(glyphs_for(kind), glyphs, "{kind:?}");
        }
        // Unknown pads and screen readers name controls by position.
        let south = top_ui::PadControl::South;
        assert_eq!(PadGlyphSet::Generic.label(south), "South button");
        assert_eq!(
            PadGlyphSet::PlayStation.accessible_name(south),
            "South button"
        );
    }

    #[test]
    fn axis_values_are_fractions_of_full_deflection() {
        assert!((axis_value(i16::MAX) - 1.).abs() < f32::EPSILON);
        assert!((axis_value(i16::MIN) + 1.).abs() < f32::EPSILON);
        assert!(axis_value(0).abs() < f32::EPSILON);
    }

    #[test]
    fn cursor_hides_on_ui_input_and_returns_on_mouse_motion() {
        let mut cursor = CursorVisibility::default();
        assert!(cursor.visible(true));
        cursor.input(false);
        assert!(cursor.visible(true), "input that the UI does not own");
        cursor.input(true);
        assert!(!cursor.visible(true));
        cursor.mouse_moved();
        assert!(cursor.visible(true));
        assert!(!cursor.visible(false), "the frame may still hide it");
        cursor.set_living_room(true);
        assert!(cursor.living_room());
        cursor.input(true);
        cursor.set_living_room(false);
        assert!(cursor.visible(true), "leaving the living room restores it");
    }
}
