// SPDX-License-Identifier: MPL-2.0
//! # Tile accelerator input
//!
//! ## Overview
//!
//! The program feeds the tile accelerator in units of 32 bytes, by
//! store-queue bursts or by channel 2 DMA. The parameter formats are in
//! [`top_pvr2_format::param`]; this module holds the addresses of the three
//! input paths and the input stage of the polygon path. (official \[1] §3.4,
//! confidence high)
//!
//! [`InputState::feed`] takes one unit and returns the [`Parameter`] it
//! completes. It keeps the open list and the last global parameter, because
//! both decide how long the next vertex parameter is and what it means. The
//! stage that bins the parameters into tiles is in `ta_bin.rs`.
//!
//! ## Register map
//!
//! None here. `TA_LIST_INIT` and `TA_LIST_CONT` (`core_regs.rs`) start a frame
//! or a further pass; the owner calls [`InputState::start`] for both.
//!
//! ## Behaviour and quirks
//!
//! 1. The first polygon, modifier volume, sprite or object list set parameter
//!    after an end of list opens the list its control word names. While a list
//!    is open the field is ignored. (official \[1] §3.4.2, confidence medium)
//! 2. An end of list closes the list and raises its interrupt. On the chip the
//!    interrupt comes when the last primitive is stored; here it comes with
//!    the unit. (official \[1], confidence medium)
//! 3. An end of list without an open list does nothing. `KallistiOS` sends an
//!    empty polygon header before the end of a list without primitives, which
//!    suggests that the end alone does not count. (inferred from \[2],
//!    confidence low, U-5232)
//! 4. The user tile clip applies from the next primitive on, with or without
//!    an open list, and does not open one. (U-5232)
//! 5. The layout of a vertex follows from the last global parameter, not from
//!    its own control word. (official \[1] §3.4.3, confidence high)
//! 6. These raise the illegal parameter interrupt, and the unit is dropped: a
//!    reserved parameter type, a reserved list type, a sprite in a modifier
//!    volume list, and a vertex without a global parameter. The next unit is
//!    read as a new parameter. (the interrupt is official \[1]; which cases raise it and what follows are
//!    U-5224)
//!
//! ## Known unknowns
//!
//! U-5224 (behaviour after an illegal parameter and on overflow of the
//! object-list or parameter area) and U-5232 (what opens and closes a list).
//!
//! ## References
//!
//! See `param.rs` of `top-pvr2-format`.

use top_pvr2_format::param::{
    ListType, ParaType, Pcw, PolygonKind, TileRect, VertexKind, object_list_set_pointer,
};
use top_state::Pod;

use crate::sb::{Interrupts, error, normal};

/// Physical address of the TA FIFO polygon path.
pub const FIFO_POLYGON: u32 = 0x1000_0000;
/// Physical address of the TA FIFO YUV converter path.
pub const FIFO_YUV: u32 = 0x1080_0000;
/// Physical address of the TA FIFO direct texture path.
pub const FIFO_TEXTURE: u32 = 0x1100_0000;
/// Number of 32-bit words in one TA input unit.
pub const UNIT_WORDS: usize = 8;

/// A complete parameter. The words of an 8-word parameter are followed by
/// zeros; the `parse` functions of [`top_pvr2_format::param`] decode them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parameter {
    /// The list was closed.
    EndOfList(ListType),
    /// The user tile clip changed.
    UserTileClip(TileRect),
    /// An object list the program built, for the tiles of the rectangle.
    ObjectListSet { pointer: u32, tiles: TileRect },
    /// State for the polygon vertices that follow.
    Polygon(PolygonKind, [u32; 16]),
    /// State for the modifier volume triangles that follow.
    ModifierVolume([u32; 16]),
    /// State for the sprites that follow.
    Sprite([u32; 16]),
    /// One strip vertex, one sprite or one modifier volume triangle.
    Vertex(VertexKind, [u32; 16]),
}

/// The last global parameter of the open list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Global {
    /// None yet, or an illegal one.
    #[default]
    None = 0,
    Polygon = 1,
    ModifierVolume = 2,
    Sprite = 3,
}

/// What the TA input stage remembers between units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct InputState {
    /// The list that is open.
    #[id(1)]
    pub list: Option<ListType>,
    /// Bit `n` set: list type `n` was completed in this frame.
    #[id(2)]
    pub lists_done: u8,
    /// PCW of the last polygon or sprite global parameter.
    #[id(3)]
    pub global_pcw: u32,
    /// Current user tile clip.
    #[id(4)]
    pub user_clip: TileRect,
    /// True while the second unit of a 16-word parameter is expected.
    #[id(5)]
    pub second_half: bool,
    /// First unit of a 16-word parameter, kept until the second arrives.
    #[id(6)]
    pub held: [u32; UNIT_WORDS],
    /// Kind of the last global parameter of this list.
    #[id(7)]
    pub global: Global,
}

impl InputState {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            list: None,
            lists_done: 0,
            global_pcw: 0,
            user_clip: TileRect::blank(),
            second_half: false,
            held: [0; UNIT_WORDS],
            global: Global::None,
        }
    }
}

impl Default for InputState {
    fn default() -> Self {
        Self::blank()
    }
}

/// The interrupt that reports the end of a list, a bit of `SB_ISTNRM`.
#[must_use]
pub const fn list_done_bit(list: ListType) -> u32 {
    match list {
        ListType::Opaque => normal::OPAQUE_DONE,
        ListType::OpaqueModifierVolume => normal::OPAQUE_MODIFIER_DONE,
        ListType::Translucent => normal::TRANSLUCENT_DONE,
        ListType::TranslucentModifierVolume => normal::TRANSLUCENT_MODIFIER_DONE,
        ListType::PunchThrough => normal::PUNCH_THROUGH_DONE,
    }
}

/// A parameter whose control word makes no sense where it stands.
struct Illegal;

/// Joins the two units of a parameter.
fn join(first: &[u32; UNIT_WORDS], second: &[u32; UNIT_WORDS]) -> [u32; 16] {
    let mut words = [0; 16];
    words[..UNIT_WORDS].copy_from_slice(first);
    words[UNIT_WORDS..].copy_from_slice(second);
    words
}

impl InputState {
    /// `TA_LIST_INIT` or `TA_LIST_CONT`: closes the open list without an
    /// interrupt, drops half a parameter and lets every list come again. The
    /// user tile clip stays (U-5232).
    pub fn start(&mut self) {
        *self = Self {
            user_clip: self.user_clip,
            ..Self::default()
        };
    }

    /// Takes one unit of the polygon path. Returns the parameter it completes;
    /// `None` when it was the first half of one, or when it was dropped.
    pub fn feed(&mut self, unit: &[u32; UNIT_WORDS], irq: &mut Interrupts) -> Option<Parameter> {
        if self.second_half {
            self.second_half = false;
            let words = join(&self.held, unit);
            return Some(self.complete(words));
        }
        let result = self.first_unit(unit, irq);
        result.unwrap_or_else(|Illegal| {
            irq.raise_error(error::TA_ILLEGAL_PARAMETER);
            None
        })
    }

    fn first_unit(
        &mut self,
        unit: &[u32; UNIT_WORDS],
        irq: &mut Interrupts,
    ) -> Result<Option<Parameter>, Illegal> {
        let pcw = Pcw(unit[0]);
        let words = match pcw.para_type() {
            ParaType::EndOfList => {
                return Ok(self.list.take().map(|list| {
                    self.global = Global::None;
                    self.lists_done |= 1 << list as u8;
                    irq.raise_normal(list_done_bit(list));
                    Parameter::EndOfList(list)
                }));
            }
            ParaType::UserTileClip => {
                self.user_clip = TileRect::parse(unit);
                return Ok(Some(Parameter::UserTileClip(self.user_clip)));
            }
            ParaType::ObjectListSet => {
                self.open(pcw)?;
                return Ok(Some(Parameter::ObjectListSet {
                    pointer: object_list_set_pointer(unit),
                    tiles: TileRect::parse(unit),
                }));
            }
            ParaType::PolygonOrModifierVolume => {
                self.global = Global::None;
                if self.open(pcw)?.is_modifier_volume() {
                    self.global = Global::ModifierVolume;
                    UNIT_WORDS
                } else {
                    let kind = PolygonKind::select(pcw);
                    self.global = Global::Polygon;
                    self.global_pcw = pcw.0;
                    kind.words()
                }
            }
            ParaType::Sprite => {
                self.global = Global::None;
                if self.open(pcw)?.is_modifier_volume() {
                    return Err(Illegal);
                }
                self.global = Global::Sprite;
                self.global_pcw = pcw.0;
                UNIT_WORDS
            }
            ParaType::Vertex => self.vertex_kind().ok_or(Illegal)?.words(),
            ParaType::Reserved => return Err(Illegal),
        };
        if words > UNIT_WORDS {
            self.held = *unit;
            self.second_half = true;
            return Ok(None);
        }
        Ok(Some(self.complete(join(unit, &[0; UNIT_WORDS]))))
    }

    /// The open list, or the one `pcw` opens (quirk 1).
    fn open(&mut self, pcw: Pcw) -> Result<ListType, Illegal> {
        let list = self.list.or(pcw.list_type()).ok_or(Illegal)?;
        self.list = Some(list);
        Ok(list)
    }

    /// Layout of the vertices after the last global parameter.
    fn vertex_kind(&self) -> Option<VertexKind> {
        let pcw = Pcw(self.global_pcw);
        match self.global {
            Global::None => None,
            Global::Polygon => Some(VertexKind::select(pcw)),
            Global::ModifierVolume => Some(VertexKind::ModifierVolume),
            Global::Sprite => Some(VertexKind::select_sprite(pcw)),
        }
    }

    /// Names a complete parameter that is a global or a vertex. The state
    /// already belongs to it, so the kinds exist.
    fn complete(&self, words: [u32; 16]) -> Parameter {
        if matches!(Pcw(words[0]).para_type(), ParaType::Vertex) {
            let kind = self.vertex_kind().unwrap_or(VertexKind::P0);
            return Parameter::Vertex(kind, words);
        }
        match self.global {
            Global::ModifierVolume => Parameter::ModifierVolume(words),
            Global::Sprite => Parameter::Sprite(words),
            Global::Polygon | Global::None => {
                let kind = PolygonKind::select(Pcw(words[0]));
                Parameter::Polygon(kind, words)
            }
        }
    }
}
