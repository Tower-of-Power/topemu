# SPDX-License-Identifier: MPL-2.0
"""The State File container, written from docs/specs/STATE-FILE-FORMAT.md.

This is a second implementation of that document and of nothing else: it
does not read `crates/top-state`. `tools/tests/test_state_file_format.py`
uses it to rebuild the frozen fixture and the digests of `schemas/*.lock`, so
an encoder change the document does not describe fails in CI.
Standard library only.
"""

MASK = (1 << 64) - 1
P1 = 0x9E3779B185EBCA87
P2 = 0xC2B2AE3D27D4EB4F
P3 = 0x165667B19E3779F9
P4 = 0x85EBCA77C2B2AE63
P5 = 0x27D4EB2F165667C5


def _rotl(value, bits):
    return ((value << bits) | (value >> (64 - bits))) & MASK


def _round(acc, lane):
    return (_rotl((acc + lane * P2) & MASK, 31) * P1) & MASK


def xxh64(data, seed=0):
    """XXH64 from its public specification."""
    size, at = len(data), 0
    if size >= 32:
        lanes = [(seed + P1 + P2) & MASK, (seed + P2) & MASK, seed, (seed - P1) & MASK]
        while at + 32 <= size:
            for k in range(4):
                word = int.from_bytes(data[at + 8 * k : at + 8 * k + 8], "little")
                lanes[k] = _round(lanes[k], word)
            at += 32
        acc = sum(_rotl(lane, r) for lane, r in zip(lanes, (1, 7, 12, 18))) & MASK
        for lane in lanes:
            acc = ((acc ^ _round(0, lane)) * P1 + P4) & MASK
    else:
        acc = (seed + P5) & MASK
    acc = (acc + size) & MASK
    while at + 8 <= size:
        word = int.from_bytes(data[at : at + 8], "little")
        acc = (_rotl(acc ^ _round(0, word), 27) * P1 + P4) & MASK
        at += 8
    if at + 4 <= size:
        word = int.from_bytes(data[at : at + 4], "little")
        acc = (_rotl(acc ^ (word * P1 & MASK), 23) * P2 + P3) & MASK
        at += 4
    while at < size:
        acc = (_rotl(acc ^ (data[at] * P5 & MASK), 11) * P1) & MASK
        at += 1
    acc ^= acc >> 33
    acc = (acc * P2) & MASK
    acc ^= acc >> 29
    acc = (acc * P3) & MASK
    return acc ^ (acc >> 32)


def be(value, size):
    return value.to_bytes(size, "big")


# §5: the three fixed layouts.
IDENTITY_LAYOUT = xxh64(
    b"epoch:u32 schema:u64 major:u16 release:u32 seed:u64 profile:u8 fields:u16 "
    b"(name:u16+bytes value:u32+bytes)* media:u16 (sha256 len:u64)* fingerprint:16 cut:Time"
)
END_LAYOUT = xxh64(b"count:u32")
BLOCK_LAYOUT = xxh64(b"key:u8 class:u8 len:u32 form:u8 bitmap cells")

WIRE = {"u8": 1, "u16": 2, "u32": 3, "u64": 4, "i8": 5, "i16": 6, "i32": 7, "i64": 8, "bool": 9}


def descriptor(fields):
    """§5 for a struct. `fields` is [(id, type, bound)]: a type is an integer
    name, "bool", or a nested field list; a bound is None or "index"."""
    out = b"{"
    for field_id, kind, bound in sorted(fields, key=lambda f: f[0]):
        out += descriptor(kind) if isinstance(kind, list) else kind.encode() + b";"
        out += be(field_id, 2) + (bound or "").encode() + b";"
    return out + b"}"


FORMAT = 2


def header(epoch, schema):
    """§1."""
    return b"TOPS" + be(FORMAT, 2) + be(epoch, 4) + be(schema, 8) + be(0, 4)


def chunk(kind_type, path, kind, version, layout, payload):
    """§2."""
    body = kind_type + path + be(kind, 1) + be(version, 2) + be(layout, 8)
    body += be(len(payload), 4) + payload
    return body + be(xxh64(body), 8)


def field(field_id, kind, value):
    """§4: one field of a scalar struct."""
    return be(field_id, 2) + be(WIRE[kind], 1) + be(len(value), 4) + value


def continuation(form=0, digest=0, behaviour_rev=0, segment=255, step=0, position=0):
    """§4.1 CPU address. Segment 255 is reserved for the all-zero absent key."""
    if segment == 255 and any((form, digest, behaviour_rev, step, position)):
        raise ValueError("noncanonical absent continuation")
    return b"".join(
        field(index, kind, be(value, size))
        for index, (kind, size, value) in enumerate(
            (
                ("u16", 2, form),
                ("u64", 8, digest),
                ("u32", 4, behaviour_rev),
                ("u8", 1, segment),
                ("u16", 2, step),
                ("u8", 1, position),
            ),
            1,
        )
    )


def identity(epoch, schema, major, release, seed, profile, fields, media, fingerprint, cut):
    """§3."""
    out = be(epoch, 4) + be(schema, 8) + be(major, 2) + be(release, 4)
    out += be(seed, 8) + be(profile, 1) + be(len(fields), 2)
    for name, value in fields:
        out += be(len(name), 2) + name + be(len(value), 4) + value
    out += be(len(media), 2)
    for digest, size in media:
        out += digest + be(size, 8)
    return out + fingerprint + be(cut[0], 1) + be(cut[1], 8)


def block(key, klass, data, base=None):
    """§6. Pages of 4096 bytes, or 64-byte cells against `base`."""
    unit = 64 if base is not None else 4096
    cells = [data[at : at + unit] for at in range(0, len(data), unit)]
    if base is not None:
        cells = [bytes(a ^ b for a, b in zip(cell, base[i * unit :])) for i, cell in enumerate(cells)]
    bitmap = bytearray((len(cells) + 7) // 8)
    body = b""
    for index, cell in enumerate(cells):
        if any(cell):
            bitmap[index // 8] |= 1 << (index % 8)
            body += cell
    form = 0 if base is None else 1
    return be(key, 1) + be(klass, 1) + be(len(data), 4) + be(form, 1) + bytes(bitmap) + body


def chunks(image):
    """§8 step 2: every chunk as (type, path, kind, version, layout, payload).
    Raises ValueError on an unsupported header or invalid chunk framing."""
    if len(image) < 22 or image[:4] != b"TOPS" or image[18:22] != bytes(4):
        raise ValueError("invalid File header")
    version = int.from_bytes(image[4:6], "big")
    if version != FORMAT:
        raise ValueError(f"unsupported File version {version}")
    at, result = 22, []
    while True:
        if at + 23 > len(image):
            raise ValueError("truncated chunk header")
        size = int.from_bytes(image[at + 19 : at + 23], "big")
        end = at + 23 + size
        if end + 8 > len(image):
            raise ValueError("chunk runs past the file")
        if xxh64(image[at:end]) != int.from_bytes(image[end : end + 8], "big"):
            raise ValueError("checksum")
        row = (
            image[at : at + 4],
            image[at + 4 : at + 8],
            image[at + 8],
            int.from_bytes(image[at + 9 : at + 11], "big"),
            int.from_bytes(image[at + 11 : at + 19], "big"),
            image[at + 23 : end],
        )
        at = end + 8
        if row[0] == b"END ":
            if at != len(image) or row[5] != be(len(result), 4):
                raise ValueError("end marker")
            return result
        result.append(row)
