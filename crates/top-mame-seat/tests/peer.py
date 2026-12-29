#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Independent MS01 peer. The system name selects a synthetic failure mode."""

import os
import struct
import sys
import time
from pathlib import Path

mode = sys.argv[1]
assert Path("boot.lua").is_file()
assert sys.argv[sys.argv.index("-pluginspath") + 1] == "."
assert "-noreadconfig" in sys.argv and "-noautosave" in sys.argv
assert Path(sys.argv[sys.argv.index("-rompath") + 1]).resolve() != Path.cwd()
if mode == "defaults":
    assert sys.argv[4] == "-noreadconfig"
if mode == "slots":
    assert sys.argv[4:sys.argv.index("-noreadconfig")] == [
        "-cart", "example", "-joy1", "joy", "-joy2", "paddles",
    ]
if mode == "media":
    noread = sys.argv.index("-noreadconfig")
    cart = sys.argv.index("-cart")
    flop1 = sys.argv.index("-flop1")
    assert cart < flop1 < noread
    assert sys.argv[cart + 1] == "frogger"
    assert sys.argv[flop1 + 1] == "/roms/frogger.d64"
# A second seat sharing the working tree would fail here.
Path("private").touch(exist_ok=False)
source = open("/dev/fd/3", "rb")
sink = open("/dev/fd/4", "wb")
print("Synthetic startup diagnostics", flush=True)
period = (10 if mode == "fast" else 20) * 10**15
generation = None
sequence = edge = first = 0


def text(value):
    return bytes([len(value)]) + value.encode("ascii")


def guest_time():
    # This peer's guest clock outruns the sound tap by 60 ms per credit.
    elapsed = edge * period * (4 if mode == "drift" else 1)
    if mode == "retime" and edge:
        elapsed = (16 + (edge - 1) * 10) * 10**15
    return divmod(61 * 10**18 + 990 * 10**15 + elapsed, 10**18)


def stamp():
    return struct.pack("<QQQ", 42 + edge, *guest_time())


def grid():
    if mode == "retime":
        # 62.5 Hz, then 100 Hz, with a transient outside the MCP duration limit.
        interval = {0: 16 * 10**15, 3: 1}.get(edge, 10 * 10**15)
        return struct.pack("<QIII", interval, 2, 1, 48000)
    if mode == "rot90":
        return struct.pack("<QIII", period, 3, 2, 48000)
    return struct.pack("<QIII", period, 2, 1, 48000)


def hello():
    version = "0.288" if mode == "old" else "0.289"
    orient = b"\x01" if mode == "rot90" else b"\x00"
    return (
        b"".join(map(text, ("mame", version, "synthetic", mode, ":screen")))
        + stamp()
        + grid()
        + orient
    )


def block(size, pair):
    global first
    header = struct.pack("<QQQI", *guest_time(), first + int(mode == "gap"), size)
    first += size
    return header + struct.pack("<ff", *pair) * size


def field(body):
    global edge
    soft, left, right = struct.unpack("<BHH", body)
    edge += 2 if mode == "jump" else 1
    if mode == "rot90":
        pixels = b"".join(
            struct.pack("<BBBB", i, i + 10, i + 20, 0) for i in range(1, 7)
        )
    else:
        pixels = struct.pack("<HBBHBB", left, soft, 0, right, edge % 256, 0)
    data = struct.pack("<Q", edge) + stamp() + grid() + pixels
    if mode == "retime":
        return data + struct.pack("<I", 1) + block(768 if edge == 1 else 480, (0.0, 0.0))
    if mode == "silent" or (mode == "fast" and edge % 2):
        return data + struct.pack("<I", 0)
    data += struct.pack("<I", 2) + block(2, (0.25, -0.5))
    data += block(958, (float("nan") if mode == "nan" else 2.0, -2.0))
    return data + (b"!" if mode == "trailing" else b"")


while prefix := source.read(4):
    size, = struct.unpack("<I", prefix)
    if mode == "hangload" and size > 65536:
        time.sleep(60)
    data = source.read(size)
    magic, op, nonce, seq, cut = struct.unpack("<4sBQQQ", data[:29])
    header, body = data[:29], data[29:]
    if generation is None:
        assert op == 1
        generation = nonce
    sequence += 1
    assert (magic, nonce, seq, cut) == (b"MS01", generation, sequence, edge)
    status = 0
    if op == 1:
        if mode == "hangopen":
            time.sleep(60)
        if mode != "keyboard":
            assert body == (
                text(":mono") + b"\x00" + text(":mono") + b"\x00\x02"
                + b"\x00\x02" + text(":SYSTEM") + struct.pack("<I", 1) + text("COIN1")
                + b"\x01\x08" + text(":P2") + struct.pack("<I", 128) + text("P2_BUTTON1")
            )
        result = hello()
    elif op == 2:
        if mode == "refusal":
            header += b"\x01"
            sink.write(struct.pack("<I", len(header)) + header)
            sink.flush()
            continue
        if mode == "crash":
            os._exit(9)
        if mode == "hang":
            time.sleep(60)
        if mode == "oversize":
            sink.write(b"\xff" * 4)
            sink.flush()
            break
        if mode == "stale":
            header = header[:5] + struct.pack("<Q", nonce ^ 1) + header[13:]
        if mode == "sequence":
            header = header[:13] + struct.pack("<Q", seq - 1) + header[21:]
        result = field(body)
    elif op == 3:
        assert not body
        print("Synthetic teardown diagnostics", flush=True)
        edge = first = 0
        result = hello()
    elif op == 4:
        assert not body
        result = stamp() + b"opaque\x00" + (bytes(2**21) if mode == "hangload" else b"")
        if mode == "nosave" or (mode == "firstsave" and edge > 1):
            status, result = 1, b""
    elif op == 5:
        edge, frame, sec, attos, first = struct.unpack("<5Q", body[:40])
        assert body[40:] == b"opaque\x00"
        assert frame == 42 + edge and (sec, attos) == guest_time()
        if mode == "badload":
            edge += 1
        result = stamp() + grid()
        if mode == "badloadgrid":
            result = stamp() + struct.pack("<QIII", period, 0, 1, 48000)
    elif op == 8 and mode == "badtape":
        assert body == b"\x01" + text(":cassette")
        # A success reply to play cannot report a stopped deck.
        result = b"\x00" + text(":cassette") + struct.pack("<ddBBB", 0, 30, 0, 1, 1)
    elif op == 6 and body == text(":cpu") + text("PC"):
        result = struct.pack("<Q", edge + 0x1234)
    elif op == 7 and body == text(":cpu") + text("program") + struct.pack("<IH", 100, 3):
        result = b"\x00\xff\x01"
    else:
        status, result = 1, b""
    response = header + bytes([status]) + result
    sink.write(struct.pack("<I", len(response)))
    sink.write(response[:11])
    sink.flush()
    if mode == "partial" and op == 2:
        break
    sink.write(response[11:])
    sink.flush()
