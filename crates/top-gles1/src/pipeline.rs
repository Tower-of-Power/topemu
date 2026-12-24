// SPDX-License-Identifier: MPL-2.0
//! The whole of the crate as one component of a machine, with its saved state.
//!
//! The chunk `GLS1` holds the context, the client state and EGL. Textures, buffer objects and the
//! surface are in the two blocks of the driver's memory ([`crate::heap`]).
//!
//! Drawing changes a [`Framebuffer`] apart from that memory. [`Pipeline::settle`] writes it back;
//! the machine calls it before each cut that can be saved or hashed (ADR-0068 §3.2). It is the
//! end of all drawing up to there.
//!
//! A load accepts the states that commands can make and refuses the others before anything
//! changes. The table of the memory is checked together with the names and the size that the
//! chunk has for it, so a machine that writes files must ask for the check of the block
//! [`Pipeline::is_table`] names (`FileMachine::needs_block_wire`). The memory itself, which can
//! be large, needs none.

use top_state::{MemBlock, MemId, Pod, StateError, Stateful};
use top_time::Time;

use crate::client::Client;
use crate::egl::{self, NONE};
use crate::framebuffer::Framebuffer;
use crate::heap::{Kind, Table};
use crate::objects::Objects;
use crate::state::Context;

/// What a machine chooses. It is part of the machine's identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Bytes of the driver's memory, such as [`crate::limits::GRAPHICS_BYTES`].
    pub capacity: usize,
}

/// The scalars of the chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Scalars {
    #[id(1)]
    pub context: Context,
    #[id(2)]
    pub client: Client,
    #[id(3)]
    pub egl: egl::State,
}

impl Scalars {
    /// The state at power-on.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            context: Context::initial(),
            client: Client::initial(),
            egl: egl::State::initial(),
        }
    }
}

/// What the commands of OpenGL ES work on ([`Pipeline::parts`]).
pub struct Parts<'a> {
    pub context: &'a mut Context,
    pub client: &'a mut Client,
    pub objects: &'a mut Objects,
    /// Without pixels while there is no surface.
    pub framebuffer: &'a mut Framebuffer,
}

/// OpenGL ES and EGL of one machine.
pub struct Pipeline {
    config: Config,
    scalars: Scalars,
    objects: Objects,
    framebuffer: Framebuffer,
    /// Whether the memory has what the framebuffer has.
    settled: bool,
}

impl Pipeline {
    /// The state at power-on. The blocks are at `path` ([`crate::heap::Heap::new`]).
    #[must_use]
    pub fn new(path: [u8; 4], config: Config) -> Self {
        Self {
            config,
            scalars: Scalars::initial(),
            objects: Objects::new(path, config.capacity),
            framebuffer: Framebuffer::new(0, 0),
            settled: true,
        }
    }

    #[must_use]
    pub const fn context(&self) -> &Context {
        &self.scalars.context
    }

    #[must_use]
    pub const fn client(&self) -> &Client {
        &self.scalars.client
    }

    #[must_use]
    pub const fn egl(&self) -> &egl::State {
        &self.scalars.egl
    }

    #[must_use]
    pub const fn objects(&self) -> &Objects {
        &self.objects
    }

    #[must_use]
    pub const fn framebuffer(&self) -> &Framebuffer {
        &self.framebuffer
    }

    /// Everything that a command of OpenGL ES can change. The machine passes on only the
    /// commands of a program whose context is current.
    pub const fn parts(&mut self) -> Parts<'_> {
        self.settled = false;
        Parts {
            context: &mut self.scalars.context,
            client: &mut self.scalars.client,
            objects: &mut self.objects,
            framebuffer: &mut self.framebuffer,
        }
    }

    /// Make one call of EGL, and what follows from it: the state of OpenGL ES ends with its
    /// context, and a new surface or a new size has new buffers.
    pub fn call_egl<T>(
        &mut self,
        call: impl FnOnce(&mut egl::State, &mut Context, &mut Objects) -> T,
    ) -> T {
        let Scalars {
            context,
            client,
            egl,
        } = &mut self.scalars;
        let before = *egl;
        let result = call(egl, context, &mut self.objects);
        if egl.context.name != before.context.name {
            *context = Context::initial();
            *client = Client::initial();
        }
        let shape = |egl: &egl::State| match egl.surface.object.name {
            NONE => (NONE, [0, 0]),
            name => (name, [egl.surface.width, egl.surface.height]),
        };
        let (name, [width, height]) = shape(egl);
        if (name, [width, height]) != shape(&before) {
            self.framebuffer = Framebuffer::new(width, height);
        }
        self.settled = false;
        result
    }

    /// Write the framebuffer to the memory of the surface, so that the state is whole.
    pub fn settle(&mut self) {
        if !self.settled {
            // Without a surface there is nothing to write.
            let _ = self.framebuffer.settle(&mut self.objects.heap);
            self.settled = true;
        }
    }

    /// Whether this is the block of the table, whose wire has to be checked on a load.
    #[must_use]
    pub fn is_table(&self, id: MemId) -> bool {
        let [_, table] = self.objects.blocks();
        table.id() == id
    }
}

impl Scalars {
    /// Whether the memory that this table describes goes with the chunk: the surface of EGL, and
    /// an object for each name that is bound.
    fn fits(&self, table: Table) -> bool {
        let surface = &self.egl.surface;
        let wanted = (surface.object.name != NONE).then_some([surface.width, surface.height]);
        let held = table.find(Kind::Surface);
        if held.map(|(_, record)| [record.info[0], record.info[1]]) != wanted {
            return false;
        }
        let has = |kind: Kind, name: u32| {
            name == 0
                || table
                    .records()
                    .any(|(_, record)| (record.kind, record.name) == (kind, name))
        };
        let client = &self.client;
        let arrays = [
            &client.vertex,
            &client.normal,
            &client.color,
            &client.point_size,
        ];
        let arrays = arrays.into_iter().chain(&client.tex_coord);
        let mut buffers = arrays
            .map(|array| array.buffer)
            .chain([client.array_buffer, client.element_array_buffer]);
        buffers.all(|name| has(Kind::Buffer, name))
            && self
                .context
                .units
                .iter()
                .all(|unit| has(Kind::Texture, unit.binding))
    }
}

impl Stateful for Pipeline {
    type Scalars = Scalars;
    type Config = Config;

    const CHUNK: [u8; 4] = *b"GLS1";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        debug_assert!(self.settled, "a state is saved before drawing has settled");
        *out = self.scalars;
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.scalars = *src;
        // The table was checked before it was loaded.
        let loaded = self.objects.reload();
        debug_assert!(loaded.is_ok(), "a table that was not checked");
        self.framebuffer =
            Framebuffer::load(&self.objects.heap).unwrap_or_else(|| Framebuffer::new(0, 0));
        self.settled = true;
    }

    fn validate(scalars: &Scalars, _: &Config) -> Result<(), StateError> {
        let Scalars {
            context,
            client,
            egl,
        } = scalars;
        if egl.is_possible() && context.is_possible() && context.takes_client(client) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        scalars: &Scalars,
        _cut: Time,
    ) -> Result<(), StateError> {
        if !self.is_table(id) {
            return Ok(());
        }
        Objects::check(wire, self.config.capacity)?;
        let table = Table::new(wire).ok_or(StateError::Layout)?;
        if scalars.fits(table) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        self.objects.blocks().into_iter().for_each(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        self.objects.blocks_mut().into_iter().for_each(f);
    }
}

#[cfg(test)]
mod tests;
