// SPDX-License-Identifier: MPL-2.0
//! Desktop `ComLynx` desk for 2–8 linked Atari Lynx consoles (ADR-0027 §7, #412).
//!
//! Lets the player choose the console count (`2..=8`), assign host controllers
//! or keyboard profiles to each seat (`Seat A`..`Seat H`), load cartridge media
//! and verified `lynx-boot` firmware per seat, switch between tiled grid and
//! one-window-per-seat presentation respecting Lynx rotation, and route 48 kHz
//! stereo audio focus with a live shortcut (`F6` / `Shift+F6` / `Alt+1..8`).

use std::{
    fs, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

use sha2::{Digest, Sha256};
use top_content::{
    Source,
    firmware::Slot,
    lynx::{self as cart, BootMode, ResolveOptions, Rotation},
};
use top_gfx::{
    FrameParams, FrameRef, GfxBackend as _, PixelFormat, PresentRequest, Ratio,
    Rotation as GfxRotation, Scaling, SourceRef, SurfaceConfig, SurfaceEvent, Vsync, viewport,
};
use top_gfx_sdl::SdlBackend;
use top_host_api::{HostEvent, HostEventKind};
use top_platform_sdl::{
    RenderEvent, SdlAudio, Window, create_canvas, create_window, recover_renderer,
};
use top_runtime::{
    Command, Event, FrameReceiver, MonotonicClock, Runtime, RuntimeOptions,
    input::{Button, Control, Input, InputProvider, Layout, SeatBinding},
    launch::lynx::{
        self as rt, LYNX_BLL_DIRECT_LOAD_KEY, LynxLaunchParams, LynxLinkSeatLaunch, LynxModel,
    },
};
use top_session::{
    LYNX_LINK_AUDIO_FOCUS_KEY, LynxLinkGridLayout, LynxLinkSeatRect, LynxSeat,
    lynx_link_grid_layout, lynx_seat_key, lynx_seat_label,
};
use top_ui::{
    ColorImage, Key, Ui, UiEvent, UiFrame, UiInput, game_list::ImageVariant, settings::DataFolder,
};

use super::{Desktop, FileChoice};

/// Minimum number of consoles in a `ComLynx` link session.
pub(super) const MIN_SEATS: usize = 2;
/// Maximum number of consoles in a `ComLynx` link session.
pub(super) const MAX_SEATS: usize = LynxSeat::ALL.len();

const LYNX_BUTTONS: [Button; 9] = [
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::B,
    Button::A,
    Button::L,
    Button::R,
    Button::Start,
];

/// Primary keyboard profile (Arrows · A/S · Q/E · Enter).
const KEYBOARD_1_KEYS: [u16; 9] = [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x14, 0x08, 0x28];
/// Secondary keyboard profile (I/K/J/L · N/M · U/O · P).
const KEYBOARD_2_KEYS: [u16; 9] = [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x18, 0x12, 0x13];
/// Tertiary keyboard profile (Numpad 8/2/4/6 · 0/. · 7/9 · Enter).
const KEYBOARD_3_KEYS: [u16; 9] = [0x60, 0x5a, 0x5c, 0x5e, 0x62, 0x63, 0x5f, 0x61, 0x58];

/// Screen arrangement for a live `ComLynx` session.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ScreenArrangement {
    /// Tile all seats inside the main window respecting each seat's rotation.
    #[default]
    Grid,
    /// Open one resizable native SDL window per active seat.
    SeparateWindows,
}

impl ScreenArrangement {
    const fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grid (one window)",
            Self::SeparateWindows => "One window per seat",
        }
    }
}

/// Hardware model override for one `ComLynx` seat.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum SeatModelChoice {
    #[default]
    Auto,
    LynxI,
    LynxII,
}

impl SeatModelChoice {
    const ALL: [Self; 3] = [Self::Auto, Self::LynxI, Self::LynxII];

    const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::LynxI => "Lynx I",
            Self::LynxII => "Lynx II",
        }
    }

    const fn option_value(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::LynxI => Some("lynx1"),
            Self::LynxII => Some("lynx2"),
        }
    }
}

/// Display orientation override for one `ComLynx` seat.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum SeatRotationChoice {
    #[default]
    Auto,
    Landscape,
    Cw90,
    Ccw90,
}

impl SeatRotationChoice {
    const ALL: [Self; 4] = [Self::Auto, Self::Landscape, Self::Cw90, Self::Ccw90];

    const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Landscape => "Landscape",
            Self::Cw90 => "90° CW",
            Self::Ccw90 => "90° CCW",
        }
    }

    const fn resolve(self, default_rotation: Rotation) -> Rotation {
        match self {
            Self::Auto => default_rotation,
            Self::Landscape => Rotation::None,
            Self::Cw90 => Rotation::Cw90,
            Self::Ccw90 => Rotation::Ccw90,
        }
    }
}

/// Host input assignment driving one `ComLynx` seat (`Seat A`..`Seat H`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SeatController {
    PadAndKeyboard1(u8),
    PadAndKeyboard2(u8),
    Keyboard1,
    Keyboard2,
    Keyboard3,
    Pad(u8),
    None,
}

impl SeatController {
    /// Ordered cycle of host controller assignments selectable in the UI.
    pub(super) const CHOICES: [Self; 14] = [
        Self::PadAndKeyboard1(0),
        Self::PadAndKeyboard2(1),
        Self::Keyboard1,
        Self::Keyboard2,
        Self::Keyboard3,
        Self::Pad(0),
        Self::Pad(1),
        Self::Pad(2),
        Self::Pad(3),
        Self::Pad(4),
        Self::Pad(5),
        Self::Pad(6),
        Self::Pad(7),
        Self::None,
    ];

    /// Default assignment for `seat`: Seat A gets Pad 1 + Keyboard 1, Seat B
    /// gets Pad 2 + Keyboard 2, and Seats C–H get Gamepads 3–8.
    #[must_use]
    pub(super) const fn default_for(seat: LynxSeat) -> Self {
        match seat {
            LynxSeat::A => Self::PadAndKeyboard1(0),
            LynxSeat::B => Self::PadAndKeyboard2(1),
            LynxSeat::C => Self::Pad(2),
            LynxSeat::D => Self::Pad(3),
            LynxSeat::E => Self::Pad(4),
            LynxSeat::F => Self::Pad(5),
            LynxSeat::G => Self::Pad(6),
            LynxSeat::H => Self::Pad(7),
        }
    }

    #[must_use]
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::PadAndKeyboard1(0) => "Pad 1 + Keys 1",
            Self::PadAndKeyboard2(1) => "Pad 2 + Keys 2",
            Self::PadAndKeyboard1(_) => "Pad + Keys 1",
            Self::PadAndKeyboard2(_) => "Pad + Keys 2",
            Self::Keyboard1 => "Keys 1",
            Self::Keyboard2 => "Keys 2",
            Self::Keyboard3 => "Keys 3",
            Self::Pad(0) => "Pad 1",
            Self::Pad(1) => "Pad 2",
            Self::Pad(2) => "Pad 3",
            Self::Pad(3) => "Pad 4",
            Self::Pad(4) => "Pad 5",
            Self::Pad(5) => "Pad 6",
            Self::Pad(6) => "Pad 7",
            Self::Pad(7) => "Pad 8",
            Self::Pad(_) => "Gamepad",
            Self::None => "Unassigned",
        }
    }

    #[must_use]
    const fn hint(self) -> &'static str {
        match self {
            Self::PadAndKeyboard1(_) | Self::Keyboard1 => "Arrows · A/S · Q/E · Enter",
            Self::PadAndKeyboard2(_) | Self::Keyboard2 => "IJKL · N/M · U/O · P",
            Self::Keyboard3 => "Numpad 8246 · 0/. · 7/9 · Enter",
            Self::Pad(_) => "D-pad · B/A · L/R · Start",
            Self::None => "No controller assigned",
        }
    }

    #[must_use]
    pub(super) fn next_choice(self) -> Self {
        let index = Self::CHOICES
            .iter()
            .position(|&candidate| candidate == self)
            .unwrap_or(0);
        Self::CHOICES[(index + 1) % Self::CHOICES.len()]
    }

    #[must_use]
    pub(super) fn prev_choice(self) -> Self {
        let index = Self::CHOICES
            .iter()
            .position(|&candidate| candidate == self)
            .unwrap_or(0);
        Self::CHOICES[(index + Self::CHOICES.len() - 1) % Self::CHOICES.len()]
    }
}

/// Build multi-seat host control bindings for `seat_count` `ComLynx` seats.
#[must_use]
pub(super) fn seat_bindings(seat_count: usize, assignments: &[SeatController]) -> Vec<SeatBinding> {
    let count = seat_count.clamp(MIN_SEATS, MAX_SEATS);
    let mut bindings = Vec::new();
    for (index, &assignment) in assignments.iter().take(count).enumerate() {
        let seat = u8::try_from(index).unwrap_or(0);
        let push_pad = |out: &mut Vec<SeatBinding>, slot: u8| {
            for button in LYNX_BUTTONS {
                out.push(SeatBinding::new(
                    Control::Gamepad(slot, button),
                    seat,
                    button,
                ));
            }
        };
        let push_keys = |out: &mut Vec<SeatBinding>, keys: [u16; 9]| {
            for (button, key) in LYNX_BUTTONS.into_iter().zip(keys) {
                out.push(SeatBinding::new(Control::Key(key), seat, button));
            }
        };
        match assignment {
            SeatController::PadAndKeyboard1(slot) => {
                push_pad(&mut bindings, slot);
                push_keys(&mut bindings, KEYBOARD_1_KEYS);
            }
            SeatController::PadAndKeyboard2(slot) => {
                push_pad(&mut bindings, slot);
                push_keys(&mut bindings, KEYBOARD_2_KEYS);
            }
            SeatController::Keyboard1 => push_keys(&mut bindings, KEYBOARD_1_KEYS),
            SeatController::Keyboard2 => push_keys(&mut bindings, KEYBOARD_2_KEYS),
            SeatController::Keyboard3 => push_keys(&mut bindings, KEYBOARD_3_KEYS),
            SeatController::Pad(slot) => push_pad(&mut bindings, slot),
            SeatController::None => {}
        }
    }
    bindings
}

/// Live audio-focus shortcut parsed from a UI keyboard event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FocusShortcut {
    Next,
    Previous,
    Seat(LynxSeat),
}

/// Match `ComLynx` audio-focus shortcuts: `F6` (next seat), `Shift+F6` (previous
/// seat), and `Alt+1`..`Alt+8` (jump directly to an active seat).
#[must_use]
pub(super) fn audio_focus_shortcut(event: &UiEvent, seat_count: usize) -> Option<FocusShortcut> {
    let UiEvent::Key {
        key,
        pressed: true,
        repeat: false,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    let count = seat_count.clamp(MIN_SEATS, MAX_SEATS);
    if *key == Key::F6 && !modifiers.ctrl && !modifiers.alt && !modifiers.command {
        return Some(if modifiers.shift {
            FocusShortcut::Previous
        } else {
            FocusShortcut::Next
        });
    }
    if modifiers.alt && !modifiers.ctrl && !modifiers.command && !modifiers.shift {
        let index = match key {
            Key::Num1 => 0,
            Key::Num2 => 1,
            Key::Num3 => 2,
            Key::Num4 => 3,
            Key::Num5 => 4,
            Key::Num6 => 5,
            Key::Num7 => 6,
            Key::Num8 => 7,
            _ => return None,
        };
        if index < count {
            return Some(FocusShortcut::Seat(LynxSeat::ALL[index]));
        }
    }
    None
}

/// Step audio focus forward or backward within `0..seat_count`.
#[must_use]
pub(super) fn next_audio_focus(
    current: LynxSeat,
    seat_count: usize,
    shortcut: FocusShortcut,
) -> LynxSeat {
    let count = seat_count.clamp(MIN_SEATS, MAX_SEATS);
    let idx = current.index().min(count - 1);
    match shortcut {
        FocusShortcut::Next => LynxSeat::ALL[(idx + 1) % count],
        FocusShortcut::Previous => LynxSeat::ALL[(idx + count - 1) % count],
        FocusShortcut::Seat(seat) if seat.index() < count => seat,
        FocusShortcut::Seat(_) => LynxSeat::ALL[idx],
    }
}

/// Initial logical window size (`3×` integer scale) for one `ComLynx` seat
/// respecting its resolved display orientation.
#[must_use]
pub(super) const fn seat_window_initial_size(rotation: Rotation) -> [u32; 2] {
    match rotation {
        Rotation::None => [480, 306],
        Rotation::Cw90 | Rotation::Ccw90 => [306, 480],
    }
}

/// Window title for one per-seat `ComLynx` window, flagging the active audio seat.
#[must_use]
pub(super) fn seat_window_title(seat: LynxSeat, audio_focus: LynxSeat) -> String {
    if seat == audio_focus {
        format!("Atari Lynx — {} (Audio)", lynx_seat_label(seat))
    } else {
        format!("Atari Lynx — {}", lynx_seat_label(seat))
    }
}

/// Borrow one seat's sub-rectangle from a composite `Xrgb8888` grid frame
/// without copying rows.
#[must_use]
pub(super) fn slice_seat_frame(
    frame: FrameRef<'_>,
    rect: LynxLinkSeatRect,
) -> Option<FrameRef<'_>> {
    if frame.format != PixelFormat::Xrgb8888
        || rect.width == 0
        || rect.height == 0
        || rect.x.checked_add(rect.width)? > frame.width
        || rect.y.checked_add(rect.height)? > frame.height
    {
        return None;
    }
    let pitch = usize::try_from(frame.pitch).ok()?;
    let start = usize::try_from(rect.y).ok()? * pitch + usize::try_from(rect.x).ok()? * 4;
    let row_bytes = usize::try_from(rect.width).ok()? * 4;
    let needed = (usize::try_from(rect.height).ok()? - 1) * pitch + row_bytes;
    let pixels = frame.pixels.get(start..start + needed)?;
    Some(FrameRef {
        pixels,
        width: rect.width,
        height: rect.height,
        pitch: frame.pitch,
        format: frame.format,
        aspect: Ratio {
            numerator: u64::from(rect.width),
            denominator: NonZeroU64::new(u64::from(rect.height)).unwrap_or(NonZeroU64::MIN),
        },
        field: None,
    })
}

/// Extract packed RGB888 bytes for one seat's rectangle inside a composite
/// `Xrgb8888` grid frame for egui `ColorImage` display.
fn extract_seat_rgb(frame: FrameRef<'_>, rect: LynxLinkSeatRect) -> Option<ColorImage> {
    let sub = slice_seat_frame(frame, rect)?;
    let width = usize::try_from(sub.width).ok()?;
    let height = usize::try_from(sub.height).ok()?;
    let pitch = usize::try_from(sub.pitch).ok()?;
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        let row = sub.pixels.get(y * pitch..y * pitch + width * 4)?;
        for bytes in row.as_chunks::<4>().0 {
            let [_, r, g, b] =
                u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).to_be_bytes();
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    Some(ColorImage::from_rgb([width, height], &rgb))
}

#[derive(Clone, Debug)]
struct SeatSetup {
    cart: Option<PathBuf>,
    boot_override: Option<PathBuf>,
    controller: SeatController,
    model: SeatModelChoice,
    rotation: SeatRotationChoice,
}

impl SeatSetup {
    fn for_seat(seat: LynxSeat) -> Self {
        Self {
            cart: None,
            boot_override: None,
            controller: SeatController::default_for(seat),
            model: SeatModelChoice::Auto,
            rotation: SeatRotationChoice::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PickerTarget {
    Cart(LynxSeat),
    Boot(LynxSeat),
}

struct Live {
    runtime: Runtime,
    frames: FrameReceiver,
    picture: Option<top_gfx::OwnedFrame>,
    rotations: Vec<Rotation>,
    layout: LynxLinkGridLayout,
    _audio: Option<SdlAudio>,
}

/// Native per-seat display window. Renderer drops before its SDL window.
struct SeatWindow {
    seat: LynxSeat,
    backend: SdlBackend,
    window: Window,
    configured_size: [u32; 2],
}

impl Drop for SeatWindow {
    fn drop(&mut self) {
        self.backend.retire_surface();
    }
}

impl SeatWindow {
    fn open(
        main: &Window,
        seat: LynxSeat,
        rotation: Rotation,
        audio_focus: LynxSeat,
    ) -> io::Result<Self> {
        let title = seat_window_title(seat, audio_focus);
        let window = create_window(
            main.subsystem(),
            &title,
            seat_window_initial_size(rotation),
            false,
        )?;
        let mut backend = SdlBackend::default();
        backend.attach_window(create_canvas(&window, None)?);
        Ok(Self {
            seat,
            backend,
            window,
            configured_size: [0, 0],
        })
    }

    fn present(
        &mut self,
        frame: &top_gfx::OwnedFrame,
        rect: LynxLinkSeatRect,
    ) -> Result<(), String> {
        if self.window.is_minimized() {
            return Ok(());
        }
        let (w, h) = self.window.size_in_pixels();
        let size = [w, h];
        if size.contains(&0) {
            return Ok(());
        }
        if self.configured_size != size {
            self.backend
                .configure_surface(&SurfaceConfig { size })
                .map_err(|error| format!("Seat window surface failed: {error}"))?;
            self.configured_size = size;
        }
        let Some(sub) = slice_seat_frame(frame.as_frame(), rect) else {
            return Ok(());
        };
        let dst = viewport(size, sub.aspect, GfxRotation::R0, Scaling::Fit);
        let mut ctx = match self.backend.begin_frame() {
            Ok(ctx) => ctx,
            Err(SurfaceEvent::Occluded) => return Ok(()),
            Err(event) => return Err(format!("Seat window begin_frame: {event:?}")),
        };
        self.backend
            .draw_source(
                &mut ctx,
                SourceRef::Software(sub),
                dst,
                None,
                &FrameParams::default(),
            )
            .map_err(|error| format!("Seat window draw failed: {error}"))?;
        self.backend
            .end_frame(ctx, PresentRequest { vsync: Vsync::Off })
            .map_err(|event| format!("Seat window present: {event:?}"))?;
        Ok(())
    }
}

/// Interactive desktop desk for linked `ComLynx` (`2..=8` Atari Lynx consoles).
pub(super) struct LinkDesk {
    pub(super) open: bool,
    seat_count: usize,
    seats: [SeatSetup; MAX_SEATS],
    arrangement: ScreenArrangement,
    follow_window_focus: bool,
    focus: LynxSeat,
    anchor: LynxSeat,
    request: Option<PickerTarget>,
    picker: Option<(PickerTarget, Receiver<FileChoice>)>,
    live: Option<Live>,
    seat_windows: Vec<SeatWindow>,
    notice: Option<String>,
}

impl Default for LinkDesk {
    fn default() -> Self {
        Self {
            open: false,
            seat_count: MIN_SEATS,
            seats: LynxSeat::ALL.map(SeatSetup::for_seat),
            arrangement: ScreenArrangement::Grid,
            follow_window_focus: false,
            focus: LynxSeat::A,
            anchor: LynxSeat::A,
            request: None,
            picker: None,
            live: None,
            seat_windows: Vec::new(),
            notice: None,
        }
    }
}

impl LinkDesk {
    pub(super) fn running(&self) -> bool {
        self.live.is_some()
    }

    pub(super) fn seat_count(&self) -> usize {
        self.seat_count
    }

    pub(super) fn set_seat_count(&mut self, count: usize) {
        self.seat_count = count.clamp(MIN_SEATS, MAX_SEATS);
        if self.focus.index() >= self.seat_count {
            self.focus = LynxSeat::ALL[self.seat_count - 1];
        }
        if self.anchor.index() >= self.seat_count {
            self.anchor = LynxSeat::A;
        }
    }

    #[cfg(test)]
    pub(super) fn arrangement(&self) -> ScreenArrangement {
        self.arrangement
    }

    #[cfg(test)]
    pub(super) fn set_arrangement(&mut self, arrangement: ScreenArrangement) {
        self.arrangement = arrangement;
    }

    #[cfg(test)]
    pub(super) fn audio_focus(&self) -> LynxSeat {
        self.focus
    }

    #[cfg(test)]
    pub(super) fn controller(&self, seat: LynxSeat) -> SeatController {
        self.seats[seat.index()].controller
    }

    #[cfg(test)]
    pub(super) fn set_controller(&mut self, seat: LynxSeat, controller: SeatController) {
        self.seats[seat.index()].controller = controller;
    }

    pub(super) fn seat_bindings(&self) -> Vec<SeatBinding> {
        let controllers: Vec<_> = self.seats[..self.seat_count]
            .iter()
            .map(|seat| seat.controller)
            .collect();
        seat_bindings(self.seat_count, &controllers)
    }

    pub(super) fn window_ids(&self) -> Vec<u32> {
        self.seat_windows
            .iter()
            .map(|seat_win| seat_win.window.id())
            .collect()
    }

    pub(super) fn stop(&mut self) -> io::Result<()> {
        self.seat_windows.clear();
        self.live
            .take()
            .map_or(Ok(()), |live| live.runtime.shutdown())
    }

    pub(super) fn apply_focus_shortcut(&mut self, shortcut: FocusShortcut) -> bool {
        let next = next_audio_focus(self.focus, self.seat_count, shortcut);
        self.switch_audio_focus(next)
    }

    fn switch_audio_focus(&mut self, seat: LynxSeat) -> bool {
        if seat.index() >= self.seat_count || seat == self.focus {
            return false;
        }
        let previous = self.focus;
        self.focus = seat;
        if let Some(live) = &self.live {
            let event = HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: LYNX_LINK_AUDIO_FOCUS_KEY.into(),
                    value: lynx_seat_key(seat).into(),
                },
            };
            if let Err(error) = live.runtime.send(0, Command::Input(event)) {
                self.focus = previous;
                self.notice = Some(error.to_string());
                return false;
            }
        }
        self.refresh_window_titles();
        true
    }

    fn push_live_bindings(&mut self) {
        let Some(live) = &self.live else { return };
        let seats = u8::try_from(self.seat_count).unwrap_or(2);
        let bindings = self.seat_bindings();
        if let Err(error) = live
            .runtime
            .send(0, Command::SetSeatBindings { seats, bindings })
        {
            self.notice = Some(error.to_string());
        }
    }

    fn refresh_window_titles(&self) {
        for seat_win in &self.seat_windows {
            let title = seat_window_title(seat_win.seat, self.focus);
            let _ = seat_win.window.set_title(&title);
        }
    }

    pub(super) fn pump(
        &mut self,
        window: &Window,
        closed_windows: &[u32],
        aux_render: &[(u32, RenderEvent)],
        focused_window: Option<u32>,
    ) -> bool {
        let mut dirty = self.pump_pickers(window);
        if !closed_windows.is_empty()
            && self
                .seat_windows
                .iter()
                .any(|seat_win| closed_windows.contains(&seat_win.window.id()))
        {
            self.seat_windows.clear();
            self.arrangement = ScreenArrangement::Grid;
            self.notice = Some("Closed per-seat windows; showing tiled grid.".into());
            dirty = true;
        }
        if self.follow_window_focus
            && let Some(id) = focused_window
            && let Some(seat) = self
                .seat_windows
                .iter()
                .find(|seat_win| seat_win.window.id() == id)
                .map(|seat_win| seat_win.seat)
        {
            dirty |= self.switch_audio_focus(seat);
        }
        for &(id, event) in aux_render {
            if let Some(seat_win) = self
                .seat_windows
                .iter_mut()
                .find(|seat_win| seat_win.window.id() == id)
            {
                if let Err(error) =
                    recover_renderer(&seat_win.window, &mut seat_win.backend, event, None)
                {
                    self.notice = Some(format!("Seat window renderer recovery failed: {error}"));
                } else {
                    seat_win.configured_size = [0, 0];
                }
                dirty = true;
            }
        }
        let mut frame_updated = false;
        if let Some(live) = &mut self.live {
            if let Some(top_gfx::FramePacket::Software(next)) = live.frames.take() {
                if let Some(old) = live.picture.replace(next) {
                    live.frames.recycle(old);
                }
                frame_updated = true;
                dirty = true;
            }
            while let Ok(event) = live.runtime.events().try_recv() {
                match event {
                    Event::SaveFailed(error) => {
                        self.notice = Some(format!("Lynx save could not be written. {error}"));
                        dirty = true;
                    }
                    Event::Stopped(_) => {
                        self.notice = Some("The ComLynx session stopped.".into());
                        dirty = true;
                    }
                    Event::Command {
                        result: Err(error), ..
                    } => {
                        self.notice = Some(format!(
                            "The ComLynx session refused the command. {error:?}"
                        ));
                        dirty = true;
                    }
                    _ => {}
                }
            }
        }
        dirty |= self.sync_seat_windows(window, frame_updated);
        dirty
    }

    fn pump_pickers(&mut self, window: &Window) -> bool {
        let mut dirty = false;
        if let Some(target) = self.request.take() {
            let (send, receive) = mpsc::channel();
            let result = match target {
                PickerTarget::Cart(_) => top_platform_sdl::choose_rom(window, move |choice| {
                    let _ = send.send(choice);
                }),
                PickerTarget::Boot(_) => top_platform_sdl::choose_firmware(window, move |choice| {
                    let _ = send.send(choice);
                }),
            };
            match result {
                Ok(()) => self.picker = Some((target, receive)),
                Err(error) => self.notice = Some(error.to_string()),
            }
            dirty = true;
        }
        if let Some((target, receive)) = &self.picker
            && let Ok(choice) = receive.try_recv()
        {
            match choice {
                Ok(Some(path)) => match *target {
                    PickerTarget::Cart(seat) => self.seats[seat.index()].cart = Some(path),
                    PickerTarget::Boot(seat) => self.seats[seat.index()].boot_override = Some(path),
                },
                Ok(None) => {}
                Err(error) => self.notice = Some(error.to_string()),
            }
            self.picker = None;
            dirty = true;
        }
        dirty
    }

    fn sync_seat_windows(&mut self, main: &Window, frame_updated: bool) -> bool {
        let want_windows =
            self.live.is_some() && self.arrangement == ScreenArrangement::SeparateWindows;
        if !want_windows {
            if self.seat_windows.is_empty() {
                return false;
            }
            self.seat_windows.clear();
            return true;
        }
        let mut dirty = false;
        if self.seat_windows.len() != self.seat_count
            && let Some(live) = &self.live
        {
            self.seat_windows.clear();
            for (index, &rotation) in live.rotations.iter().take(self.seat_count).enumerate() {
                let seat = LynxSeat::ALL[index];
                match SeatWindow::open(main, seat, rotation, self.focus) {
                    Ok(win) => self.seat_windows.push(win),
                    Err(error) => {
                        self.seat_windows.clear();
                        self.arrangement = ScreenArrangement::Grid;
                        self.notice = Some(format!(
                            "Could not open separate window for {}: {error}. Showing grid.",
                            lynx_seat_label(seat)
                        ));
                        return true;
                    }
                }
            }
            dirty = true;
        }
        if let Some(live) = &self.live
            && let Some(frame) = &live.picture
            && (frame_updated || dirty)
        {
            let mut failed = None;
            for (seat_win, &rect) in self.seat_windows.iter_mut().zip(&live.layout.seats) {
                if let Err(error) = seat_win.present(frame, rect) {
                    failed = Some(error);
                    break;
                }
            }
            if let Some(error) = failed {
                self.notice = Some(error);
                dirty = true;
            }
        }
        dirty
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        boot_status: &Result<rt::ResolvedLynxBoot, rt::LynxFirmwareError>,
    ) -> DeskAction {
        let mut action = DeskAction::None;
        self.show_header(ui);
        ui.separator();
        if self.running() {
            self.show_live(ui);
        } else {
            action = self.show_setup(ui, boot_status);
        }
        if let Some(notice) = &self.notice {
            ui.add_space(6.0);
            ui.label(notice);
        }
        action
    }

    fn show_header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Atari Lynx ComLynx");
            if self.running() {
                let paused = self
                    .live
                    .as_ref()
                    .is_some_and(|live| live.runtime.status().paused);
                let pause_label = if paused { "Resume" } else { "Pause" };
                if ui.button(pause_label).clicked() {
                    let command = if paused {
                        Command::Resume
                    } else {
                        Command::UserPause
                    };
                    if let Some(live) = &self.live
                        && let Err(error) = live.runtime.send(0, command)
                    {
                        self.notice = Some(error.to_string());
                    }
                }
                if ui.button("End session").clicked() {
                    self.notice = self.stop().err().map(|error| error.to_string());
                }
            } else if ui.button("Back to library").clicked() {
                self.open = false;
            }
        });
    }

    fn show_setup(
        &mut self,
        ui: &mut Ui,
        boot_status: &Result<rt::ResolvedLynxBoot, rt::LynxFirmwareError>,
    ) -> DeskAction {
        let mut action = DeskAction::None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Consoles");
            for count in MIN_SEATS..=MAX_SEATS {
                if ui
                    .selectable_label(self.seat_count == count, count.to_string())
                    .clicked()
                {
                    self.set_seat_count(count);
                }
            }
            if let Some(cart) = self.seats[0].cart.clone()
                && ui.button("Copy Seat A cartridge to all").clicked()
            {
                for seat in &mut self.seats[1..self.seat_count] {
                    seat.cart = Some(cart.clone());
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Screen arrangement");
            for mode in [ScreenArrangement::Grid, ScreenArrangement::SeparateWindows] {
                ui.selectable_value(&mut self.arrangement, mode, mode.label());
            }
            if self.arrangement == ScreenArrangement::SeparateWindows {
                ui.checkbox(
                    &mut self.follow_window_focus,
                    "Audio follows focused window",
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Audio focus (F6 to cycle)");
            for seat in LynxSeat::ALL.into_iter().take(self.seat_count) {
                ui.selectable_value(&mut self.focus, seat, lynx_seat_label(seat));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if let Ok(boot) = boot_status {
                ui.label(format!("Boot ROM: Verified ({})", boot.revision));
            } else {
                ui.label("Boot ROM: Missing (required for stock cartridges; optional for BLL .o)");
                let response = ui.button("Open BIOS settings");
                if response.clicked() {
                    action = DeskAction::OpenBios(response);
                }
            }
        });
        ui.add_space(6.0);
        self.show_seat_cards(ui);
        ui.add_space(8.0);
        let ready = self.seats[..self.seat_count]
            .iter()
            .all(|seat| seat.cart.is_some())
            && self.picker.is_none();
        if ready {
            if ui.button("Start ComLynx session").clicked() {
                action = DeskAction::Start;
            }
        } else {
            ui.label("Choose a cartridge for every active seat to start.");
        }
        action
    }

    fn show_seat_cards(&mut self, ui: &mut Ui) {
        let choosing = self.picker.is_some() || self.request.is_some();
        let cols = usize::try_from(top_session::lynx_link_grid_columns(self.seat_count))
            .unwrap_or(2)
            .max(1);
        let rows = self.seat_count.div_ceil(cols);
        for row in 0..rows {
            let start = row * cols;
            let count_in_row = (self.seat_count - start).min(cols);
            ui.columns(cols, |columns| {
                for (offset, col) in columns.iter_mut().take(count_in_row).enumerate() {
                    let idx = start + offset;
                    let seat = LynxSeat::ALL[idx];
                    col.push_id(idx, |ui| {
                        self.show_one_seat_card(ui, seat, choosing);
                    });
                }
            });
            if row + 1 < rows {
                ui.separator();
            }
        }
    }

    fn show_one_seat_card(&mut self, ui: &mut Ui, seat: LynxSeat, choosing: bool) {
        let setup = &mut self.seats[seat.index()];
        ui.horizontal(|ui| {
            ui.strong(lynx_seat_label(seat));
            if self.focus == seat {
                ui.small("(Audio)");
            }
        });
        let cart_name = setup
            .cart
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| "Choose cartridge…".into(), |name| name.to_string_lossy());
        if choosing {
            ui.label(cart_name);
        } else if ui.button(cart_name).clicked() {
            self.request = Some(PickerTarget::Cart(seat));
        }
        ui.horizontal_wrapped(|ui| {
            ui.small("Controls:");
            if ui.button("<").clicked() {
                setup.controller = setup.controller.prev_choice();
            }
            ui.label(setup.controller.label());
            if ui.button(">").clicked() {
                setup.controller = setup.controller.next_choice();
            }
        });
        ui.small(setup.controller.hint());
        ui.horizontal_wrapped(|ui| {
            ui.small("Model:");
            for model in SeatModelChoice::ALL {
                ui.selectable_value(&mut setup.model, model, model.label());
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.small("Rotate:");
            for rot in SeatRotationChoice::ALL {
                ui.selectable_value(&mut setup.rotation, rot, rot.label());
            }
        });
        ui.horizontal_wrapped(|ui| {
            let boot_label = setup
                .boot_override
                .as_deref()
                .and_then(Path::file_name)
                .map_or_else(|| "Default lynx-boot".into(), |name| name.to_string_lossy());
            ui.small("Boot:");
            if choosing {
                ui.small(boot_label);
            } else {
                if ui.button(boot_label).clicked() {
                    self.request = Some(PickerTarget::Boot(seat));
                }
                if setup.boot_override.is_some() && ui.button("Clear").clicked() {
                    setup.boot_override = None;
                }
            }
        });
    }

    fn show_live(&mut self, ui: &mut Ui) {
        let mut focus_pick = None;
        let mut bindings_dirty = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Arrangement");
            for mode in [ScreenArrangement::Grid, ScreenArrangement::SeparateWindows] {
                ui.selectable_value(&mut self.arrangement, mode, mode.label());
            }
            if self.arrangement == ScreenArrangement::SeparateWindows {
                ui.checkbox(
                    &mut self.follow_window_focus,
                    "Audio follows focused window",
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Audio (F6 / Alt+1–8)");
            for seat in LynxSeat::ALL.into_iter().take(self.seat_count) {
                if ui
                    .selectable_label(self.focus == seat, lynx_seat_label(seat))
                    .clicked()
                {
                    focus_pick = Some(seat);
                }
            }
            if ui.button("Next audio (F6)").clicked() {
                focus_pick = Some(next_audio_focus(
                    self.focus,
                    self.seat_count,
                    FocusShortcut::Next,
                ));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.small("Controllers:");
            for (index, (seat, setup)) in LynxSeat::ALL
                .into_iter()
                .zip(&mut self.seats[..self.seat_count])
                .enumerate()
            {
                ui.push_id(index, |ui| {
                    if ui
                        .button(format!(
                            "{}: {}",
                            lynx_seat_label(seat),
                            setup.controller.label()
                        ))
                        .clicked()
                    {
                        setup.controller = setup.controller.next_choice();
                        bindings_dirty = true;
                    }
                });
            }
        });
        if let Some(seat) = focus_pick {
            self.switch_audio_focus(seat);
        }
        if bindings_dirty {
            self.push_live_bindings();
        }
        ui.separator();
        if self.arrangement == ScreenArrangement::SeparateWindows {
            ui.label(format!(
                "Showing {} consoles in separate windows. Audio focus: {} (press F6 to cycle).",
                self.seat_count,
                lynx_seat_label(self.focus)
            ));
            return;
        }
        if let Some(live) = &self.live
            && let Some(frame) = &live.picture
        {
            if let Some(clicked_seat) = show_grid_screens(ui, frame, &live.layout, self.focus) {
                self.switch_audio_focus(clicked_seat);
            }
        } else {
            ui.label("Starting ComLynx consoles…");
        }
    }
}

enum DeskAction {
    None,
    Start,
    OpenBios(top_ui::Response),
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn layout_lynx_link(&mut self, input: UiInput, events: Vec<UiEvent>) -> UiFrame {
        if self.lynx_link.running() {
            for event in &events {
                if let Some(shortcut) = audio_focus_shortcut(event, self.lynx_link.seat_count()) {
                    self.lynx_link.apply_focus_shortcut(shortcut);
                }
            }
        }
        let bios_dir = self.folders.path(DataFolder::Bios, &self.config.settings);
        let explicit_bios = crate::bios::path(&self.config.settings, Slot::LynxBoot.key());
        let boot_status = rt::resolve_firmware(explicit_bios, &bios_dir);
        let mut start = false;
        let frame = self.bridge.run(input, events, |ui| {
            match self.lynx_link.show(ui, &boot_status) {
                DeskAction::None => {}
                DeskAction::Start => start = true,
                DeskAction::OpenBios(response) => {
                    self.lynx_link.open = false;
                    self.settings_window
                        .open_bios_for(&response, top_ui::game_list::System::Lynx);
                    ui.ctx().request_repaint();
                }
            }
        });
        if start && let Err(error) = self.start_lynx_link() {
            self.lynx_link.notice = Some(error.to_string());
        }
        frame
    }

    fn prepare_seat_launch(
        &self,
        seat: LynxSeat,
        bios_dir: &Path,
        explicit_bios: Option<&Path>,
    ) -> io::Result<(LynxLinkSeatLaunch, Rotation)> {
        let label = lynx_seat_label(seat);
        let setup = &self.lynx_link.seats[seat.index()];
        let path = setup
            .cart
            .as_deref()
            .ok_or_else(|| io::Error::other(format!("{label} needs a cartridge.")))?;
        let (image, _) = crate::launch::read(&Source::file(path))
            .map_err(|error| io::Error::other(format!("{label}: {error}")))?;
        let key = crate::game_key(&image);
        let image_sha256: [u8; 32] = Sha256::digest(&image).into();
        let geometry = crate::launch::lynx::saved_geometry(&self.config.settings, &key);
        let resolved = cart::resolve(
            &image,
            ResolveOptions {
                geometry,
                ..ResolveOptions::default()
            },
        )
        .map_err(|error| io::Error::other(format!("{label}: {error}")))?;

        let bll_direct_load = rt::bll_direct_load_enabled(crate::launch::lynx::option(
            &self.config.settings,
            &key,
            LYNX_BLL_DIRECT_LOAD_KEY,
        ));
        let bll_active = matches!(resolved.boot_mode(), BootMode::BllDirectLoad { .. });
        if bll_active && !bll_direct_load {
            return Err(io::Error::other(format!(
                "{label}: BLL direct load (HACK-0029) is disabled in Settings → Atari Lynx."
            )));
        }
        let boot_bytes = if bll_active {
            None
        } else {
            let explicit = setup.boot_override.as_deref().or(explicit_bios);
            let boot = rt::resolve_firmware(explicit, bios_dir)
                .map_err(|error| io::Error::other(format!("{label}: {error}")))?;
            Some(boot.bytes)
        };

        let model_choice = setup.model.option_value().or_else(|| {
            crate::launch::lynx::option(&self.config.settings, &key, rt::LYNX_MODEL_KEY)
        });
        let model: LynxModel = rt::resolve_model(&resolved, model_choice);
        let mut presentation = rt::resolve_presentation(&resolved, |name| {
            crate::launch::lynx::option(&self.config.settings, &key, name)
        });
        presentation.rotation = setup.rotation.resolve(presentation.rotation);
        let rotation = presentation.rotation;

        Ok((
            LynxLinkSeatLaunch {
                image,
                image_sha256,
                params: LynxLaunchParams {
                    model,
                    bll_direct_load,
                    boot_bytes,
                    geometry,
                    presentation,
                },
            },
            rotation,
        ))
    }

    fn start_lynx_link(&mut self) -> io::Result<()> {
        let count = self.lynx_link.seat_count;
        let bios_dir = self.folders.path(DataFolder::Bios, &self.config.settings);
        let explicit_bios = crate::bios::path(&self.config.settings, Slot::LynxBoot.key());
        let saves_dir = self.folders.path(DataFolder::Saves, &self.config.settings);
        fs::create_dir_all(&saves_dir)?;

        let mut launches = Vec::with_capacity(count);
        let mut rotations = Vec::with_capacity(count);
        for seat in LynxSeat::ALL.into_iter().take(count) {
            let (launch, rotation) = self.prepare_seat_launch(seat, &bios_dir, explicit_bios)?;
            launches.push(launch);
            rotations.push(rotation);
        }

        let session = rt::boot_link_session(
            &launches,
            self.lynx_link.anchor,
            self.lynx_link.focus,
            &saves_dir,
        )?;
        let layout = lynx_link_grid_layout(&rotations);
        let seats_u8 = u8::try_from(count).unwrap_or(2);
        let bindings = self.lynx_link.seat_bindings();

        self.soundtrack.yield_audio();
        let mut options = RuntimeOptions {
            input: Some(
                Input::for_layout(self.input.clone(), Vec::new(), Layout::Lynx)
                    .with_seat_bindings(seats_u8, bindings),
            ),
            audio: self.audio_config,
            frame_wake: self.frame_wake.clone(),
            ..RuntimeOptions::default()
        };
        let audio = match self
            .audio
            .ensure_output()
            .and_then(top_platform_sdl::SdlAudioOutput::stream)
        {
            Ok((owner, device)) => {
                options.audio_device = Box::new(device);
                self.lynx_link.notice = None;
                Some(owner)
            }
            Err(error) => {
                self.lynx_link.notice = Some(format!("Audio device unavailable. {error}"));
                None
            }
        };
        let (runtime, frames) =
            Runtime::spawn_lynx_link(MonotonicClock::default(), session, &saves_dir, options)?;
        runtime.send(0, Command::Resume)?;
        self.lynx_link.live = Some(Live {
            runtime,
            frames,
            picture: None,
            rotations,
            layout,
            _audio: audio,
        });
        Ok(())
    }
}

#[allow(clippy::cast_precision_loss)]
fn show_grid_screens(
    ui: &mut Ui,
    frame: &top_gfx::OwnedFrame,
    layout: &LynxLinkGridLayout,
    focus: LynxSeat,
) -> Option<LynxSeat> {
    let cols = usize::try_from(layout.columns).unwrap_or(1).max(1);
    let rows = usize::try_from(layout.rows).unwrap_or(1).max(1);
    let avail_w = (ui.available_width() - 12.0 * (cols.saturating_sub(1) as f32)).max(1.0);
    let avail_h = (ui.available_height() - 36.0 * (rows as f32)).max(1.0);
    let cell_w = avail_w / (cols as f32);
    let cell_h = avail_h / (rows as f32);
    let mut clicked_audio = None;

    for row in 0..rows {
        let start = row * cols;
        let in_row = layout.seats.len().saturating_sub(start).min(cols);
        ui.columns(cols, |columns| {
            for (col, &rect) in columns.iter_mut().zip(&layout.seats[start..start + in_row]) {
                col.push_id(rect.seat.index(), |ui| {
                    ui.horizontal(|ui| {
                        let focused = rect.seat == focus;
                        let title = if focused {
                            format!("{} · Audio", lynx_seat_label(rect.seat))
                        } else {
                            lynx_seat_label(rect.seat).into()
                        };
                        if ui.selectable_label(focused, title).clicked() {
                            clicked_audio = Some(rect.seat);
                        }
                    });
                    if let Some(image) = extract_seat_rgb(frame.as_frame(), rect) {
                        let name = format!("lynx-link-seat-{}", rect.seat.index());
                        let texture = ui.ctx().load_texture(
                            name,
                            image,
                            ImageVariant::PixelArt.texture_options(true),
                        );
                        let size = texture.size_vec2();
                        let scale = (cell_w / size.x).min(cell_h / size.y).clamp(0.5, 4.0);
                        ui.image((texture.id(), size * scale));
                    }
                });
            }
        });
    }
    clicked_audio
}
