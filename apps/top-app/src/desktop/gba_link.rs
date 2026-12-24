// SPDX-License-Identifier: MPL-2.0
//! Desktop desk for two to four linked Game Boy Advances (ADR-0034 D14).
//!
//! The player picks a cartridge (or an empty slot, which waits for a
//! Single-Pak download) and a controller for each console, sees all of them in
//! one window or in a window each, and chooses which one has the focus, live,
//! with `F6`, `Shift+F6` or `Alt+1` to `Alt+4`. A click on a screen's title
//! does the same. The focused console is heard and, unless the player turns
//! that off, takes console 1's controls (console 1 takes its controls in
//! exchange), so one player can drive every console.

use std::{
    fs, io,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};

use top_content::{Source, gba::ImageKind};
use top_gfx::{FrameRef, PixelFormat, Ratio};
use top_host_api::{HostEvent, HostEventKind, clock::HostInstant};
use top_i18n::t;
use top_platform_sdl::{RenderEvent, SdlAudio, Window};
use top_runtime::{
    Command, Event, FrameReceiver, MonotonicClock, Runtime, RuntimeOptions,
    input::{Button, Control, Input, InputProvider, Layout, SeatBinding},
    launch::gba::{
        GBA_LINK_AUDIO_FOCUS_KEY, GBA_LINK_SEATS, GbaLinkSeatLaunch, gba_link_seat_rect,
    },
};
use top_ui::{
    ColorImage, Key, Ui, UiEvent, UiFrame, UiInput, game_list::ImageVariant, settings::DataFolder,
};

use super::{Desktop, FileChoice, seat_window::SeatWindow};

const MIN_SEATS: usize = *GBA_LINK_SEATS.start();
const MAX_SEATS: usize = *GBA_LINK_SEATS.end();
/// One console's window at twice the LCD size.
const SEAT_WINDOW_SIZE: [u32; 2] = [480, 320];

const BUTTONS: [Button; 10] = [
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::B,
    Button::A,
    Button::L,
    Button::R,
    Button::Select,
    Button::Start,
];

/// Three keyboard profiles that share no key, in [`BUTTONS`] order.
const KEYBOARDS: [[u16; 10]; 3] = [
    // Arrows, Z X (B A), A S (L R), Backspace, Enter.
    [0x52, 0x51, 0x50, 0x4f, 0x1d, 0x1b, 0x04, 0x16, 0x2a, 0x28],
    // I K J L, N M, U O, H, P.
    [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x18, 0x12, 0x0b, 0x13],
    // Keypad 8 2 4 6, 0 and ., 7 9, +, Enter.
    [0x60, 0x5a, 0x5c, 0x5e, 0x62, 0x63, 0x5f, 0x61, 0x57, 0x58],
];

/// What drives one console: a gamepad, a keyboard profile, both or neither.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Controller {
    pad: Option<u8>,
    keyboard: Option<u8>,
}

impl Controller {
    const fn new(pad: Option<u8>, keyboard: Option<u8>) -> Self {
        Self { pad, keyboard }
    }

    const CHOICES: [Self; 10] = [
        Self::new(Some(0), Some(0)),
        Self::new(Some(1), Some(1)),
        Self::new(None, Some(0)),
        Self::new(None, Some(1)),
        Self::new(None, Some(2)),
        Self::new(Some(0), None),
        Self::new(Some(1), None),
        Self::new(Some(2), None),
        Self::new(Some(3), None),
        Self::new(None, None),
    ];

    const DEFAULTS: [Self; MAX_SEATS] = [
        Self::new(Some(0), Some(0)),
        Self::new(Some(1), Some(1)),
        Self::new(Some(2), None),
        Self::new(Some(3), None),
    ];

    fn step(self, forward: bool) -> Self {
        let count = Self::CHOICES.len();
        let index = Self::CHOICES
            .iter()
            .position(|&choice| choice == self)
            .unwrap_or(0);
        Self::CHOICES[(index + if forward { 1 } else { count - 1 }) % count]
    }

    fn label(self) -> String {
        match (self.pad, self.keyboard) {
            (Some(pad), Some(keyboard)) => {
                t!("gba-link-pad-keys", pad = pad + 1, keyboard = keyboard + 1)
            }
            (Some(pad), None) => t!("gba-link-pad", number = pad + 1),
            (None, Some(keyboard)) => t!("gba-link-keys", number = keyboard + 1),
            (None, None) => t!("gba-link-unassigned"),
        }
    }

    fn hint(self) -> Option<String> {
        match self.keyboard {
            Some(0) => Some(t!("gba-link-keys-hint-first")),
            Some(1) => Some(t!("gba-link-keys-hint-second")),
            Some(_) => Some(t!("gba-link-keys-hint-third")),
            None => None,
        }
    }
}

/// The host bindings of the mounted consoles.
fn seat_bindings(controllers: &[Controller]) -> Vec<SeatBinding> {
    let mut bindings = Vec::new();
    for (seat, controller) in (0u8..).zip(controllers) {
        if let Some(pad) = controller.pad {
            bindings.extend(
                BUTTONS.map(|button| SeatBinding::new(Control::Gamepad(pad, button), seat, button)),
            );
        }
        if let Some(keys) = controller
            .keyboard
            .and_then(|keyboard| KEYBOARDS.get(usize::from(keyboard)))
        {
            bindings.extend(
                BUTTONS
                    .into_iter()
                    .zip(keys)
                    .map(|(button, &key)| SeatBinding::new(Control::Key(key), seat, button)),
            );
        }
    }
    bindings
}

/// The console an audio shortcut selects: `F6` the next, `Shift+F6` the one
/// before, `Alt+1` to `Alt+4` that console if it is mounted.
fn focus_shortcut(event: &UiEvent, focus: usize, count: usize) -> Option<usize> {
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
    if modifiers.ctrl || modifiers.command {
        return None;
    }
    if *key == Key::F6 && !modifiers.alt {
        let step = if modifiers.shift { count - 1 } else { 1 };
        return Some((focus + step) % count);
    }
    if !modifiers.alt || modifiers.shift {
        return None;
    }
    let seat = match key {
        Key::Num1 => 0,
        Key::Num2 => 1,
        Key::Num3 => 2,
        Key::Num4 => 3,
        _ => return None,
    };
    (seat < count).then_some(seat)
}

/// Borrow one console's rectangle of the composed picture.
fn crop(frame: FrameRef<'_>, [x, y, width, height]: [u32; 4]) -> Option<FrameRef<'_>> {
    if frame.format != PixelFormat::Rgb1555
        || width == 0
        || height == 0
        || x.checked_add(width)? > frame.width
        || y.checked_add(height)? > frame.height
    {
        return None;
    }
    let pitch = frame.pitch as usize;
    let start = y as usize * pitch + x as usize * 2;
    let length = (height as usize - 1) * pitch + width as usize * 2;
    Some(FrameRef {
        pixels: frame.pixels.get(start..start + length)?,
        width,
        height,
        pitch: frame.pitch,
        format: frame.format,
        aspect: Ratio {
            numerator: u64::from(width),
            denominator: std::num::NonZeroU64::new(u64::from(height))?,
        },
        field: None,
    })
}

/// One console's picture as an egui image.
fn seat_image(frame: FrameRef<'_>) -> Option<ColorImage> {
    let width = frame.width as usize;
    let height = frame.height as usize;
    let mut rgb = Vec::with_capacity(width * height * 3);
    for line in 0..height {
        let start = line * frame.pitch as usize;
        let row = frame.pixels.get(start..start + width * 2)?;
        for &pixel in row.as_chunks::<2>().0 {
            let value = u16::from_ne_bytes(pixel);
            rgb.extend([10, 5, 0].map(|shift| {
                let five = (value >> shift).to_le_bytes()[0] & 0x1f;
                five << 3 | five >> 2
            }));
        }
    }
    Some(ColorImage::from_rgb([width, height], &rgb))
}

fn window_title(seat: usize, focus: usize) -> String {
    let number = seat + 1;
    if seat == focus {
        t!("gba-link-window-title-focus", number = number)
    } else {
        t!("gba-link-window-title", number = number)
    }
}

#[derive(Clone, Debug)]
struct Seat {
    cart: Option<PathBuf>,
    controller: Controller,
}

struct Live {
    runtime: Runtime,
    frames: FrameReceiver,
    saves: Receiver<io::Error>,
    picture: Option<top_gfx::OwnedFrame>,
    _audio: Option<SdlAudio>,
}

/// The desk for linked Game Boy Advances.
#[allow(clippy::struct_excessive_bools)] // Independent toggles of the desk.
pub(super) struct LinkDesk {
    pub(super) open: bool,
    count: usize,
    seats: [Seat; MAX_SEATS],
    separate_windows: bool,
    follow_window_focus: bool,
    focus: usize,
    /// Console 1's controls drive the focused console.
    controls_follow: bool,
    request: Option<usize>,
    picker: Option<(usize, Receiver<FileChoice>)>,
    live: Option<Live>,
    /// One window per console, in seat order.
    windows: Vec<SeatWindow>,
    notice: Option<String>,
}

impl Default for LinkDesk {
    fn default() -> Self {
        Self {
            open: false,
            count: MIN_SEATS,
            seats: Controller::DEFAULTS.map(|controller| Seat {
                cart: None,
                controller,
            }),
            separate_windows: false,
            follow_window_focus: false,
            focus: 0,
            controls_follow: true,
            request: None,
            picker: None,
            live: None,
            windows: Vec::new(),
            notice: None,
        }
    }
}

impl LinkDesk {
    pub(super) fn running(&self) -> bool {
        self.live.is_some()
    }

    pub(super) fn window_ids(&self) -> Vec<u32> {
        self.windows.iter().map(SeatWindow::id).collect()
    }

    pub(super) fn stop(&mut self) -> io::Result<()> {
        self.windows.clear();
        self.live
            .take()
            .map_or(Ok(()), |live| super::leaving::stop(live.runtime))
    }

    fn set_count(&mut self, count: usize) {
        self.count = count.clamp(MIN_SEATS, MAX_SEATS);
        self.focus = self.focus.min(self.count - 1);
    }

    fn bindings(&self) -> Vec<SeatBinding> {
        let mut controllers: Vec<_> = self.seats[..self.count]
            .iter()
            .map(|seat| seat.controller)
            .collect();
        if self.controls_follow {
            controllers.swap(0, self.focus);
        }
        seat_bindings(&controllers)
    }

    /// Hand the running session the current controls.
    fn rebind(&mut self) {
        let Some(live) = &self.live else { return };
        let command = Command::SetSeatBindings {
            seats: u8::try_from(self.count).unwrap_or(u8::MAX),
            bindings: self.bindings(),
        };
        if let Err(error) = live.runtime.send(0, command) {
            self.notice = Some(error.to_string());
        }
    }

    fn set_focus(&mut self, seat: usize) -> bool {
        if seat >= self.count || seat == self.focus {
            return false;
        }
        if let Some(live) = &self.live
            && let Err(error) = live.runtime.send(0, focus_command(seat))
        {
            self.notice = Some(error.to_string());
            return false;
        }
        self.focus = seat;
        self.rebind();
        for (index, window) in self.windows.iter().enumerate() {
            window.set_title(&window_title(index, seat));
        }
        true
    }

    /// Serve the file picker, the session and the per-console windows.
    /// Returns whether the desk must be drawn again.
    pub(super) fn pump(
        &mut self,
        window: &Window,
        closed_windows: &[u32],
        aux_render: &[(u32, RenderEvent)],
        focused_window: Option<u32>,
    ) -> bool {
        let mut dirty = self.pump_picker(window);
        if self
            .windows
            .iter()
            .any(|window| closed_windows.contains(&window.id()))
        {
            self.windows.clear();
            self.separate_windows = false;
            self.notice = Some(t!("gba-link-window-closed"));
            dirty = true;
        }
        if self.follow_window_focus
            && let Some(id) = focused_window
            && let Some(seat) = self.windows.iter().position(|window| window.id() == id)
        {
            dirty |= self.set_focus(seat);
        }
        for &(id, event) in aux_render {
            if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                if let Err(error) = window.recover(event) {
                    self.notice = Some(t!("gba-link-window-failed", reason = error));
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
                    Event::Stopped(_) => self.notice = Some(t!("gba-link-stopped")),
                    Event::Command {
                        result: Err(error), ..
                    } => {
                        self.notice = Some(t!("gba-link-refused", reason = format!("{error:?}")));
                    }
                    _ => continue,
                }
                dirty = true;
            }
            while let Ok(error) = live.saves.try_recv() {
                self.notice = Some(error.to_string());
                dirty = true;
            }
        }
        dirty | self.sync_windows(window, frame_updated)
    }

    fn pump_picker(&mut self, window: &Window) -> bool {
        let mut dirty = false;
        if let Some(seat) = self.request.take() {
            let (send, receive) = mpsc::channel();
            match top_platform_sdl::choose_rom(window, move |choice| {
                let _ = send.send(choice);
            }) {
                Ok(()) => self.picker = Some((seat, receive)),
                Err(error) => self.notice = Some(error.to_string()),
            }
            dirty = true;
        }
        if let Some((seat, receive)) = &self.picker
            && let Ok(choice) = receive.try_recv()
        {
            match choice {
                Ok(Some(path)) => self.seats[*seat].cart = Some(path),
                Ok(None) => {}
                Err(error) => self.notice = Some(error.to_string()),
            }
            self.picker = None;
            dirty = true;
        }
        dirty
    }

    fn sync_windows(&mut self, main: &Window, frame_updated: bool) -> bool {
        if self.live.is_none() || !self.separate_windows {
            let had = !self.windows.is_empty();
            self.windows.clear();
            return had;
        }
        let mut opened = false;
        if self.windows.len() != self.count {
            self.windows.clear();
            for seat in 0..self.count {
                let title = window_title(seat, self.focus);
                match SeatWindow::open(main, &title, SEAT_WINDOW_SIZE) {
                    Ok(window) => self.windows.push(window),
                    Err(error) => {
                        self.windows.clear();
                        self.separate_windows = false;
                        self.notice =
                            Some(t!("gba-link-window-failed", reason = error.to_string()));
                        return true;
                    }
                }
            }
            opened = true;
        }
        if (frame_updated || opened)
            && let Some(live) = &self.live
            && let Some(frame) = &live.picture
        {
            for (seat, window) in self.windows.iter_mut().enumerate() {
                let Some(picture) = crop(frame.as_frame(), gba_link_seat_rect(seat)) else {
                    continue;
                };
                if let Err(error) = window.present(picture) {
                    self.notice = Some(t!("gba-link-window-failed", reason = error));
                    return true;
                }
            }
        }
        opened
    }

    /// Draw the desk. Returns whether the player asked to start.
    fn show(&mut self, ui: &mut Ui) -> bool {
        ui.horizontal_wrapped(|ui| {
            ui.heading(t!("gba-link-title"));
            if let Some(live) = &self.live {
                let paused = live.runtime.status().paused;
                let label = if paused {
                    t!("gba-link-resume")
                } else {
                    t!("gba-link-pause")
                };
                if ui.button(label).clicked() {
                    let command = if paused {
                        Command::Resume
                    } else {
                        Command::UserPause
                    };
                    if let Err(error) = live.runtime.send(0, command) {
                        self.notice = Some(error.to_string());
                    }
                }
                if ui.button(t!("gba-link-end")).clicked() {
                    self.notice = self.stop().err().map(|error| error.to_string());
                }
            } else if ui.button(t!("gba-link-back")).clicked() {
                self.open = false;
            }
        });
        ui.separator();
        let start = if self.running() {
            self.show_live(ui);
            false
        } else {
            self.show_setup(ui)
        };
        if let Some(notice) = &self.notice {
            ui.add_space(6.0);
            ui.label(notice);
        }
        start
    }

    /// The window layout and audio choices, in the setup and while running.
    fn show_choices(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("gba-link-screens"));
            ui.selectable_value(&mut self.separate_windows, false, t!("gba-link-one-window"));
            ui.selectable_value(&mut self.separate_windows, true, t!("gba-link-windows"));
            if self.separate_windows {
                ui.checkbox(&mut self.follow_window_focus, t!("gba-link-follow-focus"));
            }
        });
        let mut focus = self.focus;
        let mut rebound = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("gba-link-focus"));
            for seat in 0..self.count {
                let label = t!("gba-link-console", number = seat + 1);
                ui.selectable_value(&mut focus, seat, label);
            }
            rebound = ui
                .checkbox(&mut self.controls_follow, t!("gba-link-follow-controls"))
                .changed();
        });
        self.set_focus(focus);
        if rebound {
            self.rebind();
        }
    }

    fn show_setup(&mut self, ui: &mut Ui) -> bool {
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("gba-link-consoles"));
            for count in GBA_LINK_SEATS {
                if ui
                    .selectable_label(self.count == count, count.to_string())
                    .clicked()
                {
                    self.set_count(count);
                }
            }
            if let Some(cart) = self.seats[0].cart.clone()
                && ui.button(t!("gba-link-copy-cartridge")).clicked()
            {
                for seat in &mut self.seats[1..self.count] {
                    seat.cart = Some(cart.clone());
                }
            }
        });
        self.show_choices(ui);
        ui.label(t!("gba-link-download-hint"));
        ui.add_space(6.0);
        let choosing = self.picker.is_some() || self.request.is_some();
        for seats in (0..self.count).collect::<Vec<_>>().chunks(2) {
            ui.columns(2, |columns| {
                for (column, &seat) in columns.iter_mut().zip(seats) {
                    column.push_id(seat, |ui| self.show_seat(ui, seat, choosing));
                }
            });
            ui.separator();
        }
        let ready = self.seats[..self.count]
            .iter()
            .any(|seat| seat.cart.is_some());
        if !ready {
            ui.label(t!("gba-link-need-cartridge"));
            return false;
        }
        !choosing && ui.button(t!("gba-link-start")).clicked()
    }

    fn show_seat(&mut self, ui: &mut Ui, seat: usize, choosing: bool) {
        ui.strong(t!("gba-link-console", number = seat + 1));
        let setup = &mut self.seats[seat];
        let cartridge = setup
            .cart
            .as_deref()
            .and_then(std::path::Path::file_name)
            .map_or_else(
                || t!("gba-link-choose-cartridge"),
                |name| name.to_string_lossy().into_owned(),
            );
        ui.horizontal_wrapped(|ui| {
            if choosing {
                ui.label(cartridge);
            } else if ui.button(cartridge).clicked() {
                self.request = Some(seat);
            }
            if setup.cart.is_some() && ui.button(t!("gba-link-remove-cartridge")).clicked() {
                setup.cart = None;
            }
        });
        if setup.cart.is_none() {
            ui.small(t!("gba-link-empty-slot"));
        }
        show_controller(ui, &mut setup.controller);
    }

    fn show_live(&mut self, ui: &mut Ui) {
        self.show_choices(ui);
        let mut rebound = false;
        ui.horizontal_wrapped(|ui| {
            for (seat, setup) in self.seats[..self.count].iter_mut().enumerate() {
                ui.push_id(seat, |ui| {
                    ui.small(t!("gba-link-console", number = seat + 1));
                    rebound |= show_controller(ui, &mut setup.controller);
                });
            }
        });
        if rebound {
            self.rebind();
        }
        ui.separator();
        if self.separate_windows {
            ui.label(t!("gba-link-windows-live"));
            return;
        }
        let Some(frame) = self.live.as_ref().and_then(|live| live.picture.as_ref()) else {
            ui.label(t!("gba-link-starting"));
            return;
        };
        if let Some(seat) = show_screens(ui, frame, self.count, self.focus) {
            self.set_focus(seat);
        }
    }
}

fn focus_command(seat: usize) -> Command {
    Command::Input(HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: GBA_LINK_AUDIO_FOCUS_KEY.into(),
            value: seat.to_string(),
        },
    })
}

/// The controller selector of one console. Returns whether it changed.
fn show_controller(ui: &mut Ui, controller: &mut Controller) -> bool {
    let before = *controller;
    ui.horizontal_wrapped(|ui| {
        ui.small(t!("gba-link-controls"));
        if ui.button("<").clicked() {
            *controller = controller.step(false);
        }
        ui.label(controller.label());
        if ui.button(">").clicked() {
            *controller = controller.step(true);
        }
    });
    if let Some(hint) = controller.hint() {
        ui.small(hint);
    }
    *controller != before
}

/// Every console in one window, two to a row. Returns a clicked console.
#[allow(clippy::cast_precision_loss)]
fn show_screens(
    ui: &mut Ui,
    frame: &top_gfx::OwnedFrame,
    count: usize,
    focus: usize,
) -> Option<usize> {
    let rows = count.div_ceil(2) as f32;
    let cell_width = (ui.available_width() / 2.0 - 8.0).max(240.0);
    let cell_height = ((ui.available_height() / rows) - 36.0).max(160.0);
    let mut clicked = None;
    for seats in (0..count).collect::<Vec<_>>().chunks(2) {
        ui.columns(2, |columns| {
            for (column, &seat) in columns.iter_mut().zip(seats) {
                column.push_id(seat, |ui| {
                    let number = seat + 1;
                    let title = if seat == focus {
                        t!("gba-link-console-focus", number = number)
                    } else {
                        t!("gba-link-console", number = number)
                    };
                    if ui.selectable_label(seat == focus, title).clicked() {
                        clicked = Some(seat);
                    }
                    if let Some(image) =
                        crop(frame.as_frame(), gba_link_seat_rect(seat)).and_then(seat_image)
                    {
                        let texture = ui.ctx().load_texture(
                            format!("gba-link-seat-{seat}"),
                            image,
                            ImageVariant::PixelArt.texture_options(true),
                        );
                        let size = texture.size_vec2();
                        let scale = (cell_width / size.x)
                            .min(cell_height / size.y)
                            .clamp(1.0, 4.0);
                        ui.image((texture.id(), size * scale));
                    }
                });
            }
        });
    }
    clicked
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn layout_gba_link(&mut self, input: UiInput, events: Vec<UiEvent>) -> UiFrame {
        if self.gba_link.running() {
            for event in &events {
                if let Some(seat) = focus_shortcut(event, self.gba_link.focus, self.gba_link.count)
                {
                    self.gba_link.set_focus(seat);
                }
            }
        }
        let mut start = false;
        let frame = self
            .bridge
            .run(input, events, |ui| start = self.gba_link.show(ui) || start);
        if start && let Err(error) = self.start_gba_link() {
            self.gba_link.notice = Some(error.to_string());
        }
        frame
    }

    fn gba_link_seat(
        &self,
        seat: usize,
        bios_dir: &std::path::Path,
        now: HostInstant,
    ) -> io::Result<GbaLinkSeatLaunch> {
        let config = &self.config.settings;
        let Some(path) = &self.gba_link.seats[seat].cart else {
            let params = crate::launch::gba::link_params(config, None, bios_dir, now)?;
            return Ok(GbaLinkSeatLaunch { params, rom: None });
        };
        let (image, source) = crate::launch::read(&Source::file(path))?;
        if ImageKind::of(source.game_path()) == ImageKind::Multiboot {
            return Err(io::Error::other(t!("gba-link-multiboot")));
        }
        let key = crate::game_key(&image);
        let params = crate::launch::gba::link_params(config, Some(&key), bios_dir, now)?;
        Ok(GbaLinkSeatLaunch {
            params,
            rom: Some(image),
        })
    }

    fn start_gba_link(&mut self) -> io::Result<()> {
        let count = self.gba_link.count;
        let bios_dir = self.folders.path(DataFolder::Bios, &self.config.settings);
        let saves_dir = self.folders.path(DataFolder::Saves, &self.config.settings);
        fs::create_dir_all(&saves_dir)?;
        let now = top_platform_sdl::local_clock()?.instant();
        let launches = (0..count)
            .map(|seat| {
                self.gba_link_seat(seat, &bios_dir, now).map_err(|error| {
                    let console = t!("gba-link-console", number = seat + 1);
                    io::Error::new(error.kind(), format!("{console}: {error}"))
                })
            })
            .collect::<io::Result<Vec<_>>>()?;

        self.soundtrack.yield_audio();
        let mut options = RuntimeOptions {
            input: Some(
                Input::for_layout(self.input.clone(), Vec::new(), Layout::GameBoyAdvance)
                    .with_seat_bindings(
                        u8::try_from(count).unwrap_or(u8::MAX),
                        self.gba_link.bindings(),
                    ),
            ),
            audio: self.audio_config,
            frame_wake: self.frame_wake.clone(),
            ..RuntimeOptions::default()
        };
        self.gba_link.notice = None;
        let audio = match self
            .audio
            .ensure_output()
            .and_then(top_platform_sdl::SdlAudioOutput::stream)
        {
            Ok((owner, device)) => {
                options.audio_device = Box::new(device);
                Some(owner)
            }
            Err(error) => {
                self.gba_link.notice = Some(t!("gba-link-no-audio", reason = error.to_string()));
                None
            }
        };
        let (runtime, frames, saves) =
            Runtime::spawn_gba_link(MonotonicClock::default(), launches, &saves_dir, options)?;
        if self.gba_link.focus != 0 {
            runtime.send(0, focus_command(self.gba_link.focus))?;
        }
        runtime.send(0, Command::Resume)?;
        self.gba_link.live = Some(Live {
            runtime,
            frames,
            saves,
            picture: None,
            _audio: audio,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mounted_console_gets_its_own_controls() {
        let bindings = seat_bindings(&Controller::DEFAULTS[..2]);
        // A pad and a keyboard profile each, ten buttons apiece.
        assert_eq!(bindings.len(), 40);
        let mut keys: Vec<u16> = KEYBOARDS.concat();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 30);
        assert!(seat_bindings(&[Controller::new(None, None)]).is_empty());
    }

    #[test]
    fn console_one_controls_follow_the_focus() {
        let mut desk = LinkDesk::default();
        let drives = |desk: &LinkDesk, pad| {
            desk.bindings()
                .into_iter()
                .filter(|binding| {
                    *binding == SeatBinding::new(Control::Gamepad(0, Button::A), pad, Button::A)
                })
                .count()
        };
        assert_eq!(drives(&desk, 0), 1);
        assert!(desk.set_focus(1));
        assert_eq!((drives(&desk, 0), drives(&desk, 1)), (0, 1));
        desk.controls_follow = false;
        assert_eq!((drives(&desk, 0), drives(&desk, 1)), (1, 0));
    }

    #[test]
    fn controller_steps_wrap_both_ways() {
        let first = Controller::CHOICES[0];
        assert_eq!(first.step(false), Controller::new(None, None));
        assert_eq!(first.step(false).step(true), first);
    }

    #[test]
    fn a_crop_stays_inside_the_composed_picture() {
        let pixels = vec![0; 480 * 160 * 2];
        let frame = FrameRef {
            pixels: &pixels,
            width: 480,
            height: 160,
            pitch: 960,
            format: PixelFormat::Rgb1555,
            aspect: Ratio {
                numerator: 3,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        };
        let second = crop(frame, gba_link_seat_rect(1)).unwrap();
        assert_eq!((second.width, second.height, second.pitch), (240, 160, 960));
        assert!(crop(frame, gba_link_seat_rect(2)).is_none());
    }

    #[test]
    fn shrinking_the_link_keeps_the_sound_on_a_mounted_console() {
        let mut desk = LinkDesk::default();
        desk.set_count(4);
        assert!(desk.set_focus(3));
        desk.set_count(2);
        assert_eq!(desk.focus, 1);
        assert!(!desk.set_focus(2));
    }
}
