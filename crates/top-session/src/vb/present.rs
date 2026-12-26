// SPDX-License-Identifier: MPL-2.0
//! The two eyes of a frame and their composition (ADR-0063 §2.4). Nothing
//! here is machine state: the options are outside the saved state and its
//! hash, and a changed one draws the picture on the screen again.

use alloc::{vec, vec::Vec};

use top_core::av::{
    Field, FieldInfo, FieldWriter, FrameSet, PixelCode, SourceId, SourceLine, SourceSpan, ViewId,
    ViewWriter,
};
use top_host_api::{
    EnhancementClass, FrameRef, Line, OptionDef, OptionValue, PixelFormat, Ratio, Time,
};

use super::{
    HEIGHT, WIDTH,
    colour::{Colours, Scheme},
    colour_pack::ColourPack,
    ratio,
};
use crate::video::stereo::{
    Anaglyph, EyeOrder,
    light::{LightTint, LightView, Shades, VB_LIGHT, compose, join},
};

/// Which eyes are shown, and how.
pub const VB_3D_KEY: &str = "vb.3d";
/// Whether the eyes change places.
pub const VB_SWAP_EYES_KEY: &str = "vb.swap_eyes";
/// The colours of the picture. An anaglyph ignores red and white.
pub const VB_TINT_KEY: &str = "vb.tint";
/// Whether the colours go by what drew each dot. They show what the console
/// does not, so this is informed presentation.
pub const VB_AUTO_COLOUR_KEY: &str = "vb.auto_colour";
/// Whether a colour pack is used if the session was given one. Informed
/// presentation too, while there is one.
pub const VB_PACKS_KEY: &str = "vb.packs";

/// Every option of this console. All of them apply at once.
pub const OPTION_KEYS: [&str; 5] = [
    VB_3D_KEY,
    VB_SWAP_EYES_KEY,
    VB_TINT_KEY,
    VB_AUTO_COLOUR_KEY,
    VB_PACKS_KEY,
];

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

/// The colours of the picture.
#[derive(Clone, Copy)]
enum Tint {
    /// One colour.
    Light(LightTint),
    Scheme(Scheme),
}

const TINTS: [Choice<Tint>; 8] = [
    ("red", "Red", Tint::Light(LightTint::Red)),
    ("white", "White", Tint::Light(LightTint::White)),
    (
        "blue-pink-yellow",
        "Blue, pink and yellow",
        Tint::Scheme(Scheme::Levels([0x0a_1030, 0x2f_5fd0, 0xf0_609a, 0xff_e27a])),
    ),
    (
        "green-orange-cream",
        "Green, orange and cream",
        Tint::Scheme(Scheme::Levels([0x06_180f, 0x2c_7a4b, 0xef_8a3c, 0xff_f1cf])),
    ),
    (
        "purple-teal-gold",
        "Purple, teal and gold",
        Tint::Scheme(Scheme::Levels([0x12_0a1e, 0x7a_3fb0, 0x2a_b3a6, 0xff_d166])),
    ),
    (
        "shades-blue",
        "Shades of blue",
        Tint::Scheme(Scheme::Gradient([
            0x02_040c, 0x0d_2a5c, 0x24_67ad, 0x7f_bce6, 0xf2_faff,
        ])),
    ),
    (
        "shades-green",
        "Shades of green",
        Tint::Scheme(Scheme::Gradient([
            0x03_0a04, 0x12_401f, 0x2f_8048, 0x94_c769, 0xf6_fbe0,
        ])),
    ),
    (
        "shades-amber",
        "Shades of amber",
        Tint::Scheme(Scheme::Gradient([
            0x0a_0400, 0x4a_1c06, 0xa6_500f, 0xed_a53a, 0xff_f3cf,
        ])),
    ),
];
const SWITCH: [Choice<bool>; 2] = [("off", "Off", false), ("on", "On", true)];
/// The same, on by default.
const SWITCH_ON: [Choice<bool>; 2] = [SWITCH[1], SWITCH[0]];
/// What automatic colours fall back on for the rows of [`Colours::paint`].
const PLAIN: Scheme = Scheme::Levels([0; 4]);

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
            "The colors of the picture. Pictures for colored glasses do not use red and white.",
            &TINTS,
        ),
        OptionDef {
            enhancement: Some(EnhancementClass::InformedPresentation),
            ..option(
                VB_AUTO_COLOUR_KEY,
                "Automatic colors",
                "Color the picture by its parts: backgrounds by distance, characters by the palette the game gives them. The console shows one color only.",
                &SWITCH,
            )
        },
        OptionDef {
            enhancement: Some(EnhancementClass::InformedPresentation),
            ..option(
                VB_PACKS_KEY,
                "Color pack",
                "Use your VBoyColor pack for this game, if you have one. Parts it does not color get automatic colors.",
                &SWITCH_ON,
            )
        },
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
    projected: Vec<Line>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Eye {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); ROWS],
            projected: Vec::with_capacity(ROWS),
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
    tint: Choice<Tint>,
    automatic: Choice<bool>,
    packs: Choice<bool>,
    colours: Colours,
    painted: [Vec<u32>; 2],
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
            automatic: SWITCH[0],
            packs: SWITCH_ON[0],
            colours: Colours::new(),
            painted: [Vec::new(), Vec::new()],
            shades: VB_LIGHT.shades(),
            words: Vec::new(),
            pixels: Vec::new(),
            shown: false,
        }
    }

    /// A writer for the next frame, and what takes its colours. The last one
    /// is gone.
    pub(super) fn begin(&mut self) -> (ViewWriter<'_, 2>, &mut Colours) {
        self.clear();
        self.colours.begin();
        let [left, right] = &mut self.eyes;
        let writer = ViewWriter::new([left.writer(), right.writer()]);
        (writer, &mut self.colours)
    }

    /// Whether a run has to say what drew each dot.
    pub(super) const fn wants_origins(&self) -> bool {
        self.automatic.2 || self.packs.2 && self.colours.has_pack()
    }

    /// Use a pack, or none.
    pub(super) fn use_pack(&mut self, pack: Option<ColourPack>) {
        self.colours.use_pack(pack);
        if self.shown {
            self.show();
        }
    }

    /// The console was switched on again.
    pub(super) fn power_on(&mut self) {
        self.colours.power_on();
    }

    /// Forget the frame.
    pub(super) const fn clear(&mut self) {
        self.frame = None;
        self.shown = false;
    }

    /// Keep what the writer took, as [`measure`] gives it.
    pub(super) fn keep(&mut self, frame: &Taken) {
        for (eye, used) in self.eyes.iter_mut().zip(frame.used) {
            eye.projected.clear();
            eye.projected
                .extend(eye.lines[..used.lines].iter().map(|line| Line {
                    source: top_host_api::SourceId(SourceId::VbVip as u32),
                    raster: line.raster,
                    origin: Time::pcfx(line.origin),
                    spans: line.first_span..line.first_span + line.span_count,
                }));
        }
        self.frame = Some((frame.info, frame.used));
        self.colours.survey();
    }

    /// One eye of the kept frame, before composition or colour correction.
    pub(super) fn field(&self, view: ViewId) -> Option<top_host_api::Field<'_>> {
        let (info, used) = self.frame?;
        let index = usize::from(view.0);
        let eye = self.eyes.get(index)?;
        Some(top_host_api::Field {
            info: top_host_api::FieldInfo {
                index: info.index,
                start: Time::pcfx(info.start),
                end: Time::pcfx(info.end),
                parity: info.parity,
                aligned: info.aligned,
                start_cut: info.start_cut,
                complete: info.complete,
                standard: info.standard,
                aperture: info.aperture,
            },
            lines: &eye.projected,
            spans: &eye.spans[..used[index].spans],
            codes: &eye.codes[..used[index].codes],
            select: &[],
        })
    }

    /// Compose the kept frame.
    pub(super) fn show(&mut self) {
        let Some((info, used)) = self.frame else {
            return;
        };
        if !self.show_coloured() {
            self.show_light(info, used);
        }
        self.pixels.clear();
        self.pixels
            .extend(self.words.iter().flat_map(|word| word.to_ne_bytes()));
        self.shown = true;
    }

    /// Compose the frame in more than one colour. False if that is not asked
    /// for, or the run did not bring what it takes.
    fn show_coloured(&mut self) -> bool {
        let traced = self.wants_origins() && self.colours.traced();
        // What a pack leaves keeps a chosen palette, unless automatic colours
        // are on. In one colour it would not match the pack.
        let (scheme, automatic) = match &self.tint.2 {
            _ if traced && self.automatic.2 => (&PLAIN, true),
            Tint::Scheme(scheme) if self.colours.ready() => (scheme, false),
            _ if traced => (&PLAIN, true),
            _ => return false,
        };
        let [left, right] = &mut self.painted;
        let (colours, shades) = (&self.colours, &self.shades);
        colours.paint(None, scheme, automatic, shades, left);
        colours.paint(Some(left.as_slice()), scheme, automatic, shades, right);
        join(
            [left, right],
            DOTS,
            self.view.2,
            self.order.2,
            &mut self.words,
        );
        true
    }

    /// Compose the frame as light of one colour.
    fn show_light(&mut self, info: FieldInfo, used: [Used; 2]) {
        let tint = match self.tint.2 {
            Tint::Light(tint) => tint,
            Tint::Scheme(_) => LightTint::White,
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
            tint,
            &mut self.words,
        );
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
            VB_AUTO_COLOUR_KEY => Some(self.automatic.0),
            VB_PACKS_KEY => Some(self.packs.0),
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
            VB_AUTO_COLOUR_KEY => choose(&mut self.automatic, &SWITCH, value),
            VB_PACKS_KEY => choose(&mut self.packs, &SWITCH_ON, value),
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
