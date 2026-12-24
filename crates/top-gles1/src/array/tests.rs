// SPDX-License-Identifier: MPL-2.0
use super::*;

const BASE: u32 = 0x1000;
const BUFFER: u32 = 7;

/// Guest memory at [`BASE`], and the contents of buffer object [`BUFFER`].
struct Fixture<'a> {
    guest: &'a [u8],
    object: &'a [u8],
}

impl Memory for Fixture<'_> {
    fn read(&mut self, buffer: u32, address: u32, out: &mut [u8]) -> Result<(), Fault> {
        let (bytes, start) = match buffer {
            0 => (self.guest, address.checked_sub(BASE).ok_or(Fault)?),
            BUFFER => (self.object, address),
            _ => return Err(Fault),
        };
        let start = start as usize;
        let found = bytes.get(start..start + out.len()).ok_or(Fault)?;
        out.copy_from_slice(found);
        Ok(())
    }
}

fn f(x: f32) -> F {
    x.to_bits()
}

/// Read element `index` with the arrays that `set` prepares.
fn read(
    guest: &[u8],
    object: &[u8],
    index: u32,
    set: impl FnOnce(&mut Context, &mut Client),
) -> Result<Vertex, Fault> {
    let (mut context, mut client) = (Context::initial(), Client::initial());
    set(&mut context, &mut client);
    assert_eq!(context.get_error(), error::NO_ERROR);
    context.vertex(&client, index, &mut Fixture { guest, object })
}

/// The bytes of 5, -2, 3, -4 in a signed type, as every such type has them.
fn sample(kind: u32) -> ([u8; 16], usize) {
    let mut bytes = [0; 16];
    let width = component_size(kind) as usize;
    for (out, value) in bytes.chunks_mut(width).zip([5_i32, -2, 3, -4]) {
        let word = match kind {
            data_type::FIXED => (value * 0x1_0000).to_le_bytes(),
            data_type::FLOAT => from_int(value).to_le_bytes(),
            _ => value.to_le_bytes(),
        };
        out.copy_from_slice(&word[..width]);
    }
    (bytes, width)
}

#[test]
fn coordinates_of_every_type_and_size() {
    for kind in SIGNED {
        let (bytes, _) = sample(kind);
        for (size, want) in [
            (2, [5.0, -2.0, 0.0, 1.0]),
            (3, [5.0, -2.0, 3.0, 1.0]),
            (4, [5.0, -2.0, 3.0, -4.0]),
        ] {
            let vertex = read(&bytes, &[], 0, |c, client| {
                c.vertex_pointer(client, size, kind, 0, BASE);
                c.set_client_state(client, client_state::VERTEX_ARRAY, true);
                c.client_active_texture(TEXTURE0 + 1);
                c.tex_coord_pointer(client, size, kind, 0, BASE);
                c.set_client_state(client, client_state::TEXTURE_COORD_ARRAY, true);
            })
            .unwrap();
            assert_eq!(vertex.position, want.map(f), "{kind:#x} {size}");
            assert_eq!(vertex.tex_coord[1], want.map(f), "{kind:#x} {size}");
            assert_eq!(vertex.tex_coord[0], [0.0, 0.0, 0.0, 1.0].map(f));
        }
    }
}

// Table 2.7.
#[test]
fn normals_of_every_type() {
    let normal = |kind, bytes: &[u8]| {
        read(bytes, &[], 0, |c, client| {
            c.normal_pointer(client, kind, 0, BASE);
            c.set_client_state(client, client_state::NORMAL_ARRAY, true);
        })
        .unwrap()
        .normal
    };
    // The ends of the integer types are exactly 1 and -1; zero is not zero.
    let zero = 0x3B80_8081; // 1 / 255
    assert_eq!(
        normal(data_type::BYTE, &[0x7F, 0x80, 0]),
        [f(1.0), f(-1.0), zero]
    );
    let zero = 0x3780_0080; // 1 / 65535
    assert_eq!(
        normal(data_type::SHORT, &[0xFF, 0x7F, 0, 0x80, 0, 0]),
        [f(1.0), f(-1.0), zero]
    );
    for kind in [data_type::FIXED, data_type::FLOAT] {
        assert_eq!(normal(kind, &sample(kind).0), [5.0, -2.0, 3.0].map(f));
    }
}

#[test]
fn colours_and_point_sizes_of_every_type() {
    let color = |kind, bytes: &[u8]| {
        read(bytes, &[], 0, |c, client| {
            c.color_pointer(client, 4, kind, 0, BASE);
            c.set_client_state(client, client_state::COLOR_ARRAY, true);
        })
        .unwrap()
        .color
    };
    assert_eq!(
        color(data_type::UNSIGNED_BYTE, &[0, 51, 102, 255]),
        [0.0, 0.2, 0.4, 1.0].map(f)
    );
    for kind in [data_type::FIXED, data_type::FLOAT] {
        let bytes = sample(kind).0;
        assert_eq!(color(kind, &bytes), [5.0, -2.0, 3.0, -4.0].map(f));
        let vertex = read(&bytes, &[], 0, |c, client| {
            c.point_size_pointer(client, kind, 0, BASE);
            c.set_client_state(client, client_state::POINT_SIZE_ARRAY_OES, true);
        });
        assert_eq!(vertex.unwrap().point_size, f(5.0));
    }
}

#[test]
fn strides_and_unaligned_addresses() {
    let bytes = [0xEE, 1, 0, 2, 0, 3, 0, 4, 0, 5, 0];
    let position = |stride, index| {
        read(&bytes, &[], index, |c, client| {
            c.vertex_pointer(client, 2, data_type::SHORT, stride, BASE + 1);
            c.set_client_state(client, client_state::VERTEX_ARRAY, true);
        })
        .map(|vertex| [vertex.position[0], vertex.position[1]])
    };
    assert_eq!(position(0, 1), Ok([f(3.0), f(4.0)]));
    assert_eq!(position(2, 1), Ok([f(2.0), f(3.0)]));
    assert_eq!(position(6, 1), Ok([f(4.0), f(5.0)]));
    assert_eq!(position(0, 2), Err(Fault));
}

#[test]
fn disabled_arrays_leave_current_values() {
    let vertex = read(&[], &[], 0, |c, _| {
        c.color([0.25, 0.5, 0.75, 1.0].map(f));
        c.normal([1.0, 0.0, 0.0].map(f));
        c.multi_tex_coord(TEXTURE0, [1.0, 2.0, 3.0, 4.0].map(f));
        c.point_size(f(3.0));
    })
    .unwrap();
    assert_eq!(vertex.color, [0.25, 0.5, 0.75, 1.0].map(f));
    assert_eq!(vertex.normal, [1.0, 0.0, 0.0].map(f));
    assert_eq!(vertex.tex_coord[0], [1.0, 2.0, 3.0, 4.0].map(f));
    assert_eq!(vertex.point_size, f(3.0));
}

// §2.9.1: the pointer command keeps the binding of its own moment.
#[test]
fn an_array_keeps_its_buffer() {
    let vertex = read(&[9, 9], &[0, 0, 0, 6, 7], 0, |c, client| {
        client.array_buffer = BUFFER;
        c.vertex_pointer(client, 2, data_type::BYTE, 0, 3);
        client.array_buffer = 0;
        c.tex_coord_pointer(client, 2, data_type::BYTE, 0, BASE);
        c.set_client_state(client, client_state::VERTEX_ARRAY, true);
        c.set_client_state(client, client_state::TEXTURE_COORD_ARRAY, true);
    })
    .unwrap();
    assert_eq!(vertex.position, [6.0, 7.0, 0.0, 1.0].map(f));
    assert_eq!(vertex.tex_coord[0], [9.0, 9.0, 0.0, 1.0].map(f));
}

#[test]
fn pointer_errors() {
    type Call = fn(&mut Context, &mut Client, u32, u32);
    let bad = data_type::UNSIGNED_SHORT;
    let float = data_type::FLOAT;
    let calls: [(u32, Call); 13] = [
        (error::INVALID_ENUM, |c, k, bad, _| {
            c.vertex_pointer(k, 2, bad, 0, 1);
        }),
        (error::INVALID_ENUM, |c, k, bad, _| {
            c.normal_pointer(k, bad, 0, 1);
        }),
        (error::INVALID_ENUM, |c, k, bad, _| {
            c.color_pointer(k, 4, bad, 0, 1);
        }),
        (error::INVALID_ENUM, |c, k, bad, _| {
            c.tex_coord_pointer(k, 2, bad, 0, 1);
        }),
        (error::INVALID_ENUM, |c, k, bad, _| {
            c.point_size_pointer(k, bad, 0, 1);
        }),
        (error::INVALID_ENUM, |c, k, _, _| {
            c.point_size_pointer(k, data_type::UNSIGNED_BYTE, 0, 1);
        }),
        (error::INVALID_ENUM, |c, k, _, _| {
            c.vertex_pointer(k, 2, data_type::UNSIGNED_BYTE, 0, 1);
        }),
        (error::INVALID_VALUE, |c, k, _, float| {
            c.vertex_pointer(k, 1, float, 0, 1);
        }),
        (error::INVALID_VALUE, |c, k, _, float| {
            c.vertex_pointer(k, 5, float, 0, 1);
        }),
        (error::INVALID_VALUE, |c, k, _, float| {
            c.color_pointer(k, 3, float, 0, 1);
        }),
        (error::INVALID_VALUE, |c, k, _, float| {
            c.tex_coord_pointer(k, 1, float, 0, 1);
        }),
        (error::INVALID_VALUE, |c, k, _, float| {
            c.normal_pointer(k, float, -1, 1);
        }),
        (error::INVALID_ENUM, |c, k, bad, _| {
            c.set_client_state(k, bad, true);
        }),
    ];
    for (i, (code, call)) in calls.iter().enumerate() {
        let (mut context, mut client) = (Context::initial(), Client::initial());
        call(&mut context, &mut client, bad, float);
        assert_eq!(context.get_error(), *code, "call {i}");
        assert_eq!(client, Client::initial(), "call {i}");
    }
}

#[test]
fn a_pointer_command_keeps_the_enable() {
    let (mut context, mut client) = (Context::initial(), Client::initial());
    context.set_client_state(&mut client, client_state::NORMAL_ARRAY, true);
    context.normal_pointer(&mut client, data_type::BYTE, 8, BASE);
    assert!(client.normal.enabled);
    assert_eq!((client.normal.stride, client.normal.pointer), (8, BASE));
    context.set_client_state(&mut client, client_state::NORMAL_ARRAY, false);
    assert!(!client.normal.enabled);
}

#[test]
fn elements_of_a_draw() {
    let mut context = Context::initial();
    let mut client = Client::initial();
    let object = [0, 0, 0x34, 0x12];
    let mut memory = Fixture {
        guest: &[3, 1, 0xFF],
        object: &object,
    };
    let draw = context.draw_arrays(primitive::TRIANGLES, 10, 3).unwrap();
    assert_eq!((draw.mode, draw.count), (primitive::TRIANGLES, 3));
    assert_eq!(draw.element(2, &client, &mut memory), Ok(12));
    let draw = context
        .draw_elements(primitive::POINTS, 3, data_type::UNSIGNED_BYTE, BASE)
        .unwrap();
    let elements = [0, 1, 2, 3].map(|n| draw.element(n, &client, &mut memory));
    assert_eq!(elements, [Ok(3), Ok(1), Ok(255), Err(Fault)]);
    // With an element buffer bound, the address is an offset into it.
    client.element_array_buffer = BUFFER;
    let draw = context
        .draw_elements(primitive::POINTS, 1, data_type::UNSIGNED_SHORT, 2)
        .unwrap();
    assert_eq!(draw.element(0, &client, &mut memory), Ok(0x1234));
    assert_eq!(draw.element(1, &client, &mut memory), Err(Fault));
    assert_eq!(context.get_error(), error::NO_ERROR);
}

#[test]
fn draw_errors() {
    type Call = fn(&mut Context) -> Option<Draw>;
    let calls: [(u32, Call); 6] = [
        (error::INVALID_ENUM, |c| c.draw_arrays(7, 0, 1)),
        (error::INVALID_VALUE, |c| c.draw_arrays(0, 0, -1)),
        (error::INVALID_VALUE, |c| c.draw_arrays(0, -1, 1)),
        (error::INVALID_ENUM, |c| {
            c.draw_elements(7, 1, data_type::UNSIGNED_BYTE, 0)
        }),
        (error::INVALID_VALUE, |c| {
            c.draw_elements(0, -1, data_type::UNSIGNED_BYTE, 0)
        }),
        (error::INVALID_ENUM, |c| {
            c.draw_elements(0, 1, data_type::SHORT, 0)
        }),
    ];
    for (i, (code, call)) in calls.iter().enumerate() {
        let mut context = Context::initial();
        assert_eq!(call(&mut context), None, "call {i}");
        assert_eq!(context.get_error(), *code, "call {i}");
    }
}
