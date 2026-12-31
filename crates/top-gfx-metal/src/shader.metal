// SPDX-License-Identifier: MPL-2.0
//
// The kernels of `top-gfx-metal`. They follow `top-pvr2` step by step: the
// behaviour and its sources are in the headers of the model's modules, and the
// comments here only cover what the device changes. `src/lib.rs` explains the
// arithmetic guard.

#include <metal_stdlib>
#pragma METAL fp contract(off)

using namespace metal;

constant uint TILE = 32;
constant uint PIXELS = TILE * TILE;
constant uint MEMORY_MASK = 0x7FFFFF;
// The smallest normal number: no result under it can be trusted.
constant float SMALLEST = 0x1p-126f;
// Plane factors from this size up cannot underflow inside a tile.
constant float SAFE_FACTOR = 0x1p-100f;
// Translucent fragments that one walk of the list keeps for a pixel.
constant uint LAYERS = 8;

constant uint PASS_KEEP_Z = 1;
constant uint PASS_FLUSH = 2;
constant uint PASS_PRE_SORTED = 4;

enum List { OPAQUE, OPAQUE_VOLUMES, TRANSLUCENT, TRANSLUCENT_VOLUMES, PUNCH_THROUGH };

struct Uniforms {
    uint param_base;
    uint two_volumes;
    uint half_offset;
    uint cull;
    uint background_depth;
    uint background_tag;
    uint intensity;
    uint palette_control;
    uint stride;
    uint fog_table_colour;
    uint fog_vertex_colour;
    uint fog_density;
    uint clamp_max;
    uint clamp_min;
    uint alpha_reference;
    // Of the frame. Each part of a pixel has as many again.
    uint jobs;
    uint pictures;
    uint palette[1024];
    uint fog_table[128];
    // For each part of a pixel, where the depth stage and the shading stage
    // sample it: X and Y of both, counted from the corner of the pixel.
    float points[4 * MAX_PARTS];
};

// One region array entry. List `n` is the primitives from `lists[n]` up to
// `lists[n + 1]`.
struct Pass {
    uint corner[2];
    uint flags;
    uint job;
    uint picture;
    uint lists[6];
};

struct Plane {
    float dx;
    float dy;
    float origin;
};

// What a pixel needs to know about a primitive before shading.
struct Cover {
    Plane depth;
    Plane edges[4];
    uint tag;
    uint isp;
    // First and end column, first and end row, a byte each.
    uint bounds;
};

// Memory, registers, and whether a result left the range in which the device
// is known to agree with the model.
struct Machine {
    const device uint *memory;
    constant Uniforms *registers;
    bool bad;
    // Where the shading stage samples a pixel.
    float2 sample;
};

static uint bits(uint word, uint low, uint width) { return (word >> low) & ((1u << width) - 1); }
static bool bit(uint word, uint n) { return ((word >> n) & 1) != 0; }

// ---------------------------------------------------------------------------
// Arithmetic. The device rounds like IEEE 754 but may treat numbers under
// SMALLEST as zero. These functions notice every case where that can matter.

static float number(thread Machine &m, uint word) {
    m.bad = m.bad || ((word & 0x7F800000) == 0 && (word & 0x007FFFFF) != 0);
    return as_type<float>(word);
}

static float add(thread Machine &m, float a, float b) {
    float sum = a + b;
    m.bad = m.bad || (fabs(sum) <= SMALLEST && a != -b);
    return sum;
}

static float sub(thread Machine &m, float a, float b) {
    float difference = a - b;
    m.bad = m.bad || (fabs(difference) <= SMALLEST && a != b);
    return difference;
}

static float mul(thread Machine &m, float a, float b) {
    float product = a * b;
    m.bad = m.bad || (fabs(product) <= SMALLEST && a != 0 && b != 0);
    return product;
}

static float divide(thread Machine &m, float a, float b) {
    float quotient = a / b;
    m.bad = m.bad || (fabs(quotient) <= SMALLEST && a != 0 && fabs(b) != INFINITY);
    return quotient;
}

// Rounds towards zero and limits to a byte. Not a number is zero.
static uint byte_of(float value) {
    if (!(value > 0)) {
        return 0;
    }
    return value >= 255 ? 255 : uint(value);
}

// Rounds towards zero with the limits of `int`. Not a number is zero.
static int truncated(float value) {
    if (value >= 0x1p31f) {
        return INT_MAX;
    }
    if (value <= -0x1p31f) {
        return INT_MIN;
    }
    return value == value ? int(value) : 0;
}

// ---------------------------------------------------------------------------
// Memory and parameters

static uint memory_byte(thread const Machine &m, uint address) {
    address &= MEMORY_MASK;
    return (m.memory[address >> 2] >> (8 * (address & 3))) & 0xFF;
}

// `address` must be even.
static uint memory_half(thread const Machine &m, uint address) {
    address &= MEMORY_MASK;
    return (m.memory[address >> 2] >> (8 * (address & 2))) & 0xFFFF;
}

// A word through the 32-bit path.
static uint narrow_word(thread const Machine &m, uint address) {
    uint bank = (address >> 22) & 1;
    return m.memory[((address & 0x3FFFFC) >> 1) + bank];
}

struct Block {
    uint address;
    uint skip;
    uint index;
    bool shadow;
    bool two_volumes;

    uint vertex_address(uint n) const {
        uint words = two_volumes ? 5 + n * (3 + 2 * skip) : 3 + n * (3 + skip);
        return address + 4 * words;
    }
};

static Block block_of(thread const Machine &m, uint tag) {
    Block block;
    block.address = m.registers->param_base + 4 * bits(tag, 3, 21);
    block.skip = bits(tag, 24, 3);
    block.index = bits(tag, 0, 3);
    block.shadow = bit(tag, 27);
    block.two_volumes = block.shadow && m.registers->two_volumes != 0;
    return block;
}

static float2 corner(thread Machine &m, uint vertex_address, float2 tile) {
    float2 place;
    for (uint axis = 0; axis < 2; axis++) {
        uint word = narrow_word(m, vertex_address + 4 * axis);
        bool nan = (word & 0x7FFFFFFF) > 0x7F800000;
        place[axis] = sub(m, nan ? 0.0f : number(m, word), tile[axis]);
    }
    return place;
}

static float2 between(thread Machine &m, float2 from, float2 to) {
    return float2(sub(m, to.x, from.x), sub(m, to.y, from.y));
}

// The part of a plane equation that depends on the corners only.
struct Triangle {
    float2 origin;
    float2 first;
    float2 second;
    float area;
};

static Triangle triangle_of(thread Machine &m, float2 a, float2 b, float2 c) {
    Triangle t;
    t.origin = a;
    t.first = between(m, a, b);
    t.second = between(m, a, c);
    t.area = sub(m, mul(m, t.first.x, t.second.y), mul(m, t.second.x, t.first.y));
    return t;
}

static Plane plane_of(thread Machine &m, thread const Triangle &t, float3 values) {
    float rise1 = sub(m, values.y, values.x);
    float rise2 = sub(m, values.z, values.x);
    Plane plane;
    plane.dx = divide(m, sub(m, mul(m, rise1, t.second.y), mul(m, rise2, t.first.y)), t.area);
    plane.dy = divide(m, sub(m, mul(m, rise2, t.first.x), mul(m, rise1, t.second.x)), t.area);
    float moved = sub(m, values.x, mul(m, plane.dx, t.origin.x));
    plane.origin = sub(m, moved, mul(m, plane.dy, t.origin.y));
    return plane;
}

static float at(thread Machine &m, Plane plane, float2 point) {
    float slope = add(m, mul(m, plane.dx, point.x), mul(m, plane.dy, point.y));
    return add(m, slope, plane.origin);
}

// ---------------------------------------------------------------------------
// Coverage

static bool safe(Plane plane) {
    float3 factors = fabs(float3(plane.dx, plane.dy, plane.origin));
    return all(factors == 0 || !(factors < SAFE_FACTOR));
}

static Plane edge(thread Machine &m, float2 from, float2 to, float sign) {
    float2 d = between(m, from, to);
    Plane plane;
    plane.dx = -sign * d.y;
    plane.dy = sign * d.x;
    plane.origin = sign * sub(m, mul(m, d.y, from.x), mul(m, d.x, from.y));
    return plane;
}

// First and end position of a list of coordinates. False when all are outside.
static bool limits(float4 values, uint count, thread uint2 &range) {
    float low = INFINITY;
    float high = -INFINITY;
    for (uint n = 0; n < count; n++) {
        low = values[n] < low ? values[n] : low;
        high = values[n] > high ? values[n] : high;
    }
    if (high < 0 || low > float(TILE)) {
        return false;
    }
    range = uint2(min(byte_of(low), TILE), min(byte_of(high) + 1, TILE));
    return true;
}

static uint cover(thread Machine &m, uint tag, bool quad, float2 tile, thread Cover &out) {
    Block block = block_of(m, tag);
    float2 corners[4];
    uint count = quad ? 4 : 3;
    for (uint n = 0; n < count; n++) {
        corners[n] = corner(m, block.vertex_address(block.index + n), tile);
    }
    Triangle t = triangle_of(m, corners[0], corners[1], corners[2]);
    float size = fabs(t.area);
    float turned = bit(block.index, 0) ? -t.area : t.area;
    uint mode = bits(out.isp, 27, 2);
    float cull = as_type<float>(m.registers->cull);
    bool culled = (mode != 0 && size < cull) || (mode == 2 && turned < 0) || (mode == 3 && turned > 0);
    if (culled || !(size > 0)) {
        return 0;
    }
    uint2 columns;
    uint2 rows;
    float4 xs = float4(corners[0].x, corners[1].x, corners[2].x, quad ? corners[3].x : 0);
    float4 ys = float4(corners[0].y, corners[1].y, corners[2].y, quad ? corners[3].y : 0);
    if (!limits(xs, count, columns) || !limits(ys, count, rows)) {
        return 0;
    }
    float sign = t.area < 0 ? -1.0f : 1.0f;
    out.edges[0] = edge(m, corners[0], corners[1], sign);
    out.edges[1] = edge(m, corners[1], corners[2], sign);
    if (quad) {
        out.edges[2] = edge(m, corners[2], corners[3], sign);
        out.edges[3] = edge(m, corners[3], corners[0], sign);
    } else {
        out.edges[2] = edge(m, corners[2], corners[0], sign);
    }
    float3 depths;
    for (uint n = 0; n < 3; n++) {
        depths[n] = number(m, narrow_word(m, block.vertex_address(block.index + n) + 8));
    }
    out.depth = plane_of(m, t, depths);
    m.bad = m.bad || !safe(out.depth);
    for (uint n = 0; n < 4; n++) {
        m.bad = m.bad || !safe(out.edges[n]);
    }
    return columns.x | columns.y << 8 | rows.x << 16 | rows.y << 24;
}

kernel void set_up(const device uint *memory [[buffer(0)]],
                   constant Uniforms &registers [[buffer(1)]],
                   const device uint2 *primitives [[buffer(2)]],
                   const device Pass *passes [[buffer(3)]],
                   device Cover *covers [[buffer(5)]],
                   device atomic_uint *failed [[buffer(7)]],
                   uint2 id [[thread_position_in_grid]]) {
    Machine m = {memory, &registers, false, float2(0)};
    uint2 primitive = primitives[id.x];
    const device Pass &pass = passes[primitive.y & 0x7FFFFFFF];
    Cover result = {};
    result.tag = primitive.x;
    result.isp = narrow_word(m, block_of(m, primitive.x).address);
    float2 tile = float2(float(pass.corner[0]), float(pass.corner[1]));
    result.bounds = cover(m, primitive.x, bit(primitive.y, 31), tile, result);
    covers[id.x] = result;
    if (m.bad) {
        atomic_store_explicit(&failed[pass.job], 1, memory_order_relaxed);
    }
}

// Native arithmetic: `set_up` has checked the factors.
static float quick(Plane plane, float2 point) {
    return plane.dx * point.x + plane.dy * point.y + plane.origin;
}

static bool covered(const device Cover &c, uint2 pixel, float2 point, thread float &depth) {
    uint bounds = c.bounds;
    if (pixel.x < (bounds & 0xFF) || pixel.x >= ((bounds >> 8) & 0xFF) ||
        pixel.y < ((bounds >> 16) & 0xFF) || pixel.y >= (bounds >> 24)) {
        return false;
    }
    for (uint n = 0; n < 4; n++) {
        if (!(quick(c.edges[n], point) >= 0)) {
            return false;
        }
    }
    depth = quick(c.depth, point);
    return true;
}

static bool passes_test(uint compare, float now, float before) {
    switch (compare) {
    case 0: return false;
    case 1: return now < before;
    case 2: return now == before;
    case 3: return now <= before;
    case 4: return now > before;
    case 5: return !(now == before);
    case 6: return now >= before;
    default: return true;
    }
}

// Whether a pixel at `depth` is inside the modifier volumes from `first` up to
// `end`.
static bool in_volume(const device Cover *covers, uint first, uint end, uint2 pixel, float2 point,
                      float depth) {
    bool inside = false;
    bool odd = false;
    for (uint n = first; n < end; n++) {
        float wall;
        if (covered(covers[n], pixel, point, wall) && wall >= depth) {
            odd = !odd;
        }
        switch (covers[n].isp >> 29) {
        case 1:
            inside = inside || odd;
            odd = false;
            break;
        case 2:
            inside = inside && odd;
            odd = false;
            break;
        default:
            break;
        }
    }
    return inside;
}

// ---------------------------------------------------------------------------
// Colours are alpha, red, green, blue in x, y, z, w

static uint4 colour_of(uint word) {
    return uint4(word >> 24, (word >> 16) & 0xFF, (word >> 8) & 0xFF, word & 0xFF);
}

static uint4 scaled(uint4 value, uint4 factor) { return value * (factor + (factor >> 7)); }

static uint4 product(uint4 value, uint4 factor) { return min(scaled(value, factor) >> 8, 255u); }

static uint4 mix_of(uint4 one, uint4 other, uint factor) {
    return min((scaled(one, uint4(factor)) + scaled(other, uint4(255 - factor))) >> 8, 255u);
}

static uint widened(uint word, uint low, uint width, bool repeat) {
    uint value = bits(word, low, width);
    if (width == 1) {
        return value * 0xFF;
    }
    return value << (8 - width) | (repeat ? value >> (2 * width - 8) : 0);
}

static uint4 argb1555(uint word, bool repeat) {
    return uint4(widened(word, 15, 1, repeat), widened(word, 10, 5, repeat),
                 widened(word, 5, 5, repeat), widened(word, 0, 5, repeat));
}

static uint4 rgb565(uint word, bool repeat) {
    return uint4(0xFF, widened(word, 11, 5, repeat), widened(word, 5, 6, repeat),
                 widened(word, 0, 5, repeat));
}

static uint4 argb4444(uint word, bool repeat) {
    return uint4(widened(word, 12, 4, repeat), widened(word, 8, 4, repeat),
                 widened(word, 4, 4, repeat), widened(word, 0, 4, repeat));
}

static uint4 yuv(uint y_byte, uint u_byte, uint v_byte) {
    int y = int(y_byte);
    int u = int(u_byte) - 128;
    int v = int(v_byte) - 128;
    int3 rgb = int3(y + 11 * v / 8, y - (11 * u + 22 * v) / 32, y + 55 * u / 32);
    return uint4(0xFF, uint3(clamp(rgb, 0, 255)));
}

// The two tables of `top_pvr2::texture`, filled in by the host.
constant int SIN_ELEVATION[256] = {/*SIN_ELEVATION*/};
constant int COS_QUADRANT[65] = {/*COS_QUADRANT*/};

static int cos_azimuth(uint delta) {
    if (delta <= 64) {
        return COS_QUADRANT[delta];
    }
    if (delta <= 128) {
        return -COS_QUADRANT[128 - delta];
    }
    if (delta <= 192) {
        return -COS_QUADRANT[delta - 128];
    }
    return COS_QUADRANT[256 - delta];
}

static uint4 bump(uint word, uint4 offset) {
    uint rotation = word & 0xFF;
    uint elevation = word >> 8;
    long sum = (long(offset.x) << 30) + ((long(offset.y) * SIN_ELEVATION[elevation]) << 15) +
               long(offset.z) * SIN_ELEVATION[255 - elevation] *
                   cos_azimuth((rotation - offset.w) & 0xFF);
    uint intensity = sum <= 0 ? 0 : uint(min((sum + (1L << 29)) >> 30, 255L));
    return uint4(intensity, 0xFF, 0xFF, 0xFF);
}

// ---------------------------------------------------------------------------
// Textures

enum Format { ARGB1555, RGB565, ARGB4444, YUV422, BUMP, PALETTE4, PALETTE8, RESERVED };

struct Texture {
    uint tsp;
    uint control;
    uint format;
    // Base 2 logarithm of width and height.
    uint2 log_size;
    // First texel of the level in a twiddled texture.
    uint start;
    bool raster;
    bool mipmapped;
};

static uint level_start(uint log_side) {
    return log_side == 0 ? 3 : 4 + ((1u << (2 * log_side)) - 4) / 3;
}

static Texture texture_of(uint tsp, uint control) {
    Texture t;
    t.tsp = tsp;
    t.control = control;
    t.format = bits(control, 27, 3);
    bool palette = t.format == PALETTE4 || t.format == PALETTE8;
    t.raster = bit(control, 26) && !palette;
    t.mipmapped = bit(control, 31) && !t.raster;
    t.log_size = 3 + uint2(bits(tsp, 3, 3), bits(tsp, 0, 3));
    t.start = 0;
    if (t.mipmapped) {
        t.log_size.y = t.log_size.x;
        t.start = level_start(t.log_size.x);
    }
    return t;
}

static uint spread(uint value) {
    value = (value | value << 8) & 0x00FF00FF;
    value = (value | value << 4) & 0x0F0F0F0F;
    value = (value | value << 2) & 0x33333333;
    return (value | value << 1) & 0x55555555;
}

static uint twiddled(uint2 place, uint2 log_size) {
    uint common = min(log_size.x, log_size.y);
    uint mask = (1u << common) - 1;
    uint low = spread(place.y & mask) | spread(place.x & mask) << 1;
    return low | (place.x >> common | place.y >> common) << (2 * common);
}

static uint stored(thread const Machine &m, thread const Texture &t, uint2 place) {
    // Base 2 logarithm of the bits of a texel.
    uint log_bits = t.format == PALETTE4 ? 2 : t.format == PALETTE8 ? 3 : 4;
    uint address = 8 * bits(t.control, 0, 21);
    uint index;
    if (t.raster) {
        uint stride = bit(t.control, 25) ? m.registers->stride : 1u << t.log_size.x;
        index = place.y * stride + place.x;
    } else {
        index = t.start + twiddled(place, t.log_size);
        if (bit(t.control, 30)) {
            uint log_texels = 6 - log_bits;
            address += 8 * memory_byte(m, address + 2048 + (index >> log_texels));
            index &= (1u << log_texels) - 1;
        }
    }
    switch (log_bits) {
    case 4: return memory_half(m, address + 2 * index);
    case 3: return memory_byte(m, address + index);
    default: return bits(memory_byte(m, address + (index >> 1)), 4 * (index & 1), 4);
    }
}

static uint4 texel(thread const Machine &m, thread const Texture &t, uint2 place, uint4 bump_offset) {
    uint word = stored(m, t, place);
    bool repeat = !t.raster;
    uint entry;
    switch (t.format) {
    case RGB565: return rgb565(word, repeat);
    case ARGB4444: return argb4444(word, repeat);
    case YUV422: {
        if (t.log_size.x == 0) {
            return rgb565(word, repeat);
        }
        uint other = stored(m, t, uint2(place.x ^ 1, place.y));
        bool odd = bit(place.x, 0);
        return yuv(word >> 8, (odd ? other : word) & 0xFF, (odd ? word : other) & 0xFF);
    }
    case BUMP: return bump(word, bump_offset);
    case PALETTE4:
        entry = m.registers->palette[bits(t.control, 21, 6) << 4 | word];
        break;
    case PALETTE8:
        entry = m.registers->palette[bits(t.control, 25, 2) << 8 | word];
        break;
    default: return argb1555(word, repeat);
    }
    switch (m.registers->palette_control & 3) {
    case 0: return argb1555(entry, true);
    case 1: return rgb565(entry, true);
    case 2: return argb4444(entry, true);
    default: return colour_of(entry);
    }
}

static uint wrapped(int position, uint log_size, bool clamped, bool flip) {
    uint size = 1u << log_size;
    uint last = size - 1;
    if (clamped) {
        return uint(clamp(position, 0, int(last)));
    }
    uint place = uint(position);
    return (flip && (place & size) != 0 ? ~place : place) & last;
}

static uint2 texel_place(thread const Texture &t, int2 position) {
    return uint2(wrapped(position.x, t.log_size.x, bit(t.tsp, 16), bit(t.tsp, 18)),
                 wrapped(position.y, t.log_size.y, bit(t.tsp, 15), bit(t.tsp, 17)));
}

static int fixed_point(float position, bool half_texel) {
    // An underflow here is far below one unit of the result.
    float value = position * 256.0f;
    return truncated(half_texel ? value - 127.0f : value);
}

static uint4 sample_level(thread const Machine &m, thread const Texture &t, float2 uv, bool bilinear,
                          uint4 bump_offset) {
    bool half_texel = bit(m.registers->half_offset, 2);
    int2 position = int2(fixed_point(uv.x, half_texel), fixed_point(uv.y, half_texel));
    int2 whole = position >> 8;
    uint4 colour;
    if (bilinear) {
        uint2 far = uint2(position & 0xFF);
        uint2 near = 256 - far;
        uint4 sum = texel(m, t, texel_place(t, whole), bump_offset) * (near.x * near.y);
        sum += texel(m, t, texel_place(t, whole + int2(1, 0)), bump_offset) * (far.x * near.y);
        sum += texel(m, t, texel_place(t, whole + int2(0, 1)), bump_offset) * (near.x * far.y);
        sum += texel(m, t, texel_place(t, whole + int2(1, 1)), bump_offset) * (far.x * far.y);
        colour = sum >> 16;
    } else {
        colour = texel(m, t, texel_place(t, whole), bump_offset);
    }
    if (t.format != BUMP && bit(t.tsp, 19)) {
        colour.x = 0xFF;
    }
    return colour;
}

// Mip-map level in x and the fraction towards the next one in y.
static uint2 mip_of(float footprint, uint adjust, uint last_level) {
    if (adjust == 0) {
        return uint2(0);
    }
    float square = footprint * (float(adjust * adjust) * 0.0625f);
    if (!(square > 1)) {
        return uint2(0);
    }
    uint word = as_type<uint>(square);
    uint exponent = bits(word, 23, 8);
    uint power = exponent - 127;
    if (exponent == 0xFF || (power >> 1) >= last_level) {
        return uint2(last_level, 0);
    }
    // The model takes the root of `mantissa << (9 + odd)` and keeps the bits
    // from the eighth up. Without the low 16 bits the root has just those.
    uint value = (0x00800000 | bits(word, 0, 23)) >> (7 - (power & 1));
    uint root = uint(sqrt(float(value)));
    while (root * root > value) {
        root--;
    }
    while ((root + 1) * (root + 1) <= value) {
        root++;
    }
    return uint2(power >> 1, root - 256);
}

static float2 slope(thread Machine &m, Plane position, Plane depth_plane, float coordinate,
                    float depth) {
    float x = sub(m, position.dx, mul(m, coordinate, depth_plane.dx));
    float y = sub(m, position.dy, mul(m, coordinate, depth_plane.dy));
    return float2(divide(m, x, depth), divide(m, y, depth));
}

// The squared size of a pixel in texels. An underflow in here leaves a result
// far below one, where only the base level is used.
static float footprint_of(float2 du, float2 dv, bool exact) {
    if (!exact) {
        return fabs(du.x * dv.y - du.y * dv.x);
    }
    float along_x = du.x * du.x + dv.x * dv.x;
    float along_y = du.y * du.y + dv.y * dv.y;
    if (along_x != along_x || along_y != along_y) {
        return 0;
    }
    return along_y > along_x ? along_y : along_x;
}

static uint4 sample(thread Machine &m, thread const Texture &base, thread const Plane *position,
                    Plane depth_plane, float2 uv, float depth, bool exact, uint4 bump_offset) {
    uint filter = bits(base.tsp, 13, 2);
    if (!base.mipmapped) {
        return sample_level(m, base, uv, filter == 1, bump_offset);
    }
    uint last = base.log_size.x;
    uint2 mip = uint2(0);
    if (!(depth == 0) && depth == depth) {
        float2 du = slope(m, position[0], depth_plane, uv.x, depth);
        float2 dv = slope(m, position[1], depth_plane, uv.y, depth);
        mip = mip_of(footprint_of(du, dv, exact), bits(base.tsp, 8, 4), last);
    }
    uint level = min(mip.x, last);
    uint weight = 256;
    if (filter == 2) {
        weight = 256 - mip.y;
    } else if (filter == 3) {
        weight = mip.y;
        level = min(mip.x + 1, last);
        if (weight == 0) {
            return uint4(0);
        }
    }
    Texture chosen = base;
    chosen.log_size = uint2(last - level);
    chosen.start = level_start(last - level);
    float scale = as_type<float>((127 - level) << 23);
    return (sample_level(m, chosen, uv * scale, filter != 0, bump_offset) * weight) >> 8;
}

// ---------------------------------------------------------------------------
// Shading

static uint4 shades(thread Machine &m, thread const Triangle &t, float3 depths, uint3 words,
                    bool gouraud, float2 point, float depth) {
    if (!gouraud) {
        return colour_of(words.z);
    }
    uint4 a = colour_of(words.x);
    uint4 b = colour_of(words.y);
    uint4 c = colour_of(words.z);
    uint4 result;
    for (uint n = 0; n < 4; n++) {
        float3 values = float3(mul(m, float(a[n]), depths.x), mul(m, float(b[n]), depths.y),
                               mul(m, float(c[n]), depths.z));
        float value = divide(m, at(m, plane_of(m, t, values), point), depth);
        result[n] = byte_of(value + 0.5f);
    }
    return result;
}

static uint4 combine(uint mode, uint4 base, uint4 sampled, uint4 offset) {
    uint4 mixed;
    switch (mode) {
    case 0:
        mixed = sampled;
        break;
    case 2:
        mixed = mix_of(sampled, base, sampled.x);
        break;
    default:
        mixed = product(sampled, base);
        break;
    }
    uint alpha = mode == 2 ? base.x : mode == 3 ? mixed.x : sampled.x;
    return uint4(alpha, min(mixed.yzw + offset.yzw, 255u));
}

static uint fog_of(thread Machine &m, float depth) {
    float density = number(m, m.registers->fog_density);
    // Underflow is below one, which is the lower limit.
    float value = depth * density;
    value = value > 1 ? value : 1.0f;
    float limit = as_type<float>(0x437FFFFFu);
    uint word = as_type<uint>(limit < value ? limit : value);
    uint index = ((bits(word, 23, 3) + 1) & 7) << 4 | bits(word, 19, 4);
    uint entry = m.registers->fog_table[index];
    return mix_of(uint4(entry & 0xFF), uint4((entry >> 8) & 0xFF), bits(word, 11, 8)).x;
}

static uint4 fogged(uint fog, uint4 colour, uint factor) {
    return uint4(colour.x, mix_of(colour_of(fog), colour, factor).yzw);
}

static uint4 shade(thread Machine &m, uint tag, float2 tile, uint2 pixel, bool inside,
                   thread uint &tsp) {
    Block block = block_of(m, tag);
    bool second = inside && block.shadow;
    bool own_area = second && block.two_volumes;
    uint isp = narrow_word(m, block.address);
    bool textured = bit(isp, 25);
    bool has_offset = textured && bit(isp, 24);
    bool gouraud = bit(isp, 23);
    tsp = narrow_word(m, block.address + (own_area ? 12 : 4));
    uint fog_mode = bits(tsp, 22, 2);

    uint3 base_words = uint3(0);
    uint3 offset_words = uint3(0);
    uint2 uv_words[3] = {uint2(0), uint2(0), uint2(0)};
    uint first = own_area ? 3 + block.skip : 3;
    bool packed_uv = bit(isp, 22);
    uint colours = !textured ? 0 : packed_uv ? 1 : 2;
    for (uint n = 0; n < 3; n++) {
        uint address = block.vertex_address(block.index + n) + 4 * first;
        if (textured) {
            uint2 words = uint2(0 < block.skip ? narrow_word(m, address) : 0,
                                1 < block.skip && !packed_uv ? narrow_word(m, address + 4) : 0);
            uv_words[n] = packed_uv ? uint2(words.x & 0xFFFF0000, words.x << 16) : words;
        }
        if (colours < block.skip) {
            base_words[n] = narrow_word(m, address + 4 * colours);
        }
        if (has_offset && colours + 1 < block.skip) {
            offset_words[n] = narrow_word(m, address + 4 * (colours + 1));
        }
    }

    Triangle t = {};
    float3 depths = float3(0);
    Plane depth_plane = {};
    float depth = 0;
    float2 point = float2(pixel) + m.sample;
    if (textured || gouraud || fog_mode == 0 || fog_mode == 3) {
        float2 corners[3];
        for (uint n = 0; n < 3; n++) {
            uint address = block.vertex_address(block.index + n);
            corners[n] = corner(m, address, tile);
            depths[n] = number(m, narrow_word(m, address + 8));
        }
        t = triangle_of(m, corners[0], corners[1], corners[2]);
        depth_plane = plane_of(m, t, depths);
        depth = at(m, depth_plane, point);
    }

    uint intensity = second ? m.registers->intensity : 256;
    uint4 base = shades(m, t, depths, base_words, gouraud, point, depth);
    base = min((base * intensity) >> 8, 255u);
    if (!bit(tsp, 20)) {
        base.x = 0xFF;
    }
    uint4 colour = base;
    bool is_bump = false;
    uint4 offset = uint4(0);
    if (textured) {
        Texture texture = texture_of(tsp, narrow_word(m, block.address + (own_area ? 16 : 8)));
        is_bump = texture.format == BUMP;
        if (has_offset) {
            offset = shades(m, t, depths, offset_words, gouraud, point, depth);
            if (!is_bump) {
                offset.yzw = min((offset.yzw * intensity) >> 8, 255u);
            }
        }
        Plane position[2];
        float2 uv;
        for (uint axis = 0; axis < 2; axis++) {
            float size = float(1u << texture.log_size[axis]);
            float3 values;
            for (uint n = 0; n < 3; n++) {
                values[n] = mul(m, mul(m, number(m, uv_words[n][axis]), size), depths[n]);
            }
            position[axis] = plane_of(m, t, values);
            uv[axis] = divide(m, at(m, position[axis], point), depth);
        }
        uint4 sampled = sample(m, texture, position, depth_plane, uv, depth, bit(isp, 20), offset);
        colour = combine(bits(tsp, 6, 2), base, sampled, is_bump ? uint4(0) : offset);
    }
    if (bit(tsp, 21)) {
        // The lower limit wins when they are the wrong way round.
        colour = max(min(colour, colour_of(m.registers->clamp_max)),
                     colour_of(m.registers->clamp_min));
    }
    switch (fog_mode) {
    case 0: return fogged(m.registers->fog_table_colour, colour, fog_of(m, depth));
    case 1:
        return has_offset && !is_bump ? fogged(m.registers->fog_vertex_colour, colour, offset.x)
                                      : colour;
    case 2: return colour;
    default: return uint4(fog_of(m, depth), colour_of(m.registers->fog_table_colour).yzw);
    }
}

static uint4 blend_factor(uint kind, uint4 other, uint source_alpha, uint destination_alpha) {
    uint4 factor;
    switch (kind >> 1) {
    case 0: return uint4((kind & 1) * 0xFF);
    case 1:
        factor = other;
        break;
    case 2:
        factor = uint4(source_alpha);
        break;
    default:
        factor = uint4(destination_alpha);
        break;
    }
    return (kind & 1) != 0 ? 255 - factor : factor;
}

static void blend(uint tsp, uint4 colour, thread uint4 *buffers) {
    uint4 source = bit(tsp, 25) ? buffers[1] : colour;
    uint target = bits(tsp, 24, 1);
    uint4 destination = buffers[target];
    uint4 from = blend_factor(bits(tsp, 29, 3), destination, source.x, destination.x);
    uint4 to = blend_factor(bits(tsp, 26, 3), source, source.x, destination.x);
    buffers[target] = min((scaled(source, from) + scaled(destination, to)) >> 8, 255u);
}

// ---------------------------------------------------------------------------
// Tiles

struct Fragment {
    float depth;
    uint order;
};

static bool in_front_of(Fragment one, Fragment other) {
    return one.depth > other.depth || (one.depth == other.depth && one.order > other.order);
}

// One pixel of one tile, through all entries of the tile.
struct Pixel {
    uint2 place;
    // Where coverage is tested.
    float2 point;
    float depth;
    uint tag;
    bool tagged;
    bool punched;
    uint4 buffers[2];
};

static bool visible(thread const Pixel &p, thread const Fragment *previous, Fragment candidate) {
    if (previous != nullptr) {
        return in_front_of(candidate, *previous);
    }
    return p.punched ? candidate.depth > p.depth : candidate.depth >= p.depth;
}

static void draw_opaque(const device Cover *covers, uint first, uint end, thread Pixel &p) {
    for (uint n = first; n < end; n++) {
        float depth;
        if (!covered(covers[n], p.place, p.point, depth)) {
            continue;
        }
        uint isp = covers[n].isp;
        if (passes_test(isp >> 29, depth, p.depth)) {
            p.tag = covers[n].tag;
            p.tagged = true;
            if (!bit(isp, 26)) {
                p.depth = depth;
            }
        }
    }
}

static void draw_punch_through(thread Machine &m, const device Cover *covers, uint first, uint end,
                               float2 tile, thread Pixel &p) {
    uint limit = m.registers->alpha_reference & 0xFF;
    Fragment tried;
    bool any_tried = false;
    while (first < end) {
        Fragment next;
        bool found = false;
        for (uint n = first; n < end; n++) {
            Fragment candidate;
            candidate.order = n;
            if (covered(covers[n], p.place, p.point, candidate.depth) &&
                (!any_tried || in_front_of(tried, candidate)) && candidate.depth >= p.depth &&
                (!found || in_front_of(candidate, next))) {
                next = candidate;
                found = true;
            }
        }
        if (!found) {
            return;
        }
        tried = next;
        any_tried = true;
        uint tag = covers[next.order].tag;
        uint tsp;
        if (shade(m, tag, tile, p.place, false, tsp).x >= limit) {
            p.depth = next.depth;
            p.tag = tag;
            p.tagged = true;
            p.punched = true;
            return;
        }
    }
}

static void draw_sorted(thread Machine &m, const device Cover *covers, const device Pass &pass,
                        float2 tile, thread Pixel &p) {
    Fragment previous;
    bool started = false;
    while (true) {
        // The rearmost fragments that are not drawn yet, back to front.
        Fragment next[LAYERS];
        uint count = 0;
        bool more = false;
        for (uint n = pass.lists[TRANSLUCENT]; n < pass.lists[TRANSLUCENT + 1]; n++) {
            Fragment candidate;
            candidate.order = n;
            if (!covered(covers[n], p.place, p.point, candidate.depth) ||
                !visible(p, started ? &previous : nullptr, candidate)) {
                continue;
            }
            uint place;
            if (count < LAYERS) {
                place = count++;
            } else {
                more = true;
                if (!in_front_of(next[LAYERS - 1], candidate)) {
                    continue;
                }
                place = LAYERS - 1;
            }
            while (place > 0 && in_front_of(next[place - 1], candidate)) {
                next[place] = next[place - 1];
                place--;
            }
            next[place] = candidate;
        }
        for (uint n = 0; n < count; n++) {
            uint tag = covers[next[n].order].tag;
            // Only a polygon with the shadow bit asks for the volumes.
            bool inside = bit(tag, 27) &&
                          in_volume(covers, pass.lists[TRANSLUCENT_VOLUMES],
                                    pass.lists[TRANSLUCENT_VOLUMES + 1], p.place, p.point,
                                    next[n].depth);
            uint tsp;
            uint4 colour = shade(m, tag, tile, p.place, inside, tsp);
            blend(tsp, colour, p.buffers);
        }
        if (!more) {
            return;
        }
        previous = next[LAYERS - 1];
        started = true;
    }
}

static void draw_in_order(thread Machine &m, const device Cover *covers, uint first, uint end,
                          float2 tile, thread Pixel &p) {
    for (uint n = first; n < end; n++) {
        float depth;
        uint isp = covers[n].isp;
        if (!covered(covers[n], p.place, p.point, depth) ||
            !passes_test(isp >> 29, depth, p.depth)) {
            continue;
        }
        if (!bit(isp, 26)) {
            p.depth = depth;
        }
        uint tsp;
        uint4 colour = shade(m, covers[n].tag, tile, p.place, false, tsp);
        blend(tsp, colour, p.buffers);
    }
}

static uint packed(uint4 colour) {
    return colour.x | colour.y << 8 | colour.z << 16 | colour.w << 24;
}

// Column `id.x` is the pixel of the tile. The rows are all tiles for the first
// part of a pixel, then all tiles for the next one.
kernel void draw(const device uint *memory [[buffer(0)]],
                 constant Uniforms &registers [[buffer(1)]],
                 const device Pass *passes [[buffer(3)]],
                 const device uint2 *jobs [[buffer(4)]],
                 const device Cover *covers [[buffer(5)]],
                 device uint2 *pictures [[buffer(6)]],
                 device atomic_uint *failed [[buffer(7)]],
                 uint2 id [[thread_position_in_grid]]) {
    uint job = id.y % registers.jobs;
    uint part = id.y / registers.jobs;
    // A tile that failed the set-up failed for every part.
    if (atomic_load_explicit(&failed[job], memory_order_relaxed) != 0 ||
        atomic_load_explicit(&failed[id.y], memory_order_relaxed) != 0) {
        return;
    }
    constant float *points = registers.points + 4 * part;
    Machine m = {memory, &registers, false, float2(points[2], points[3])};
    Pixel p = {};
    p.place = uint2(id.x % TILE, id.x / TILE);
    p.point = float2(p.place) + float2(points[0], points[1]);
    for (uint n = jobs[job].x; n < jobs[job].y; n++) {
        const device Pass &pass = passes[n];
        float2 tile = float2(float(pass.corner[0]), float(pass.corner[1]));
        p.tagged = (pass.flags & PASS_KEEP_Z) == 0;
        if (p.tagged) {
            p.depth = as_type<float>(registers.background_depth);
            p.tag = registers.background_tag;
            p.punched = false;
        }
        draw_opaque(covers, pass.lists[OPAQUE], pass.lists[OPAQUE + 1], p);
        draw_punch_through(m, covers, pass.lists[PUNCH_THROUGH], pass.lists[PUNCH_THROUGH + 1],
                           tile, p);
        if (p.tagged) {
            bool inside = bit(p.tag, 27) &&
                          in_volume(covers, pass.lists[OPAQUE_VOLUMES],
                                    pass.lists[OPAQUE_VOLUMES + 1], p.place, p.point, p.depth);
            uint tsp;
            uint4 colour = shade(m, p.tag, tile, p.place, inside, tsp);
            if (p.punched) {
                colour.x = 0xFF;
            }
            blend(tsp, colour, p.buffers);
        }
        if ((pass.flags & PASS_PRE_SORTED) != 0) {
            draw_in_order(m, covers, pass.lists[TRANSLUCENT], pass.lists[TRANSLUCENT + 1], tile, p);
        } else {
            draw_sorted(m, covers, pass, tile, p);
        }
        if ((pass.flags & PASS_FLUSH) != 0) {
            uint picture = part * registers.pictures + pass.picture;
            pictures[picture * PIXELS + id.x] = uint2(packed(p.buffers[0]), packed(p.buffers[1]));
        }
    }
    if (m.bad) {
        atomic_store_explicit(&failed[id.y], 1, memory_order_relaxed);
    }
}

// ---------------------------------------------------------------------------
// The check that the host runs before it trusts a device: four operations on
// each pair, with a word that says which of them the guard rejects.

kernel void arithmetic(const device uint2 *pairs [[buffer(0)]],
                       device uint *results [[buffer(1)]],
                       uint2 id [[thread_position_in_grid]]) {
    device uint *out = results + 5 * id.x;
    uint rejected = 0;
    for (uint n = 0; n < 4; n++) {
        Machine m = {nullptr, nullptr, false, float2(0)};
        float a = number(m, pairs[id.x].x);
        float b = number(m, pairs[id.x].y);
        float value = n == 0 ? add(m, a, b) : n == 1 ? sub(m, a, b) : n == 2 ? mul(m, a, b) : divide(m, a, b);
        out[n] = as_type<uint>(value);
        rejected |= uint(m.bad) << n;
    }
    out[4] = rejected;
}
