// SPDX-License-Identifier: MPL-2.0
#![allow(unsafe_code)]
use std::{
    collections::HashSet,
    ffi::{CStr, CString},
    io,
    path::PathBuf,
};
use top_runtime::input::InputProvider as _;

use sdl3::{
    EventPump, GamepadSubsystem, Sdl, VideoSubsystem,
    event::{Event, WindowEvent},
    gamepad::GamepadType,
    joystick::JoystickId,
    keyboard::{Keycode, Mod, Scancode},
    mouse::{MouseButton, MouseUtil},
    video::Window,
};
use sdl3_sys::everything::{
    SDL_EVENT_RENDER_DEVICE_LOST, SDL_EVENT_RENDER_DEVICE_RESET, SDL_EVENT_RENDER_TARGETS_RESET,
    SDL_Event, SDL_EventType, SDL_GetClipboardText, SDL_GetKeyFromScancode,
    SDL_GetPrimarySelectionText, SDL_Keymod, SDL_PollEvent, SDL_Scancode, SDL_SetClipboardText,
    SDL_WaitEventTimeout, SDL_free, SDLK_EXTENDED_MASK, SDLK_SCANCODE_MASK,
};
use top_activity::activity;
use top_runtime::{
    Event as RuntimeEvent, MonotonicClock, Runtime, gba_sensors::HostMotion, input::Control,
};
use top_ui::{
    CursorIcon, Key, MediaKey, Modifiers, PadDeviceId, PadGlyphSet, PointerButton, ScrollUnit,
    UiBridge, UiEvent, UiFrame,
};

use crate::{
    AccessibilityAdapter, SdlInput, WindowBounds,
    controls::{CaptureKey, Controls},
    ime::Ime,
    pad_router::{CursorVisibility, PadRouter, RouterOutput, axis_value, glyphs_for},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderEvent {
    TargetsReset,
    DeviceReset,
    DeviceLost,
}

/// Input and notifications for one main-loop iteration.
#[derive(Default)]
pub struct PumpEvents {
    pub ui: Vec<UiEvent>,
    pub runtime: Vec<RuntimeEvent>,
    pub render: Vec<RenderEvent>,
    pub dropped_files: Vec<PathBuf>,
    /// Keys and controller buttons pressed in this pump, in order, whether
    /// or not the UI captured the keyboard. Repeats are left out. A binding
    /// page captures from here: SDL's key codes are USB HID usages.
    pub pressed: Vec<Control>,
    /// Typing mode was left by Escape / Ctrl+Alt+Escape or focus loss.
    pub typing_exited: bool,
    /// SDL ids of playback devices removed in this pump: a physical device,
    /// or a logical device opened on one that went away.
    pub audio_removed: Vec<u32>,
    pub mouse_captured: bool,
    pub quit: bool,
    /// Secondary display windows (for example `ComLynx` per-seat windows) whose
    /// close button was clicked in this pump.
    pub closed_windows: Vec<u32>,
    /// Secondary display window that gained input focus in this pump.
    pub focused_window: Option<u32>,
    /// Render invalidation events addressed to registered secondary display windows.
    pub aux_render: Vec<(u32, RenderEvent)>,
    pub errors: Vec<io::Error>,
}

/// The button labels of a connected controller.
fn label_family(gamepads: Option<&GamepadSubsystem>, id: JoystickId) -> PadGlyphSet {
    glyphs_for(gamepads.map_or(GamepadType::Unknown, |gamepads| gamepads.type_for_id(id)))
}

#[derive(Clone, Copy)]
struct KeyTransition {
    keycode: Option<Keycode>,
    scancode: Option<Scancode>,
    keymod: Mod,
    repeat: bool,
    pressed: bool,
}

#[derive(Default)]
struct MouseStart {
    enabled: bool,
    held: bool,
}

/// Owns the sole SDL event pump, plus state associated with the shell's window.
pub struct SdlPlatform<A> {
    // The Rust binding's main-thread token also keeps the event subsystem alive.
    pump_token: std::rc::Rc<EventPump>,
    mouse: MouseUtil,
    /// `None` in a window that leaves the controllers to another process.
    gamepads: Option<GamepadSubsystem>,
    controls: Controls,
    ime: Ime,
    modifiers: Modifiers,
    shortcuts: HashSet<Scancode>,
    /// The pad drives the UI's focus instead of the game (Q97).
    pad_navigation: bool,
    /// Guide, the chord, ownership, repeat and neutral (ADR-0024 §5).
    pad_router: PadRouter,
    /// Pad actions produced outside or during a pump, for its UI batch.
    pad_actions: Vec<UiEvent>,
    /// The frame clock the pad router reads.
    pad_clock: std::time::Instant,
    cursor: CursorVisibility,
    mouse_enabled: bool,
    mouse_captured: bool,
    mouse_buttons: u8,
    mouse_start: MouseStart,
    mouse_remainder: [f32; 2],
    aux_windows: Vec<u32>,
    accessibility: A,
}

impl<A: AccessibilityAdapter> SdlPlatform<A> {
    /// # Errors
    /// Returns an error if SDL cannot initialize events or gamepads, or if
    /// another event pump already exists.
    pub fn new(sdl: &Sdl, accessibility: A) -> io::Result<Self> {
        Self::with_pump(
            sdl,
            accessibility,
            std::rc::Rc::new(sdl.event_pump().map_err(io::Error::other)?),
            true,
        )
    }

    /// As [`Self::new`], without opening a controller: a second process that
    /// opens the controllers of the first can take their input away.
    ///
    /// # Errors
    /// Returns an error if SDL cannot initialize events, or if another event
    /// pump already exists.
    pub fn without_controllers(sdl: &Sdl, accessibility: A) -> io::Result<Self> {
        Self::with_pump(
            sdl,
            accessibility,
            std::rc::Rc::new(sdl.event_pump().map_err(io::Error::other)?),
            false,
        )
    }

    /// Create independent input and IME state sharing the one SDL queue.
    /// # Errors
    /// Returns an error if SDL cannot initialize gamepads.
    pub fn tool_platform(&self, sdl: &Sdl) -> io::Result<SdlPlatform<crate::DesktopAccessibility>> {
        SdlPlatform::with_pump(
            sdl,
            crate::DesktopAccessibility::default(),
            self.pump_token.clone(),
            true,
        )
    }

    fn with_pump(
        sdl: &Sdl,
        accessibility: A,
        pump_token: std::rc::Rc<EventPump>,
        controllers: bool,
    ) -> io::Result<Self> {
        Ok(Self {
            pump_token,
            mouse: sdl.mouse(),
            gamepads: controllers
                .then(|| sdl.gamepad())
                .transpose()
                .map_err(io::Error::other)?,
            controls: Controls::default(),
            ime: Ime::default(),
            modifiers: Modifiers::default(),
            shortcuts: HashSet::new(),
            pad_navigation: false,
            pad_router: PadRouter::default(),
            pad_actions: Vec::new(),
            pad_clock: std::time::Instant::now(),
            cursor: CursorVisibility::default(),
            mouse_enabled: false,
            mouse_captured: false,
            mouse_buttons: 0,
            mouse_start: MouseStart::default(),
            mouse_remainder: [0.; 2],
            aux_windows: Vec::new(),
            accessibility,
        })
    }

    /// Register secondary display window IDs (such as `ComLynx` per-seat windows)
    /// so their keyboard events, focus changes, close requests and render resets
    /// route back to the main pump.
    pub fn set_aux_windows(&mut self, ids: &[u32]) {
        self.aux_windows.clear();
        self.aux_windows.extend_from_slice(ids);
    }

    /// While on, controller buttons move the UI's focus and activate
    /// controls (see [`pad_navigation`]) and do not reach the game. The
    /// shell turns it on with no game, or with a dialog over the game.
    pub fn set_pad_navigation(&mut self, on: bool) {
        if on && !self.pad_navigation {
            self.controls.release_pads();
        }
        self.pad_navigation = on;
        self.controls.set_sticks_blocked(on);
        let mut out = RouterOutput::default();
        self.pad_router.set_ui_active(on, &mut out);
        self.apply_pad_output(out);
    }

    /// The living room is in front: pad and keyboard input hide the mouse
    /// cursor until the mouse moves (ADR-0024 §5.4).
    pub fn set_living_room(&mut self, on: bool) {
        self.cursor.set_living_room(on);
    }

    /// A quick menu or another overlay opened or closed. Every pad returns
    /// to neutral (ADR-0024 §5.1).
    pub fn set_pad_overlay(&mut self, on: bool) {
        let mut out = RouterOutput::default();
        self.pad_router.set_overlay_active(on, &mut out);
        self.apply_pad_output(out);
    }

    /// A controller binding page started or stopped remapping. Every pad
    /// returns to neutral (ADR-0024 §5.1).
    pub fn set_pad_remapping(&mut self, on: bool) {
        let mut out = RouterOutput::default();
        self.pad_router.set_remapping(on, &mut out);
        self.apply_pad_output(out);
    }

    /// Return every pad to neutral, as when a screen pushes or pops.
    pub fn reset_pad_neutral(&mut self) {
        let mut out = RouterOutput::default();
        self.pad_router.reset_neutral(&mut out);
        self.apply_pad_output(out);
        self.controls.release_triggers();
    }

    /// Every connected controller, for the Controls tab's player cards
    /// (UX-A10): its controller number, id, name and label family. A pad
    /// missing from the list was unplugged.
    #[must_use]
    pub fn connected_pads(&self) -> Vec<top_ui::settings::AssignedPad> {
        self.controls
            .pads()
            .into_iter()
            .map(|(slot, id, name)| top_ui::settings::AssignedPad {
                id: PadDeviceId(id.raw()),
                slot,
                name,
                connected: true,
                glyphs: label_family(self.gamepads.as_ref(), id),
            })
            .collect()
    }

    /// Say what happened to an open controller.
    fn say_pad(&self, id: JoystickId, what: &str) {
        if !top_activity::enabled() {
            return;
        }
        if let Some((slot, _, name)) = self
            .controls
            .pads()
            .into_iter()
            .find(|(_, pad, _)| *pad == id)
        {
            activity!(Info, Input, "Controller {}, {name}: {what}", slot + 1);
        }
    }

    /// The pad that owns UI focus; hint glyphs follow it.
    #[must_use]
    pub fn pad_owner(&self) -> Option<PadDeviceId> {
        self.pad_router.owner()
    }

    fn pad_now(&self) -> u64 {
        u64::try_from(self.pad_clock.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Send the router's guest transitions to the guest's pads now, and
    /// queue its UI actions for the pump's batch.
    fn apply_pad_output(&mut self, out: RouterOutput) {
        for button in out.guest {
            self.controls.pad_button(
                sdl3::joystick::JoystickId::new(button.device.0),
                button.button,
                button.pressed,
                button.dequeued,
            );
        }
        if out.ui.iter().any(|event| event.pressed) {
            let ui_in_front = self.pad_navigation || self.cursor.living_room();
            self.cursor.input(ui_in_front);
        }
        self.pad_actions
            .extend(out.ui.into_iter().map(UiEvent::PadAction));
    }

    /// Drive the rumble motors on the gamepad at logical `slot`, if open.
    pub fn set_rumble(&mut self, slot: u8, low: u16, high: u16, duration_ms: u32) {
        self.controls.set_rumble(slot, low, high, duration_ms);
    }

    /// Motion for a Game Boy Advance cartridge: the pad at logical `slot`
    /// and, while the right mouse button is held, the pointer's offset from
    /// the centre of `window`.
    pub fn host_motion(&mut self, window: &Window, slot: u8) -> HostMotion {
        let mut motion = self.controls.pad_motion(slot);
        let mouse = sdl3::mouse::MouseState::new(&self.pump_token);
        if mouse.is_mouse_button_pressed(MouseButton::Right) {
            let (width, height) = window.size();
            let half = f32::from(u16::try_from(width.min(height) / 2).unwrap_or(u16::MAX)).max(1.0);
            let offset = |at: f32, size: u32| {
                let centre = f32::from(u16::try_from(size / 2).unwrap_or(u16::MAX));
                ((at - centre) / half).clamp(-1.0, 1.0)
            };
            motion.pointer = Some([offset(mouse.x(), width), offset(mouse.y(), height)]);
        }
        motion
    }

    /// Silence rumble motors on every open gamepad.
    pub fn stop_all_rumble(&mut self) {
        self.controls.stop_all_rumble();
    }

    /// Set the active typing-mode device and its bound key table (ADR-0067 §4.2).
    pub fn set_typing(&mut self, target: Option<top_runtime::input::TypingTarget>) {
        self.controls.set_typing(target);
    }

    pub fn set_mouse_enabled(&mut self, window: &Window, enabled: bool) {
        self.mouse_enabled = enabled;
        if !enabled && self.mouse_captured {
            self.capture_mouse(window, false);
        }
    }

    /// The desktop enables Return only for an unbound Mega Mouse Start.
    pub fn set_mouse_start(&mut self, enabled: bool) {
        self.mouse_start.enabled = enabled;
    }

    pub fn set_mouse_capture(&mut self, window: &Window, captured: bool) {
        self.capture_mouse(window, captured && self.mouse_enabled);
    }

    fn capture_mouse(&mut self, window: &Window, capture: bool) {
        self.mouse_captured = capture;
        self.mouse_buttons = 0;
        self.mouse_start.held = false;
        self.mouse_remainder = [0.; 2];
        self.mouse.set_relative_mouse_mode(window, capture);
        self.controls.provider().set_mouse(None);
    }

    /// Time control changes on the clock the runtime paces with, so that a
    /// recording can follow them to the screen.
    pub fn set_clock(&mut self, clock: Option<MonotonicClock>) {
        self.controls.set_clock(clock);
    }

    /// The provider that the runtime polls at field boundaries.
    pub fn input_provider(&self) -> SdlInput {
        self.controls.provider()
    }

    /// Wait up to `timeout` for an OS or user wake event without removing it
    /// from SDL's queue, so the next [`Self::pump`] drains it immediately.
    pub fn wait_event(&mut self, timeout: std::time::Duration) {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: called on the SDL main thread with the event pump token
        // held; passing null checks for event readiness without consuming it.
        let _ = unsafe { SDL_WaitEventTimeout(std::ptr::null_mut(), ms) };
    }

    /// Poll every main-loop iteration, including while paused or occluded.
    /// Always pass the active runtime. This drains the bounded
    /// outbound queue independently of UI drawing.
    /// While a UI field or menu captures keys, gamepads keep their bindings.
    pub fn pump(
        &mut self,
        window: &Window,
        bridge: &UiBridge,
        runtime: Option<&Runtime>,
        ui_captures_keyboard: bool,
    ) -> PumpEvents {
        self.pump_with_tool(window, bridge, runtime, ui_captures_keyboard, None)
            .0
    }

    /// Drain SDL once. Only events explicitly addressed to the tool go to it.
    pub fn pump_with_tool(
        &mut self,
        window: &Window,
        bridge: &UiBridge,
        runtime: Option<&Runtime>,
        ui_captures_keyboard: bool,
        mut tool: Option<(
            &Window,
            &UiBridge,
            &mut SdlPlatform<crate::DesktopAccessibility>,
        )>,
    ) -> (PumpEvents, PumpEvents) {
        let mut secondary = PumpEvents::default();
        let mut batch = PumpEvents::default();
        // Pad actions from calls between pumps come first.
        batch.ui.append(&mut self.pad_actions);
        self.controls.set_ui_captures_keyboard(ui_captures_keyboard);
        let mut raw = SDL_Event::default();
        // SAFETY: called with the main-thread event token held. Poll fills the
        // tagged union, whose data pointers are live through conversion.
        while unsafe { SDL_PollEvent(&raw mut raw) } {
            let render = unsafe {
                match SDL_EventType(raw.r#type) {
                    SDL_EVENT_RENDER_TARGETS_RESET => Some(RenderEvent::TargetsReset),
                    SDL_EVENT_RENDER_DEVICE_RESET => Some(RenderEvent::DeviceReset),
                    SDL_EVENT_RENDER_DEVICE_LOST => Some(RenderEvent::DeviceLost),
                    _ => None,
                }
            };
            if let Some(render) = render {
                // The pinned Rust wrapper drops the render window ID and has
                // no variant for DEVICE_LOST. Read SDL_RenderEvent directly.
                let id = unsafe { raw.render.windowID.0 };
                if id == window.id() {
                    batch.render.push(render);
                } else if self.aux_windows.contains(&id) {
                    batch.aux_render.push((id, render));
                } else if tool.as_ref().is_some_and(|(w, _, _)| id == w.id()) {
                    secondary.render.push(render);
                }
            } else {
                let event = unsafe { Event::from_ll(raw) };
                // Sample before routing, layout translation or UI work.
                // SDL's own timestamps are on a different clock.
                if matches!(
                    event,
                    Event::KeyDown { .. }
                        | Event::KeyUp { .. }
                        | Event::GamepadButtonDown { .. }
                        | Event::GamepadButtonUp { .. }
                        | Event::GamepadAxisMotion { .. }
                ) {
                    self.controls.begin_event();
                }
                if event.get_window_id().is_none_or(|id| id == window.id()) {
                    self.translate(event, window, ui_captures_keyboard, &mut batch);
                } else if let Some(id) = event.get_window_id()
                    && self.aux_windows.contains(&id)
                {
                    match event {
                        Event::Window {
                            win_event: WindowEvent::CloseRequested,
                            ..
                        } => batch.closed_windows.push(id),
                        Event::Window {
                            win_event: WindowEvent::FocusGained,
                            ..
                        } => batch.focused_window = Some(id),
                        Event::KeyDown { .. } | Event::KeyUp { .. } => {
                            self.translate(event, window, false, &mut batch);
                        }
                        _ => {}
                    }
                } else if let Some((w, _, platform)) = &mut tool
                    && event.get_window_id() == Some(w.id())
                {
                    platform.translate(event, w, true, &mut secondary);
                }
                self.controls.end_event();
            }
        }
        let now = self.pad_now();
        let mut out = RouterOutput::default();
        self.pad_router.tick(now, &mut out);
        self.apply_pad_output(out);
        batch.ui.append(&mut self.pad_actions);
        self.controls.publish();
        batch.mouse_captured = self.mouse_captured;
        self.pump_accessibility(window, bridge, &mut batch);
        if let Some((w, ui, platform)) = tool {
            // No pad actions here: SDL gamepad events carry no window, so
            // they always reach the main platform's router.
            platform.pump_accessibility(w, ui, &mut secondary);
        }
        if let Some(runtime) = runtime {
            runtime.events().drain_frame(&mut batch.runtime);
        }
        (batch, secondary)
    }

    fn pump_accessibility(&mut self, window: &Window, bridge: &UiBridge, batch: &mut PumpEvents) {
        self.accessibility
            .drain_actions(&mut |action| batch.ui.push(UiEvent::Accessibility(action)));
        bridge.set_accessibility_enabled(self.accessibility.is_active());
        self.accessibility.window_state(
            WindowBounds::new(
                window.position(),
                window.size_in_pixels(),
                // SDL knows the borders on X11 only.
                window.border_size().unwrap_or_default(),
                window.pixel_density(),
            ),
            window.has_input_focus(),
        );
    }

    /// Apply the bridge's device requests. Meshes and textures remain available
    /// for the painter.
    ///
    /// # Errors
    /// Returns SDL clipboard or text-input errors.
    pub fn apply_frame(&mut self, window: &Window, frame: &mut UiFrame) -> io::Result<()> {
        let visible = self.cursor.visible(frame.cursor_icon != CursorIcon::None);
        if window.has_mouse_focus() && self.mouse.is_cursor_showing() != visible {
            self.mouse.show_cursor(visible);
        }
        if let Some(update) = frame.accessibility.take() {
            self.accessibility.update(update);
        }
        let text = self.ime.apply(window, frame.text_input);
        let clipboard = frame
            .clipboard
            .take()
            .map_or(Ok(()), |text| set_clipboard(window.subsystem(), &text));
        let image = frame.clipboard_image.take().map_or(Ok(()), |image| {
            set_clipboard_image(window.subsystem(), &image)
        });
        text.and(clipboard).and(image)
    }

    #[allow(clippy::too_many_lines)] // One dispatch table for the relevant SDL events.
    fn translate(&mut self, event: Event, window: &Window, captures: bool, batch: &mut PumpEvents) {
        use Event::{
            GamepadAdded, GamepadAxisMotion, GamepadButtonDown, GamepadButtonUp, GamepadRemapped,
            GamepadRemoved, KeyDown, KeyUp, MouseButtonDown, MouseButtonUp, MouseMotion,
            MouseWheel, TextEditing, TextInput,
        };
        let mut pixels = window.pixel_density();
        if !pixels.is_finite() || pixels <= 0. {
            pixels = 1.;
        }
        let pressed = matches!(
            event,
            KeyDown { .. } | MouseButtonDown { .. } | GamepadButtonDown { .. }
        );
        match event {
            Event::Quit { .. }
            | Event::Window {
                win_event: WindowEvent::CloseRequested,
                ..
            } => batch.quit = true,
            Event::Window {
                win_event: WindowEvent::MouseLeave,
                ..
            } => batch.ui.push(UiEvent::PointerGone),
            Event::AudioDeviceRemoved {
                which,
                iscapture: false,
                ..
            } => batch.audio_removed.push(which),
            Event::Window {
                win_event: WindowEvent::FocusLost,
                ..
            } => {
                batch.typing_exited = self.controls.focus_lost();
                self.reset_pad_neutral();
                self.capture_mouse(window, false);
                self.shortcuts.clear();
                self.set_modifiers(Modifiers::default(), &mut batch.ui);
            }
            KeyDown {
                keycode,
                scancode,
                keymod,
                repeat,
                ..
            }
            | KeyUp {
                keycode,
                scancode,
                keymod,
                repeat,
                ..
            } => {
                self.key(
                    window,
                    KeyTransition {
                        keycode,
                        scancode,
                        keymod,
                        repeat,
                        pressed,
                    },
                    captures,
                    batch,
                );
            }
            TextEditing {
                text,
                start,
                length,
                ..
            } if !self.controls.typing_active() => {
                let active_range_chars = usize::try_from(start)
                    .ok()
                    .zip(usize::try_from(length).ok())
                    .map(|(start, length)| start..start + length)
                    .filter(|range| range.end <= text.chars().count());
                batch.ui.push(if text.is_empty() {
                    UiEvent::Cancel
                } else {
                    UiEvent::Preedit {
                        text,
                        active_range_chars,
                    }
                });
            }
            TextInput { text, .. } if !self.controls.typing_active() => {
                batch.ui.push(UiEvent::Commit(text));
            }
            MouseMotion {
                x, y, xrel, yrel, ..
            } => {
                if self.mouse_captured {
                    let delta = relative_motion(&mut self.mouse_remainder, [xrel, yrel]);
                    self.controls
                        .provider()
                        .set_mouse(Some(top_runtime::input::TrackballInput {
                            delta,
                            buttons: self.mouse_buttons,
                        }));
                    return;
                }
                self.cursor.mouse_moved();
                batch
                    .ui
                    .push(UiEvent::PointerMoved([x * pixels, y * pixels]));
                batch.ui.push(UiEvent::MouseMoved([xrel, yrel]));
            }
            MouseButtonDown {
                mouse_btn, x, y, ..
            }
            | MouseButtonUp {
                mouse_btn, x, y, ..
            } => {
                if self.mouse_captured {
                    let bit = match mouse_btn {
                        MouseButton::Left => 1,
                        MouseButton::Right => 2,
                        MouseButton::Middle => 4,
                        _ => 0,
                    };
                    if pressed {
                        self.mouse_buttons |= bit;
                    } else {
                        self.mouse_buttons &= !bit;
                    }
                    self.controls
                        .provider()
                        .set_mouse(Some(top_runtime::input::TrackballInput {
                            delta: [0; 2],
                            buttons: self.mouse_buttons,
                        }));
                    return;
                }
                if let Some(button) = pointer_button(mouse_btn) {
                    batch.ui.push(UiEvent::PointerButton {
                        pos: [x * pixels, y * pixels],
                        button,
                        pressed,
                        modifiers: self.modifiers,
                    });
                    if pressed
                        && mouse_btn == MouseButton::Middle
                        && matches!(window.subsystem().current_video_driver(), "x11" | "wayland")
                    {
                        match primary_selection(window.subsystem()) {
                            Ok(text) if !text.is_empty() => batch.ui.push(UiEvent::Paste(text)),
                            Ok(_) => {}
                            Err(error) => batch.errors.push(error),
                        }
                    }
                }
            }
            // SDL reports `Flipped` when the system's natural scrolling has
            // already inverted x and y. Keep them, as other applications do.
            MouseWheel { x, y, .. } if !self.mouse_captured => batch.ui.push(UiEvent::Scroll {
                delta: [x, y],
                unit: ScrollUnit::Line,
                modifiers: self.modifiers,
            }),
            Event::DropFile { filename, .. } => batch.dropped_files.push(filename.into()),
            GamepadAdded { which, .. } => {
                let Some(gamepads) = &self.gamepads else {
                    return;
                };
                match self.controls.add_pad(which, gamepads) {
                    Ok(()) => {
                        self.pad_router.device_added(
                            PadDeviceId(which.raw()),
                            label_family(Some(gamepads), which),
                            !self.controls.has_guide(which),
                        );
                        self.say_pad(which, "connected");
                    }
                    Err(error) => batch.errors.push(io::Error::other(error)),
                }
            }
            GamepadRemoved { which, .. } => {
                self.say_pad(which, "disconnected");
                let mut out = RouterOutput::default();
                self.pad_router
                    .device_removed(PadDeviceId(which.raw()), &mut out);
                self.apply_pad_output(out);
                self.controls.remove_pad(which);
            }
            GamepadRemapped { which, .. } => {
                self.say_pad(which, "has a new button mapping");
                self.reset_pad_neutral();
                // A new mapping may add or drop Guide, and with it the chord.
                self.pad_router.device_remapped(
                    PadDeviceId(which.raw()),
                    label_family(self.gamepads.as_ref(), which),
                    !self.controls.has_guide(which),
                );
            }
            GamepadAxisMotion {
                which, axis, value, ..
            } => {
                self.controls.pad_axis(which, axis, value);
                let now = self.pad_now();
                let mut out = RouterOutput::default();
                self.pad_router.axis(
                    now,
                    PadDeviceId(which.raw()),
                    axis,
                    axis_value(value),
                    &mut out,
                );
                self.apply_pad_output(out);
            }
            GamepadButtonDown { which, button, .. } | GamepadButtonUp { which, button, .. } => {
                if self.pad_navigation
                    && let Some((key, modifiers)) = pad_navigation(button)
                {
                    batch.ui.push(UiEvent::PadKey {
                        key,
                        pressed,
                        modifiers,
                    });
                }
                // Guide, the chord and UI ownership come before the guest.
                let now = self.pad_now();
                let mut out = RouterOutput::default();
                self.pad_router.button(
                    now,
                    PadDeviceId(which.raw()),
                    button,
                    pressed,
                    self.controls.dequeued,
                    &mut out,
                );
                self.apply_pad_output(out);
                if pressed && let Some(control) = self.controls.pad_control(which, button) {
                    batch.pressed.push(control);
                }
            }
            _ => {}
        }
    }

    fn mouse_key(&mut self, window: &Window, transition: KeyTransition) -> bool {
        let KeyTransition {
            scancode,
            keymod,
            repeat,
            pressed,
            ..
        } = transition;
        if scancode == Some(Scancode::M)
            && keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD)
            && keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD)
            && self.mouse_enabled
        {
            if pressed && !repeat {
                self.capture_mouse(window, !self.mouse_captured);
            }
            return true;
        }
        if self.mouse_captured
            && self.mouse_start.enabled
            && !self.controls.typing_active()
            && scancode == Some(Scancode::Return)
            && claims_mouse_start(
                pressed,
                self.controls.held(Control::Key(0x28)),
                self.mouse_start.held,
            )
        {
            self.mouse_start.held = pressed;
            if pressed {
                self.mouse_buttons |= 8;
            } else {
                self.mouse_buttons &= !8;
            }
            self.controls
                .provider()
                .set_mouse(Some(top_runtime::input::TrackballInput {
                    delta: [0; 2],
                    buttons: self.mouse_buttons,
                }));
            return true;
        }
        false
    }

    fn key(
        &mut self,
        window: &Window,
        transition: KeyTransition,
        captures: bool,
        batch: &mut PumpEvents,
    ) {
        if self.mouse_key(window, transition) {
            return;
        }
        if transition.pressed && self.cursor.living_room() {
            // The living room hides the cursor on keyboard input too.
            self.cursor.input(true);
        }
        let KeyTransition {
            keycode,
            scancode,
            keymod,
            repeat,
            pressed,
        } = transition;
        self.set_modifiers(modifiers(keymod), &mut batch.ui);
        let key = keycode.and_then(ui_key);
        match scancode.map_or(CaptureKey::Host, |scan| {
            let ch = pressed
                .then(|| key_character(scan, keycode, keymod))
                .flatten();
            self.controls
                .capture_key_char(scan, keymod, pressed, repeat, ch)
        }) {
            CaptureKey::Exit => {
                batch.typing_exited = true;
                if !captures {
                    return;
                }
            }
            CaptureKey::Guest => return,
            CaptureKey::Host => {}
        }
        let consumed = match (key, scancode, pressed) {
            (_, Some(scan), false) => self.shortcuts.remove(&scan),
            (Some(key), scan, true) if !repeat && self.is_shortcut(key) => {
                if let Some(scan) = scan {
                    self.shortcuts.insert(scan);
                }
                let gesture = match key {
                    Key::C | Key::Copy => Ok(UiEvent::Copy),
                    Key::X | Key::Cut => Ok(UiEvent::Cut),
                    _ => clipboard(window.subsystem()).map(UiEvent::Paste),
                };
                match gesture {
                    Ok(event) => batch.ui.push(event),
                    Err(error) => batch.errors.push(error),
                }
                true
            }
            (_, Some(scan), true) => self.shortcuts.contains(&scan),
            (Some(Key::Copy | Key::Cut | Key::Paste), None, _) => true,
            _ => false,
        };
        if !consumed {
            if !repeat && let Some(scan) = scancode {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let control = Control::Key(scan as u16);
                let host_only = captures
                    || batch.typing_exited
                    || self.controls.typing_active()
                    || (pressed
                        && keycode == Some(Keycode::Escape)
                        && crate::is_fullscreen(window));
                if !host_only {
                    self.controls.set(control, pressed);
                }
                if pressed {
                    batch.pressed.push(control);
                }
            }
            // OS media keys always stay with the host soundtrack player (UX-C4,
            // ADR-0067 §4.2 H7), even in typing mode.
            if pressed
                && !repeat
                && let Some(media) = keycode.and_then(media_key)
            {
                batch.ui.push(UiEvent::MediaKey(media));
            }
            if pressed && !repeat && !self.modifiers.any() {
                match scancode {
                    Some(Scancode::KpDivide) => batch.ui.push(UiEvent::MusicOctave(-1)),
                    Some(Scancode::KpMultiply) => batch.ui.push(UiEvent::MusicOctave(1)),
                    _ => {}
                }
            }
            let physical_key = scancode.and_then(physical_key);
            if let Some(key) = key.or(physical_key) {
                batch.ui.push(UiEvent::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers: self.modifiers,
                });
            }
        }
    }

    fn set_modifiers(&mut self, next: Modifiers, events: &mut Vec<UiEvent>) {
        if next != self.modifiers {
            self.modifiers = next;
            events.push(UiEvent::ModifiersChanged(next));
        }
    }

    fn is_shortcut(&self, key: Key) -> bool {
        matches!(key, Key::Copy | Key::Cut | Key::Paste)
            || (self.modifiers.command
                && !self.modifiers.alt
                && !self.modifiers.shift
                && matches!(key, Key::C | Key::X | Key::V))
    }
}

fn modifiers(keys: Mod) -> Modifiers {
    let mac = cfg!(target_os = "macos");
    top_ui::host_modifiers(
        Modifiers {
            alt: keys.intersects(Mod::LALTMOD | Mod::RALTMOD),
            ctrl: keys.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
            shift: keys.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
            mac_cmd: mac && keys.intersects(Mod::LGUIMOD | Mod::RGUIMOD),
            command: false,
        },
        mac,
    )
}

/// The soundtrack command of an OS media key. `sdl3` 0.23.0 names them
/// `MediaPlay`, `MediaPause`, `MediaPlayPause`, `MediaStop`,
/// `MediaNextTrack` and `MediaPreviousTrack` (`SDLK_MEDIA_*`).
fn sdl_keycode_char(raw: u32) -> Option<char> {
    if raw == 0 || (raw & (SDLK_SCANCODE_MASK.0 | SDLK_EXTENDED_MASK.0)) != 0 {
        return None;
    }
    char::from_u32(raw).filter(|ch| !ch.is_control())
}

/// Printable character the host layout produced on key-down (ADR-0067 §4.4,
/// H13–H15). Control keys, dead keys (`SDLK_EXTENDED_MASK`), system chords, and
/// Alt/Ctrl chords that do not produce a distinct layout character return
/// `None` so they fall back to position.
fn key_character(scan: Scancode, keycode: Option<Keycode>, keymod: Mod) -> Option<char> {
    if keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD) {
        return None;
    }
    let ctrl = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    let alt = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD);
    if ctrl && !alt {
        return None;
    }
    let translate = |mods: Mod| {
        // SAFETY: Called on the SDL event-pump thread; reads SDL's keyboard map.
        let raw = unsafe {
            SDL_GetKeyFromScancode(SDL_Scancode(scan as i32), SDL_Keymod(mods.bits()), false)
        };
        sdl_keycode_char(raw.0)
    };
    let translated =
        translate(keymod).or_else(|| keycode.and_then(|key| sdl_keycode_char(key.to_ll().0)));
    if alt {
        let plain = keymod.difference(Mod::LALTMOD | Mod::RALTMOD | Mod::LCTRLMOD | Mod::RCTRLMOD);
        return translated.filter(|&ch| translate(plain) != Some(ch));
    }
    translated
}

const fn media_key(key: Keycode) -> Option<MediaKey> {
    Some(match key {
        Keycode::MediaPlay => MediaKey::Play,
        Keycode::MediaPause => MediaKey::Pause,
        Keycode::MediaPlayPause => MediaKey::PlayPause,
        Keycode::MediaStop => MediaKey::Stop,
        Keycode::MediaNextTrack => MediaKey::Next,
        Keycode::MediaPreviousTrack => MediaKey::Previous,
        _ => return None,
    })
}

fn ui_key(key: Keycode) -> Option<Key> {
    Some(match key {
        Keycode::KpEnter => Key::Enter,
        Keycode::KpPlus => Key::Plus,
        Keycode::KpMinus => Key::Minus,
        Keycode::KpDivide => Key::Slash,
        Keycode::KpPeriod => Key::Period,
        Keycode::KpComma => Key::Comma,
        Keycode::KpEquals => Key::Equals,
        Keycode::Kp0 => Key::Num0,
        Keycode::Kp1 => Key::Num1,
        Keycode::Kp2 => Key::Num2,
        Keycode::Kp3 => Key::Num3,
        Keycode::Kp4 => Key::Num4,
        Keycode::Kp5 => Key::Num5,
        Keycode::Kp6 => Key::Num6,
        Keycode::Kp7 => Key::Num7,
        Keycode::Kp8 => Key::Num8,
        Keycode::Kp9 => Key::Num9,
        _ => return key_name(&key.name()),
    })
}

/// The key a controller button types while the pad drives the UI: the
/// D-pad moves, South activates, East goes back, and the shoulders move
/// between controls as Shift+Tab and Tab do.
#[must_use]
pub fn pad_navigation(button: sdl3::gamepad::Button) -> Option<(Key, Modifiers)> {
    use sdl3::gamepad::Button as Pad;
    Some(match button {
        Pad::DPadUp => (Key::ArrowUp, Modifiers::NONE),
        Pad::DPadDown => (Key::ArrowDown, Modifiers::NONE),
        Pad::DPadLeft => (Key::ArrowLeft, Modifiers::NONE),
        Pad::DPadRight => (Key::ArrowRight, Modifiers::NONE),
        Pad::South => (Key::Enter, Modifiers::NONE),
        Pad::East => (Key::Escape, Modifiers::NONE),
        Pad::North => {
            let mut command = Modifiers::COMMAND;
            command.mac_cmd = cfg!(target_os = "macos");
            command.ctrl = !command.mac_cmd;
            (Key::I, command)
        }
        Pad::LeftShoulder => (Key::Tab, Modifiers::SHIFT),
        Pad::RightShoulder => (Key::Tab, Modifiers::NONE),
        _ => return None,
    })
}

/// The name of the key at this USB HID usage under the current layout,
/// as the key's label reads, or SDL's layout-independent name.
#[must_use]
pub fn key_label(usage: u16) -> String {
    let Some(scan) = Scancode::from_i32(i32::from(usage)) else {
        return format!("Key {usage:#04x}");
    };
    match Keycode::from_scancode(scan, Mod::NOMOD, true).map(Keycode::name) {
        Some(name) if !name.is_empty() => name,
        _ if !scan.name().is_empty() => scan.name().to_owned(),
        _ => format!("Key {usage:#04x}"),
    }
}

/// The egui key this usage types under the current layout, which is how
/// the shell's hotkeys are matched.
#[must_use]
pub fn ui_key_for_usage(usage: u16) -> Option<Key> {
    let scan = Scancode::from_i32(i32::from(usage))?;
    Keycode::from_scancode(scan, Mod::NOMOD, true)
        .and_then(ui_key)
        .or_else(|| physical_key(scan))
}

fn physical_key(scan: Scancode) -> Option<Key> {
    key_name(scan.name())
}

fn key_name(name: &str) -> Option<Key> {
    Key::from_name(match name {
        "_" => "Minus",
        "Page Up" => "PageUp",
        "Page Down" => "PageDown",
        name => name,
    })
}

fn pointer_button(button: MouseButton) -> Option<PointerButton> {
    Some(match button {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::X1 => PointerButton::Extra1,
        MouseButton::X2 => PointerButton::Extra2,
        MouseButton::Unknown => return None,
    })
}

/// Write text to the clipboard on the SDL video thread.
///
/// # Errors
/// Returns an error for embedded NUL or if SDL cannot set the clipboard.
pub fn set_clipboard(_video: &VideoSubsystem, text: &str) -> io::Result<()> {
    let text = CString::new(text)?;
    // SAFETY: the video handle is confined to the video thread, and SDL
    // copies the NUL-terminated string before returning.
    super::sdl_ok(unsafe { SDL_SetClipboardText(text.as_ptr()) })
}

/// Offer an egui image as PNG through SDL's native clipboard.
/// # Errors
/// Returns PNG encoding or SDL clipboard errors.
pub fn set_clipboard_image(_video: &VideoSubsystem, image: &top_ui::ColorImage) -> io::Result<()> {
    use sdl3_sys::clipboard::{SDL_ClearClipboardData, SDL_SetClipboardData};
    use std::ffi::{c_char, c_void};
    unsafe extern "C" fn data(
        user: *mut c_void,
        _: *const c_char,
        size: *mut usize,
    ) -> *const c_void {
        // SAFETY: SDL uses the live Box until it invokes cleanup. The returned
        // immutable PNG remains allocated across all requests.
        unsafe {
            let bytes = &*user.cast::<Vec<u8>>();
            *size = bytes.len();
            bytes.as_ptr().cast()
        }
    }
    unsafe extern "C" fn cleanup(user: *mut c_void) {
        // SAFETY: SDL relinquishes this Box exactly once on clipboard replacement.
        unsafe {
            drop(Box::from_raw(user.cast::<Vec<u8>>()));
        }
    }
    let bytes = Box::new(top_ui::vdp::png(image)?);
    // SAFETY: a live video token and valid arguments ensure SDL takes ownership
    // before any backend failure. SDL copies the MIME list; the callbacks own
    // the PNG until replacement or video shutdown.
    let result = super::sdl_ok(unsafe {
        SDL_SetClipboardData(
            Some(data),
            Some(cleanup),
            Box::into_raw(bytes).cast(),
            [c"image/png".as_ptr()].as_ptr(),
            1,
        )
    });
    if result.is_err() {
        // SAFETY: release any callback retained by a failing backend.
        unsafe {
            SDL_ClearClipboardData();
        }
    }
    result
}

/// Read text from the clipboard on the SDL video thread.
///
/// # Errors
/// Returns an error if SDL cannot read the clipboard.
pub fn clipboard(video: &VideoSubsystem) -> io::Result<String> {
    read_clipboard(video, SDL_GetClipboardText)
}

fn primary_selection(video: &VideoSubsystem) -> io::Result<String> {
    read_clipboard(video, SDL_GetPrimarySelectionText)
}

fn read_clipboard(
    _video: &VideoSubsystem,
    get: unsafe extern "C" fn() -> *mut std::ffi::c_char,
) -> io::Result<String> {
    // SAFETY: the video handle is confined to the video thread. Both
    // getters return null on failure or an owned NUL-terminated SDL
    // allocation that must be freed by SDL_free.
    unsafe {
        let raw = get();
        if raw.is_null() {
            return Err(super::sdl_error());
        }
        let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
        SDL_free(raw.cast());
        Ok(text)
    }
}

/// Preserve subpixel motion across SDL pumps; emit only whole relative counts.
fn relative_motion(remainder: &mut [f32; 2], delta: [f32; 2]) -> [i16; 2] {
    core::array::from_fn(|axis| {
        let value = remainder[axis] + delta[axis];
        if !value.is_finite() {
            remainder[axis] = 0.;
            return 0;
        }
        let whole = value
            .trunc()
            .clamp(f32::from(i16::MIN), f32::from(i16::MAX));
        remainder[axis] = value - whole;
        #[allow(clippy::cast_possible_truncation)]
        {
            whole as i16
        }
    })
}

fn claims_mouse_start(pressed: bool, pad_held: bool, owned: bool) -> bool {
    (pressed && !pad_held) || owned
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3::gamepad::Button as Pad;

    #[test]
    fn return_release_keeps_its_press_owner_and_relative_motion_keeps_fractions() {
        assert!(!claims_mouse_start(false, true, false));
        assert!(!claims_mouse_start(true, true, false));
        assert!(claims_mouse_start(true, false, false));
        assert!(claims_mouse_start(false, false, true));
        let mut remainder = [0.; 2];
        for _ in 0..3 {
            assert_eq!(relative_motion(&mut remainder, [0.25, -0.25]), [0, 0]);
        }
        assert_eq!(relative_motion(&mut remainder, [0.25, -0.25]), [1, -1]);
        assert!(
            remainder
                .into_iter()
                .all(|value| value.abs() < f32::EPSILON)
        );
    }

    #[test]
    fn the_pad_moves_and_activates_like_the_keyboard() {
        let none = Modifiers::NONE;
        assert_eq!(pad_navigation(Pad::DPadDown), Some((Key::ArrowDown, none)));
        assert_eq!(pad_navigation(Pad::South), Some((Key::Enter, none)));
        assert_eq!(pad_navigation(Pad::East), Some((Key::Escape, none)));
        assert_eq!(
            pad_navigation(Pad::LeftShoulder),
            Some((Key::Tab, Modifiers::SHIFT))
        );
        assert_eq!(pad_navigation(Pad::RightShoulder), Some((Key::Tab, none)));
        assert_eq!(pad_navigation(Pad::Start), None);
    }
    #[test]
    fn media_keys_reach_the_soundtrack_player() {
        assert_eq!(media_key(Keycode::MediaPlay), Some(MediaKey::Play));
        assert_eq!(media_key(Keycode::MediaPause), Some(MediaKey::Pause));
        assert_eq!(
            media_key(Keycode::MediaPlayPause),
            Some(MediaKey::PlayPause)
        );
        assert_eq!(media_key(Keycode::MediaStop), Some(MediaKey::Stop));
        assert_eq!(media_key(Keycode::MediaNextTrack), Some(MediaKey::Next));
        assert_eq!(
            media_key(Keycode::MediaPreviousTrack),
            Some(MediaKey::Previous)
        );
        assert_eq!(media_key(Keycode::MediaEject), None);
        assert_eq!(media_key(Keycode::Space), None);
    }

    #[test]
    fn volume_key_aliases_reach_the_shell() {
        assert_eq!(ui_key(Keycode::Equals), Some(Key::Equals));
        assert_eq!(ui_key(Keycode::Plus), Some(Key::Plus));
        assert_eq!(ui_key(Keycode::KpPlus), Some(Key::Plus));
        assert_eq!(ui_key(Keycode::KpMinus), Some(Key::Minus));
        assert_eq!(key_name("_"), Some(Key::Minus));
    }

    #[test]
    fn sdl_keycode_char_accepts_printable_unicode_and_rejects_control_or_masked() {
        assert_eq!(sdl_keycode_char(u32::from('a')), Some('a'));
        assert_eq!(sdl_keycode_char(u32::from('"')), Some('"'));
        assert_eq!(sdl_keycode_char(u32::from('é')), Some('é'));
        assert_eq!(sdl_keycode_char(u32::from(' ')), Some(' '));
        assert_eq!(sdl_keycode_char(0), None);
        assert_eq!(sdl_keycode_char(u32::from('\r')), None);
        assert_eq!(sdl_keycode_char(u32::from('\x1b')), None);
        assert_eq!(sdl_keycode_char(u32::from('\x7f')), None);
        assert_eq!(sdl_keycode_char(SDLK_SCANCODE_MASK.0 | 0x3a), None);
        assert_eq!(sdl_keycode_char(SDLK_EXTENDED_MASK.0 | 1), None);
    }
}
