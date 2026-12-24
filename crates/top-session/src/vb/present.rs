// SPDX-License-Identifier: MPL-2.0
//! The two eyes of a frame and their composition (ADR-0063 §2.4). Nothing
//! here is machine state: the options are outside the saved state and its
//! hash, and a changed one draws the picture on the screen again.

use alloc::{vec, vec::Vec};

use top_core::av::{
    Field, FieldInfo, FieldWriter, FrameSet, PixelCode, SourceId, SourceLine, SourceSpan,
    ViewWriter,
};
use top_host_api::{EnhancementClass, FrameRef, OptionDef, OptionValue, PixelFormat, Ratio};

use super::{HEIGHT, WIDTH, ratio};
use crate::video::stereo::{
    Anaglyph, EyeOrder,
    light::{LightTint, LightView, Shades, VB_LIGHT, compose},
};

/// Which eyes are shown, and how.
pub const VB_3D_KEY: &str = "vb.3d";
/// Whether the eyes change places.
pub const VB_SWAP_EYES_KEY: &str = "vb.swap_eyes";
/// The colour of the light. An anaglyph ignores it.
pub const VB_TINT_KEY: &str = "vb.tint";

/// Every option of this console. All of them apply at once.
pub const OPTION_KEYS: [&str; 3] = [VB_3D_KEY, VB_SWAP_EYES_KEY, VB_TINT_KEY];

/// The light profile that a picture was made with.
pub const LIGHT_PROFILE: &str = VB_LIGHT.id;

/// A value of an option, its label and what it means.
type Choice<T> = (&'static str, &'static str, T);

const VIEWS: [Choice<LightView>; 6] = [
    ("left", "Left eye only", LightView::Left),
    ("right", "Right eye only", LightView::Right),
    ("side-by-side", "Side by side", LightView::SideBySide),
    (
        "anaglyph-red-blue",
        "Red/blue glasses",
        LightView::Anaglyph(Anaglyph::RedBlue),
    ),
    (
        "anaglyph-red-cyan",
        "Red/cyan glasses",
        LightView::Anaglyph(Anaglyph::RedCyan),
    ),
    (
        "anaglyph-green-magenta",
        "Green/magenta glasses",
        LightView::Anaglyph(Anaglyph::GreenMagenta),
    ),
];
const ORDERS: [Choice<EyeOrder>; 2] = [
    ("off", "Off", EyeOrder::Normal),
    ("on", "On", EyeOrder::Swapped),
];
const TINTS: [Choice<LightTint>; 2] = [
    ("red", "Red", LightTint::Red),
    ("white", "White", LightTint::White),
];

fn option<T>(key: &str, label: &str, description: &str, values: &[Choice<T>]) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: None,
        values: values
            .iter()
            .map(|(key, label, _)| OptionValue {
                key: (*key).into(),
                label: (*label).into(),
            })
            .collect(),
        default: values.first().map_or("", |value| value.0).into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
    }
}

/// The options of this console, with labels in English.
#[must_use]
pub fn vb_option_schema() -> Vec<OptionDef> {
    vec![
        option(
            VB_3D_KEY,
            "3-D picture",
            "How the picture for each eye is shown. For the glasses, the red or green lens goes over your left eye.",
            &VIEWS,
        ),
        option(
            VB_SWAP_EYES_KEY,
            "Swap eyes",
            "Show the left-eye picture to the right eye and the other way round.",
            &ORDERS,
        ),
        option(
            VB_TINT_KEY,
            "Picture color",
            "The color of the picture. Pictures for colored glasses do not use it.",
            &TINTS,
        ),
    ]
}

/// Sets `to` to the choice with this value.
fn choose<T: Copy>(to: &mut Choice<T>, values: &[Choice<T>], value: &str) -> bool {
    let found = values.iter().find(|choice| choice.0 == value);
    if let Some(choice) = found {
        *to = *choice;
    }
    found.is_some()
}

const DOTS: usize = WIDTH as usize;
const ROWS: usize = HEIGHT as usize;

/// Room for the rows of one eye.
struct Eye {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Eye {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); ROWS],
            spans: vec![SourceSpan::default(); ROWS],
            codes: vec![PixelCode(0); DOTS * ROWS],
        }
    }

    fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

/// How much of an [`Eye`] a frame uses.
#[derive(Clone, Copy)]
struct Used {
    lines: usize,
    spans: usize,
    codes: usize,
}

pub(super) struct Picture {
    eyes: [Eye; 2],
    /// The frame in `eyes`.
    frame: Option<(FieldInfo, [Used; 2])>,
    view: Choice<LightView>,
    order: Choice<EyeOrder>,
    tint: Choice<LightTint>,
    shades: Shades,
    words: Vec<u32>,
    pixels: Vec<u8>,
    /// Whether `pixels` shows the frame in `eyes`.
    shown: bool,
}

impl Picture {
    pub(super) fn new() -> Self {
        Self {
            eyes: [Eye::new(), Eye::new()],
            frame: None,
            view: VIEWS[0],
            order: ORDERS[0],
            tint: TINTS[0],
            shades: VB_LIGHT.shades(),
            words: Vec::new(),
            pixels: Vec::new(),
            shown: false,
        }
    }

    /// A writer for the next frame. The last one is gone.
    pub(super) fn begin(&mut self) -> ViewWriter<'_, 2> {
        self.clear();
        let [left, right] = &mut self.eyes;
        ViewWriter::new([left.writer(), right.writer()])
    }

    /// Forget the frame.
    pub(super) const fn clear(&mut self) {
        self.frame = None;
        self.shown = false;
    }

    /// Keep what the writer took, as [`measure`] gives it.
    pub(super) const fn keep(&mut self, frame: &Taken) {
        self.frame = Some((frame.info, frame.used));
    }

    /// What is known of the kept frame.
    pub(super) fn info(&self) -> Option<FieldInfo> {
        self.frame.as_ref().map(|(info, _)| *info)
    }

    /// Compose the kept frame.
    pub(super) fn show(&mut self) {
        let Some((info, used)) = self.frame else {
            return;
        };
        let [left, right] = [(&self.eyes[0], used[0]), (&self.eyes[1], used[1])].map(
            |(
                eye,
                Used {
                    lines,
                    spans,
                    codes,
                },
            )| Field {
                info,
                source: SourceId::VbVip,
                lines: &eye.lines[..lines],
                spans: &eye.spans[..spans],
                codes: &eye.codes[..codes],
                select: &[],
            },
        );
        compose(
            [&left, &right],
            (DOTS, ROWS),
            &self.shades,
            self.view.2,
            self.order.2,
            self.tint.2,
            &mut self.words,
        );
        self.pixels.clear();
        self.pixels
            .extend(self.words.iter().flat_map(|word| word.to_ne_bytes()));
        self.shown = true;
    }

    /// Width of the composed picture, which is as wide as one eye or two.
    pub(super) const fn width(&self) -> u32 {
        match self.view.2 {
            LightView::SideBySide => 2 * WIDTH,
            LightView::Left | LightView::Right | LightView::Anaglyph(_) => WIDTH,
        }
    }

    /// Square dots (U-4135).
    pub(super) const fn aspect(&self) -> Ratio {
        ratio(self.width() as u64, HEIGHT as u64)
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        self.shown.then(|| FrameRef {
            pixels: &self.pixels,
            width: self.width(),
            height: HEIGHT,
            pitch: self.width() * 4,
            format: PixelFormat::Xrgb8888,
            aspect: self.aspect(),
            field: None,
        })
    }

    pub(super) fn value(&self, key: &str) -> Option<&'static str> {
        match key {
            VB_3D_KEY => Some(self.view.0),
            VB_SWAP_EYES_KEY => Some(self.order.0),
            VB_TINT_KEY => Some(self.tint.0),
            _ => None,
        }
    }

    /// Set an option and draw the shown frame again. False for a key or a
    /// value that does not exist.
    pub(super) fn set(&mut self, key: &str, value: &str) -> bool {
        let known = match key {
            VB_3D_KEY => choose(&mut self.view, &VIEWS, value),
            VB_SWAP_EYES_KEY => choose(&mut self.order, &ORDERS, value),
            VB_TINT_KEY => choose(&mut self.tint, &TINTS, value),
            _ => false,
        };
        if known && self.shown {
            self.show();
        }
        known
    }
}

/// A finished frame without its borrow of the arenas.
pub(super) struct Taken {
    info: FieldInfo,
    used: [Used; 2],
    /// Digest of both views, if the frame is complete.
    pub(super) digest: Option<u64>,
}

pub(super) fn measure(views: &[Field<'_>; 2]) -> Taken {
    Taken {
        info: views[0].info,
        used: views.each_ref().map(|view| Used {
            lines: view.lines.len(),
            spans: view.spans.len(),
            codes: view.codes.len(),
        }),
        digest: FrameSet::new(views)
            .filter(|set| set.info.complete)
            .and_then(|set| set.digest()),
    }
}
