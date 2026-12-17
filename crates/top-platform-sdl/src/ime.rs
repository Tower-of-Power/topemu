// SPDX-License-Identifier: MPL-2.0
#![allow(unsafe_code)]
use std::{io, ptr};

use sdl3::video::Window;
use sdl3_sys::everything::{
    SDL_ClearComposition, SDL_CreateProperties, SDL_DestroyProperties,
    SDL_HasScreenKeyboardSupport, SDL_PROP_TEXTINPUT_AUTOCORRECT_BOOLEAN,
    SDL_PROP_TEXTINPUT_TYPE_NUMBER, SDL_Rect, SDL_SetBooleanProperty, SDL_SetNumberProperty,
    SDL_SetTextInputArea, SDL_StartTextInput, SDL_StartTextInputWithProperties, SDL_StopTextInput,
    SDL_TEXTINPUT_TYPE_TEXT_PASSWORD_HIDDEN, SDL_TextInputActive, SDL_TextInputType,
};
use top_gfx::Rect;
use top_ui::TextInput;

/// Convert the physical-pixel caret to SDL's window coordinates. The
/// insertion point is the caret's left edge, so its offset is zero.
#[must_use]
pub fn text_input_area(caret: Rect, pixel_density: f32) -> (SDL_Rect, i32) {
    let density = if pixel_density.is_finite() && pixel_density > 0. {
        f64::from(pixel_density)
    } else {
        1.
    };
    #[allow(clippy::cast_possible_truncation)]
    let edge = |n: u32| (f64::from(n) / density).round() as i32;
    let (x, y) = (edge(caret.x), edge(caret.y));
    (
        SDL_Rect {
            x,
            y,
            w: (edge(caret.x.saturating_add(caret.width)) - x).max(i32::from(caret.width != 0)),
            h: (edge(caret.y.saturating_add(caret.height)) - y).max(i32::from(caret.height != 0)),
        },
        0,
    )
}

/// The SDL text-input calls `Ime` makes. Under the `dummy` video driver SDL
/// keeps no input method, so neither a cleared composition nor the input
/// type can be read back from SDL, and the pixel density is always 1. The
/// unit tests below record these calls instead.
trait TextInputDevice {
    fn active(&self) -> bool;
    /// Starting text input raises an on-screen keyboard (Steam Deck through
    /// `SDL_ENABLE_STEAM_SCREEN_KEYBOARD`, Android, consoles).
    fn screen_keyboard(&self) -> bool;
    fn pixel_density(&self) -> f32;
    /// `None` starts plain text input.
    fn start(&mut self, kind: Option<SDL_TextInputType>) -> io::Result<()>;
    fn stop(&mut self) -> io::Result<()>;
    fn clear_composition(&mut self) -> io::Result<()>;
    fn set_area(&mut self, area: SDL_Rect, cursor: i32) -> io::Result<()>;
}

struct SdlTextInput<'a>(&'a Window);

// SAFETY (every method): each call borrows the live SDL window on its main
// thread. SDL copies the rectangle and the start properties.
impl TextInputDevice for SdlTextInput<'_> {
    fn active(&self) -> bool {
        unsafe { SDL_TextInputActive(self.0.raw()) }
    }
    fn screen_keyboard(&self) -> bool {
        unsafe { SDL_HasScreenKeyboardSupport() }
    }
    fn pixel_density(&self) -> f32 {
        self.0.pixel_density()
    }
    fn start(&mut self, kind: Option<SDL_TextInputType>) -> io::Result<()> {
        let raw = self.0.raw();
        let Some(kind) = kind else {
            return super::sdl_ok(unsafe { SDL_StartTextInput(raw) });
        };
        unsafe {
            let properties = SDL_CreateProperties();
            super::sdl_ok(properties.0 != 0)?;
            let started = SDL_SetNumberProperty(
                properties,
                SDL_PROP_TEXTINPUT_TYPE_NUMBER,
                i64::from(kind.0),
            ) && SDL_SetBooleanProperty(
                properties,
                SDL_PROP_TEXTINPUT_AUTOCORRECT_BOOLEAN,
                false,
            ) && SDL_StartTextInputWithProperties(raw, properties);
            let result = super::sdl_ok(started);
            SDL_DestroyProperties(properties);
            result
        }
    }
    fn stop(&mut self) -> io::Result<()> {
        super::sdl_ok(unsafe { SDL_StopTextInput(self.0.raw()) })
    }
    fn clear_composition(&mut self) -> io::Result<()> {
        super::sdl_ok(unsafe { SDL_ClearComposition(self.0.raw()) })
    }
    fn set_area(&mut self, area: SDL_Rect, cursor: i32) -> io::Result<()> {
        super::sdl_ok(unsafe { SDL_SetTextInputArea(self.0.raw(), ptr::from_ref(&area), cursor) })
    }
}

#[derive(Default)]
pub(crate) struct Ime {
    secret: Option<bool>,
    area: Option<(SDL_Rect, i32)>,
}
impl Ime {
    pub fn apply(&mut self, window: &Window, input: Option<TextInput>) -> io::Result<()> {
        self.apply_to(&mut SdlTextInput(window), input)
    }

    fn apply_to(
        &mut self,
        device: &mut impl TextInputDevice,
        input: Option<TextInput>,
    ) -> io::Result<()> {
        let active = device.active();
        // Type-to-search must not cover the list with a keyboard nobody
        // asked for; there it waits until a field takes the focus.
        let input = input.filter(|i| !(i.type_ahead && device.screen_keyboard()));
        let Some(input) = input else {
            if active {
                device.stop()?;
            }
            self.secret = None;
            self.area = None;
            return Ok(());
        };
        if input.reset {
            device.clear_composition()?;
        }
        if !active || self.secret != Some(input.secret) {
            if active {
                device.stop()?;
            }
            self.area = None;
            device.start(
                input
                    .secret
                    .then_some(SDL_TEXTINPUT_TYPE_TEXT_PASSWORD_HIDDEN),
            )?;
            self.secret = Some(input.secret);
        }
        let area = text_input_area(input.caret, device.pixel_density());
        if self.area != Some(area) {
            device.set_area(area.0, area.1)?;
            self.area = Some(area);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Ime, Rect, SDL_Rect, SDL_TEXTINPUT_TYPE_TEXT_PASSWORD_HIDDEN, SDL_TextInputType, TextInput,
        TextInputDevice, io,
    };

    #[derive(Debug, PartialEq)]
    enum Call {
        Start(Option<SDL_TextInputType>),
        Stop,
        Clear,
        Area([i32; 5]),
    }

    struct Recording {
        active: bool,
        keyboard: bool,
        density: f32,
        calls: Vec<Call>,
    }
    impl TextInputDevice for Recording {
        fn active(&self) -> bool {
            self.active
        }
        fn screen_keyboard(&self) -> bool {
            self.keyboard
        }
        fn pixel_density(&self) -> f32 {
            self.density
        }
        fn start(&mut self, kind: Option<SDL_TextInputType>) -> io::Result<()> {
            self.active = true;
            self.calls.push(Call::Start(kind));
            Ok(())
        }
        fn stop(&mut self) -> io::Result<()> {
            self.active = false;
            self.calls.push(Call::Stop);
            Ok(())
        }
        fn clear_composition(&mut self) -> io::Result<()> {
            self.calls.push(Call::Clear);
            Ok(())
        }
        fn set_area(&mut self, a: SDL_Rect, cursor: i32) -> io::Result<()> {
            self.calls.push(Call::Area([a.x, a.y, a.w, a.h, cursor]));
            Ok(())
        }
    }

    fn field(secret: bool, reset: bool) -> TextInput {
        TextInput {
            caret: Rect {
                x: 15,
                y: 9,
                width: 3,
                height: 15,
            },
            secret,
            reset,
            type_ahead: false,
        }
    }

    fn run(ime: &mut Ime, device: &mut Recording, input: Option<TextInput>) -> Vec<Call> {
        ime.apply_to(device, input).unwrap();
        std::mem::take(&mut device.calls)
    }

    /// Q41: `reset` clears the open composition, `secret` asks for SDL's
    /// hidden-password input type, and the area uses the window's density.
    #[test]
    fn reset_secret_and_density_reach_sdl() {
        let mut ime = Ime::default();
        let mut device = Recording {
            active: false,
            keyboard: false,
            density: 2.,
            calls: Vec::new(),
        };
        let area = Call::Area([8, 5, 1, 7, 0]);
        assert_eq!(
            run(&mut ime, &mut device, Some(field(false, true))),
            [Call::Clear, Call::Start(None), area]
        );
        assert!(run(&mut ime, &mut device, Some(field(false, false))).is_empty());
        assert_eq!(
            run(&mut ime, &mut device, Some(field(false, true))),
            [Call::Clear]
        );
        assert_eq!(
            run(&mut ime, &mut device, Some(field(true, true))),
            [
                Call::Clear,
                Call::Stop,
                Call::Start(Some(SDL_TEXTINPUT_TYPE_TEXT_PASSWORD_HIDDEN)),
                Call::Area([8, 5, 1, 7, 0]),
            ]
        );
        device.active = false;
        assert_eq!(
            run(&mut ime, &mut device, Some(field(true, false))),
            [
                Call::Start(Some(SDL_TEXTINPUT_TYPE_TEXT_PASSWORD_HIDDEN)),
                Call::Area([8, 5, 1, 7, 0]),
            ]
        );
        assert_eq!(run(&mut ime, &mut device, None), [Call::Stop]);
        assert!(run(&mut ime, &mut device, None).is_empty());
    }

    /// Type-to-search starts text input on a desktop, so the first composed
    /// character arrives, but never raises an on-screen keyboard. A field
    /// that takes the focus still does.
    #[test]
    fn type_ahead_never_raises_a_screen_keyboard() {
        let waiting = TextInput {
            type_ahead: true,
            ..field(false, false)
        };
        let area = Call::Area([15, 9, 3, 15, 0]);
        let mut ime = Ime::default();
        let mut desktop = Recording {
            active: false,
            keyboard: false,
            density: 1.,
            calls: Vec::new(),
        };
        assert_eq!(
            run(&mut ime, &mut desktop, Some(waiting)),
            [Call::Start(None), area]
        );
        // The filter takes the focus inside the open composition.
        assert!(run(&mut ime, &mut desktop, Some(field(false, false))).is_empty());

        let mut ime = Ime::default();
        let mut deck = Recording {
            active: false,
            keyboard: true,
            density: 1.,
            calls: Vec::new(),
        };
        assert!(run(&mut ime, &mut deck, Some(waiting)).is_empty());
        assert_eq!(
            run(&mut ime, &mut deck, Some(field(false, false))),
            [Call::Start(None), Call::Area([15, 9, 3, 15, 0])]
        );
        assert_eq!(run(&mut ime, &mut deck, Some(waiting)), [Call::Stop]);
    }
}
