// SPDX-License-Identifier: MPL-2.0
//! The contract between `top-ui` and a shell's device side.
//!
//! **Every position and size here is in physical pixels of the surface**,
//! origin at the top-left corner, in both directions. Points, and any zoom of
//! the interface, stay inside this crate: a shell never divides by a scale.
//! The accessibility tree follows the same rule, because its root node
//! carries the transform from points to pixels.
use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, accesskit};
use std::{ops::Range, time::Duration};
use top_gfx::Rect;

/// What a scroll delta counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollUnit {
    /// Physical pixels: a touchpad or a touch surface that reports distances.
    Pixel,
    /// Wheel notches. `top-ui` decides how far a notch scrolls.
    Line,
    Page,
}

/// An OS media key (UX-C4). The host routes it to the library's soundtrack
/// player; it never reaches egui or the emulated controllers' bindings as
/// a UI key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
}

/// Ordered input from the shell.
#[derive(Clone, Debug)]
pub enum UiEvent {
    /// A key the input method did not take. A shortcut the shell reports as
    /// `Copy`, `Cut` or `Paste` is not also sent as a key.
    Key {
        key: Key,
        physical_key: Option<Key>,
        pressed: bool,
        repeat: bool,
        modifiers: Modifiers,
    },
    /// Physical keypad divide or multiply, for the tracker octave.
    MusicOctave(i8),
    /// An OS media key press, for the host's soundtrack player. Host-only:
    /// the bridge drops it.
    MediaKey(MediaKey),
    /// A controller button already translated to a UI key by the platform.
    PadKey {
        key: Key,
        pressed: bool,
        modifiers: Modifiers,
    },
    /// A semantic action from an identified pad (ADR-0024 §5). It does not
    /// become an egui key: screens read it with [`crate::pad_actions`].
    PadAction(crate::pad::PadActionEvent),
    /// The held modifiers changed. The state lasts until the next change.
    ModifiersChanged(Modifiers),
    PointerMoved([f32; 2]),
    MouseMoved([f32; 2]),
    PointerButton {
        pos: [f32; 2],
        button: PointerButton,
        pressed: bool,
        modifiers: Modifiers,
    },
    PointerGone,
    /// How far the content moves: positive `y` moves it down and shows what
    /// is above.
    Scroll {
        delta: [f32; 2],
        unit: ScrollUnit,
        modifiers: Modifiers,
    },
    /// Text typed with no composition open.
    Text(String),
    /// The composition's text so far. It replaces the previous preedit.
    Preedit {
        text: String,
        active_range_chars: Option<Range<usize>>,
    },
    /// The composition ended with this text. Also valid with none open.
    Commit(String),
    /// The composition ended with nothing.
    Cancel,
    /// The platform's copy, cut or paste gesture: a shortcut, a menu item.
    Copy,
    Cut,
    Paste(String),
    Accessibility(accesskit::ActionRequest),
}

impl UiEvent {
    fn into_egui(self, pixels_per_point: f32) -> Event {
        let point = |[x, y]: [f32; 2]| egui::pos2(x / pixels_per_point, y / pixels_per_point);
        match self {
            Self::Key {
                key,
                physical_key,
                pressed,
                repeat,
                modifiers,
            } => Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                modifiers,
            },
            Self::PadKey {
                key,
                pressed,
                modifiers,
            } => Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            },
            Self::MusicOctave(_) | Self::MediaKey(_) | Self::PadAction(_) => {
                unreachable!("host-only and semantic pad events are filtered")
            }
            Self::ModifiersChanged(m) => Event::ModifiersChanged(m),
            Self::PointerMoved(pos) => Event::PointerMoved(point(pos)),
            Self::MouseMoved([x, y]) => Event::MouseMoved(egui::vec2(x, y)),
            Self::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => Event::PointerButton {
                pos: point(pos),
                button,
                pressed,
                modifiers,
            },
            Self::PointerGone => Event::PointerGone,
            Self::Scroll {
                delta,
                unit,
                modifiers,
            } => {
                let (unit, delta) = match unit {
                    ScrollUnit::Pixel => (egui::MouseWheelUnit::Point, point(delta).to_vec2()),
                    ScrollUnit::Line => (egui::MouseWheelUnit::Line, delta.into()),
                    ScrollUnit::Page => (egui::MouseWheelUnit::Page, delta.into()),
                };
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                }
            }
            Self::Text(s) => Event::Text(s),
            Self::Preedit {
                text,
                active_range_chars,
            } => Event::Ime(ImeEvent::Preedit {
                text,
                active_range_chars,
            }),
            Self::Commit(s) => Event::Ime(ImeEvent::Commit(s)),
            Self::Cancel => Event::Ime(ImeEvent::Commit(String::new())),
            Self::Copy => Event::Copy,
            Self::Cut => Event::Cut,
            Self::Paste(s) => Event::Paste(s),
            Self::Accessibility(request) => Event::AccessKitActionRequest(request),
        }
    }
}

/// The surface and the clock for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiInput {
    /// Surface size in physical pixels.
    pub size: [u32; 2],
    /// Physical pixels per point: the display's scale, 1.5 at 150 %. Finite
    /// and above zero; anything else is read as 1.
    pub scale: f32,
    /// Seconds on the shell's monotonic clock.
    pub time: f64,
    /// The window has keyboard focus.
    pub focused: bool,
}

// SDL only delivers composed text after text input is enabled. Keep it
// available for type-to-search without taking keyboard focus from the list.
#[derive(Clone, Copy)]
pub(crate) struct TypeAhead {
    pub field: egui::Id,
    pub caret: egui::Rect,
    pub started: bool,
    /// The list's layer: a popup or modal opened later in the same pass
    /// covers it.
    pub layer: egui::LayerId,
}

impl TypeAhead {
    fn key() -> egui::Id {
        egui::Id::unique("type ahead target")
    }

    pub fn register(self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.insert_temp(Self::key(), self));
    }
}

/// A focused window accepts text for editing or type-to-search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextInput {
    /// The caret, clipped to the surface: a thin bar as tall as the line.
    /// Candidates belong beside it. There is no rectangle for the field,
    /// because egui reports the extent of the text and not of the field.
    pub caret: Rect,
    /// The field hides what is typed. The device must not predict or learn.
    pub secret: bool,
    /// Discard the device's open composition before anything else. Set when
    /// this is not the field of the last frame, and when the user moved the
    /// caret. The text an abandoned composition showed stays as typed.
    pub reset: bool,
    /// No field is edited yet: the window only listens so that typing can
    /// reach type-to-search. A device whose text input raises an on-screen
    /// keyboard must not start it for this, or the keyboard would cover the
    /// list whenever it is shown.
    pub type_ahead: bool,
}

/// One root viewport's meshes and device requests. Apply the textures with the painter.
pub struct UiFrame {
    pub meshes: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    /// The painter's scale. Not the shell's: it includes the interface zoom.
    pub pixels_per_point: f32,
    /// Text to put on the system clipboard.
    pub clipboard: Option<String>,
    /// An egui image-copy request; the platform offers native image data.
    pub clipboard_image: Option<egui::ColorImage>,
    /// Pointer shape to set for the root surface.
    pub cursor_icon: egui::CursorIcon,
    /// Time until the next requested pass. Zero means as soon as possible.
    /// `Duration::MAX` means the UI is idle until new input or model data.
    pub repaint_after: Duration,
    /// Links to open, in the order the UI emitted them.
    pub open_urls: Vec<egui::OpenUrl>,
    /// A level, not a transition: present on every frame while a field is
    /// edited or awaiting typing. The shell starts the device's text input
    /// when it appears, stops it when it goes, and moves the input area when
    /// the caret does.
    pub text_input: Option<TextInput>,
    pub accessibility: Option<accesskit::TreeUpdate>,
}

pub(crate) fn pad_active(ui: &egui::Ui) -> bool {
    ui.ctx()
        .data(|data| data.get_temp(egui::Id::unique("last input was controller")))
        .unwrap_or_default()
}

pub struct UiBridge {
    ctx: egui::Context,
    /// Whether a pass has run: egui has no fonts until the first one.
    ran: bool,
    focused: bool,
    /// The field that had text input on the last frame.
    editing: Option<egui::Id>,
    /// The interface language bound for every pass (ADR-0023).
    locale: top_i18n::LocaleSnapshot,
}

impl Default for UiBridge {
    fn default() -> Self {
        let ctx = egui::Context::default();
        crate::design::install(&ctx);
        ctx.enable_accesskit();
        // egui's own Ctrl+Plus and Ctrl+Minus would change the scale with no
        // setting behind it, and take two keys a shell may bind.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        Self {
            ctx,
            ran: false,
            focused: true,
            editing: None,
            locale: top_i18n::LocaleSnapshot::source(),
        }
    }
}

impl UiBridge {
    /// Draw every following pass in `locale`. Switching takes effect on the
    /// next pass with no restart; widget state survives because no widget
    /// id depends on its text (ADR-0023 §8).
    pub fn set_locale(&mut self, locale: top_i18n::LocaleSnapshot) {
        if !self.locale.same(&locale) {
            self.locale = locale;
            self.ctx.request_repaint();
        }
    }

    /// The interface language of the next pass.
    #[must_use]
    pub fn locale(&self) -> &top_i18n::LocaleSnapshot {
        &self.locale
    }

    /// Append desktop-provided fonts after Plex in both text families.
    pub fn set_font_fallbacks(&self, faces: impl IntoIterator<Item = (Vec<u8>, u32)>) {
        let mut defs = super::fonts();
        for (index, (bytes, face)) in faces.into_iter().enumerate() {
            let name = format!("System fallback {index}");
            let mut font = egui::FontData::from_owned(bytes);
            font.index = face;
            defs.font_data.insert(name.clone(), font.into());
            for family in defs.families.values_mut() {
                family.push(name.clone());
            }
        }
        self.ctx.set_fonts(defs);
    }

    /// Whether the current UI owns keyboard input.
    #[must_use]
    pub fn captures_keyboard(&self) -> bool {
        self.ctx.text_edit_focused() || egui::Popup::is_any_open(&self.ctx)
    }

    /// Enable tree generation while a platform adapter is listening.
    pub fn set_accessibility_enabled(&self, enabled: bool) {
        if enabled {
            self.ctx.enable_accesskit();
        } else {
            self.ctx.disable_accesskit();
        }
    }

    /// After `DeviceLost`, between frames: makes the painter forget the dead
    /// device's textures and queues the font atlas again. See
    /// [`Painter::reset_device`](super::Painter::reset_device) for the order
    /// and for what the caller still owes.
    pub fn reset_device(&self, painter: &mut super::Painter) {
        // Before the first pass there is no atlas to send again, and that
        // pass sends the whole of it (review of reference 337: a presenter adopted
        // before the first layout panicked here).
        if self.ran {
            painter.reset_device(&self.ctx);
        }
    }

    fn text_input(
        &mut self,
        platform: &egui::PlatformOutput,
        focused: bool,
        pixels: impl Fn(egui::Rect) -> Rect,
    ) -> Option<TextInput> {
        if !focused {
            self.editing = None;
            return None;
        }
        // egui asks for the composition to end when a widget requests the
        // focus, and not when Tab or an accessibility action moves it.
        let editing = platform
            .ime
            .and_then(|ime| Some((self.ctx.memory(egui::Memory::focused)?, ime)));
        let moved = editing.map(|(id, _)| id) != self.editing;
        self.editing = editing.map(|(id, _)| id);
        // The list registered before the rest of the pass was laid out. A
        // popup, a modal or a window may have opened after it; an idle frame
        // would then keep the device listening under it until the next input.
        // The pass is over, so the last frame's areas are the ones just shown.
        let target = self
            .ctx
            .data(|data| data.get_temp::<TypeAhead>(TypeAhead::key()))
            .filter(|t| {
                !egui::Popup::is_any_open(&self.ctx)
                    && self.ctx.memory(|m| {
                        m.is_above_modal_layer(t.layer)
                            && !m.layer_ids().any(|layer| {
                                layer.order == egui::Order::Middle
                                    && layer != t.layer
                                    && m.areas().visible_last_frame(&layer)
                            })
                    })
            });
        editing
            .map(|(id, ime)| TextInput {
                caret: pixels(ime.cursor_rect),
                secret: ime.purpose == egui::IMEPurpose::Password,
                // Auto-focus continues the composition that triggered it.
                reset: (moved || ime.should_interrupt_composition)
                    && !target.is_some_and(|t| t.started && t.field == id),
                type_ahead: false,
            })
            .or_else(|| {
                target.map(|t| TextInput {
                    caret: pixels(t.caret),
                    secret: false,
                    reset: moved,
                    type_ahead: true,
                })
            })
    }

    /// One frame: lays out `draw` and returns what the device side applies.
    #[allow(clippy::cast_precision_loss)]
    pub fn run(
        &mut self,
        input: UiInput,
        events: impl IntoIterator<Item = UiEvent>,
        draw: impl FnMut(&mut egui::Ui),
    ) -> UiFrame {
        self.ran = true;
        let scale = if input.scale.is_finite() && input.scale > 0. {
            input.scale
        } else {
            1.
        };
        let ppp = scale * self.ctx.zoom_factor();
        let [width, height] = input.size;
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width as f32 / ppp, height as f32 / ppp),
            )),
            time: Some(input.time),
            focused: input.focused,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        if self.focused && !input.focused {
            // Releases the keys egui still holds: their key-up went elsewhere.
            raw.events.push(Event::WindowFocused(false));
        }
        self.focused = input.focused;
        let source = egui::Id::unique("last input was controller");
        let mut pad = self
            .ctx
            .data(|data| data.get_temp::<bool>(source))
            .unwrap_or_default();
        let mut actions = Vec::new();
        raw.events.extend(events.into_iter().filter_map(|event| {
            match &event {
                UiEvent::MusicOctave(_) | UiEvent::MediaKey(_) => return None,
                UiEvent::PadAction(action) => {
                    pad |= action.pressed;
                    actions.push(*action);
                    return None;
                }
                UiEvent::PadKey { pressed: true, .. } => pad = true,
                UiEvent::Key { pressed: true, .. } | UiEvent::PointerMoved(_) => pad = false,
                _ => {}
            }
            Some(event.into_egui(ppp))
        }));
        self.ctx.data_mut(|data| {
            data.insert_temp(source, pad);
            crate::pad::remember(data, actions);
            data.remove::<TypeAhead>(TypeAhead::key());
        });
        // Every `t!` in the pass sees the same language.
        let ctx = &self.ctx;
        let output = top_i18n::with_locale(&self.locale, || ctx.run_ui(raw, draw));
        let platform = output.platform_output;
        let ppp = output.pixels_per_point;
        let pixels = |r: egui::Rect| {
            // A cast from f32 saturates, so a rectangle left of the surface starts at 0.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let edge = |v: f32, max: u32| ((v * ppp).round() as u32).min(max);
            let (x, y) = (edge(r.min.x, width), edge(r.min.y, height));
            Rect {
                x,
                y,
                width: edge(r.max.x, width).saturating_sub(x),
                height: edge(r.max.y, height).saturating_sub(y),
            }
        };
        let text_input = self.text_input(&platform, input.focused, pixels);
        let mut clipboard = None;
        let mut clipboard_image = None;
        let mut open_urls = Vec::new();
        for command in platform.commands {
            match command {
                egui::OutputCommand::CopyText(text) => {
                    clipboard = Some(text);
                    clipboard_image = None;
                }
                egui::OutputCommand::OpenUrl(url) => open_urls.push(url),
                egui::OutputCommand::CopyImage(image) => {
                    clipboard_image = Some(image);
                    clipboard = None;
                }
                egui::OutputCommand::TextSelectionSettled(_) => {}
            }
        }
        UiFrame {
            meshes: self.ctx.tessellate(output.shapes, ppp),
            textures: output.textures_delta,
            pixels_per_point: ppp,
            clipboard,
            clipboard_image,
            cursor_icon: platform.cursor_icon,
            repaint_after: output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map_or(Duration::MAX, |root| root.repaint_delay),
            open_urls,
            text_input,
            accessibility: platform.accesskit_update,
        }
    }
}
