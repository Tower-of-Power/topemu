// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::consts::{client_state, data_type, primitive};
use crate::objects::tests::objects;

const ARRAY: u32 = buffer::ARRAY_BUFFER;
const ELEMENT: u32 = buffer::ELEMENT_ARRAY_BUFFER;
const STATIC: u32 = buffer::STATIC_DRAW;

/// A context, its client state and its buffers.
struct Gl {
    context: Context,
    client: Client,
    objects: Objects,
}

impl Gl {
    fn new() -> Self {
        Self {
            context: Context::initial(),
            client: Client::initial(),
            objects: objects(),
        }
    }

    fn bind(&mut self, target: u32, name: u32) {
        self.objects
            .edit_buffers()
            .bind(&mut self.context, &mut self.client, target, name);
    }

    fn data(&mut self, target: u32, size: i32, data: Option<&[u8]>, usage: u32) {
        let (context, client) = (&mut self.context, &mut self.client);
        self.objects
            .edit_buffers()
            .data(context, client, target, size, data, usage);
    }

    fn sub_data(&mut self, target: u32, offset: i32, data: &[u8]) {
        let (context, client) = (&mut self.context, &mut self.client);
        self.objects
            .edit_buffers()
            .sub_data(context, client, target, offset, data);
    }

    fn error(&mut self) -> u32 {
        self.objects.assert_stored();
        self.context.get_error()
    }

    fn contents(&self, name: u32) -> &[u8] {
        self.objects.buffer_data(name).unwrap()
    }
}

/// Guest memory of four bytes at address 0.
struct Guest;

impl Memory for Guest {
    fn read(&mut self, buffer: u32, address: u32, out: &mut [u8]) -> Result<(), Fault> {
        assert_eq!(buffer, 0);
        let found = [90, 91, 92, 93];
        let found = found.get(address as usize..).ok_or(Fault)?;
        out.copy_from_slice(found.get(..out.len()).ok_or(Fault)?);
        Ok(())
    }
}

#[test]
fn names() {
    let mut gl = Gl::new();
    // A name can be used without generating it.
    gl.bind(ARRAY, 2);
    let mut names = [0; 3];
    gl.objects
        .edit_buffers()
        .generate(&mut gl.context, &mut names);
    assert_eq!(names, [1, 3, 4]);
    // Generated names have no object until they are bound.
    assert!(!gl.objects.buffers().is_buffer(1));
    assert!(gl.objects.buffers().is_buffer(2));
    gl.bind(ELEMENT, 1);
    assert!(gl.objects.buffers().is_buffer(1));
    assert!(!gl.objects.buffers().is_buffer(0));
    gl.objects
        .edit_buffers()
        .delete(&mut gl.client, &[0, 1, 99]);
    assert!(!gl.objects.buffers().is_buffer(1));
    let mut again = [0; 2];
    gl.objects
        .edit_buffers()
        .generate(&mut gl.context, &mut again);
    assert_eq!(again, [1, 5]);
    assert_eq!(gl.error(), error::NO_ERROR);
}

#[test]
fn contents() {
    let mut gl = Gl::new();
    gl.bind(ARRAY, 1);
    assert!(gl.contents(1).is_empty());
    gl.data(ARRAY, 4, Some(&[1, 2, 3, 4]), buffer::DYNAMIC_DRAW);
    assert_eq!(
        gl.objects.buffers().get(1).unwrap().usage,
        buffer::DYNAMIC_DRAW
    );
    gl.sub_data(ARRAY, 1, &[8, 9]);
    assert_eq!(gl.contents(1), [1, 8, 9, 4]);
    gl.sub_data(ARRAY, 4, &[]);
    // The other target reaches the same object.
    gl.bind(ELEMENT, 1);
    gl.data(ELEMENT, 3, None, STATIC);
    assert_eq!(gl.contents(1), [0; 3]);
    assert_eq!(gl.error(), error::NO_ERROR);
}

#[test]
fn errors_change_nothing() {
    let mut gl = Gl::new();
    gl.data(ARRAY, 1, None, STATIC);
    assert_eq!(gl.error(), error::INVALID_OPERATION);
    gl.sub_data(ELEMENT, 0, &[1]);
    assert_eq!(gl.error(), error::INVALID_OPERATION);
    gl.bind(0, 1);
    assert_eq!(gl.error(), error::INVALID_ENUM);
    assert!(!gl.objects.buffers().is_buffer(1));
    gl.bind(ARRAY, 1);
    gl.data(ARRAY, 2, Some(&[5, 6]), STATIC);
    for (code, target, size, usage) in [
        (error::INVALID_ENUM, 0, 1, STATIC),
        (error::INVALID_ENUM, ARRAY, 1, 0),
        (error::INVALID_VALUE, ARRAY, -1, STATIC),
        (error::OUT_OF_MEMORY, ARRAY, i32::MAX, STATIC),
    ] {
        gl.data(target, size, None, usage);
        assert_eq!(gl.error(), code);
        assert_eq!(gl.contents(1), [5, 6]);
    }
    let ranges: [(i32, &[u8]); 4] = [(-1, &[0]), (2, &[0]), (1, &[0, 0]), (3, &[])];
    for (offset, data) in ranges {
        gl.sub_data(ARRAY, offset, data);
        assert_eq!(gl.error(), error::INVALID_VALUE, "offset {offset}");
        assert_eq!(gl.contents(1), [5, 6]);
    }
}

#[test]
fn deleting_clears_every_binding() {
    let mut gl = Gl::new();
    gl.bind(ARRAY, 1);
    gl.bind(ELEMENT, 1);
    let (context, client) = (&mut gl.context, &mut gl.client);
    context.color_pointer(client, 4, data_type::UNSIGNED_BYTE, 0, 0);
    context.tex_coord_pointer(client, 2, data_type::BYTE, 0, 0);
    gl.bind(ARRAY, 2);
    let (context, client) = (&mut gl.context, &mut gl.client);
    context.vertex_pointer(client, 2, data_type::BYTE, 0, 0);
    gl.objects.edit_buffers().delete(&mut gl.client, &[1]);
    let client = &gl.client;
    assert_eq!((client.color.buffer, client.tex_coord[0].buffer), (0, 0));
    assert_eq!((client.vertex.buffer, client.array_buffer), (2, 2));
    assert_eq!(client.element_array_buffer, 0);
}

#[test]
fn arrays_and_indices_come_from_buffers() {
    let mut gl = Gl::new();
    gl.bind(ARRAY, 1);
    gl.data(ARRAY, 5, Some(&[0, 10, 11, 20, 21]), STATIC);
    let (context, client) = (&mut gl.context, &mut gl.client);
    context.vertex_pointer(client, 2, data_type::BYTE, 0, 1);
    context.set_client_state(client, client_state::VERTEX_ARRAY, true);
    gl.bind(ARRAY, 0);
    let (context, client) = (&mut gl.context, &mut gl.client);
    context.tex_coord_pointer(client, 2, data_type::BYTE, 0, 0);
    context.set_client_state(client, client_state::TEXTURE_COORD_ARRAY, true);
    gl.bind(ELEMENT, 2);
    gl.data(ELEMENT, 2, Some(&[1, 2]), STATIC);
    let mut memory = WithBuffers {
        objects: &gl.objects,
        guest: &mut Guest,
    };
    let kind = data_type::UNSIGNED_BYTE;
    let draw = gl
        .context
        .draw_elements(primitive::POINTS, 3, kind, 0)
        .unwrap();
    let element = draw.element(0, &gl.client, &mut memory).unwrap();
    let vertex = gl.context.vertex(&gl.client, element, &mut memory).unwrap();
    let [x, y, u, v] = [20.0_f32, 21.0, 92.0, 93.0].map(f32::to_bits);
    assert_eq!(vertex.position[..2], [x, y]);
    assert_eq!(vertex.tex_coord[0][..2], [u, v]);
    // The second index names an element past the end of the data, and there is no third.
    let element = draw.element(1, &gl.client, &mut memory).unwrap();
    assert_eq!(
        gl.context.vertex(&gl.client, element, &mut memory),
        Err(Fault)
    );
    assert_eq!(draw.element(2, &gl.client, &mut memory), Err(Fault));
    assert_eq!(memory.read(9, 0, &mut [0]), Err(Fault));
}
