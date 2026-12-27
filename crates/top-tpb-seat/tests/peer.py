#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""A media-free TPB1 port with strict request checks and injected failures."""

import json
import os
import struct
import sys
import time

mode = os.environ["TPB_TEST_MODE"]
assert sys.argv[1:] == ([] if mode == "noargs" else ["--topemu-bridge"])
stdin, stdout = sys.stdin.buffer, sys.stdout.buffer
names = ["Right"] + [f"key{i}" for i in range(62)] + ["A"]
pads = [[], []]
frame = 0
color = 0
opened = False
rgba = mode != "rgb"
ok = {"ok": True}


def respond(header, binary=b""):
    data = json.dumps(header).encode()
    stdout.write(struct.pack("<4sII", b"TPB1", len(data), len(binary)))
    stdout.write(data)
    stdout.write(binary)
    stdout.flush()


def hello():
    if mode == "hangopen":
        time.sleep(60)
    if mode == "stderr":
        sys.stderr.buffer.write(b"!" * 260000 + b"END")
        sys.stderr.buffer.flush()
    info = dict(ok, protocol=1, name="Test port", width=2, height=1,
                fps_num=120000, fps_den=2002, audio_rate_hz=44100,
                audio_channels=2, pixel_format="rgba32" if rgba else "rgb24",
                buttons=names, capabilities=["inspect", "state", "future", "memory"],
                future="ignored")
    info.update({
        "tier1": {"capabilities": []},
        "version": {"protocol": 2},
        "duplicate": {"buttons": ["a", "A"]},
        "features": {"capabilities": ["state", "State"]},
        "many": {"buttons": names + ["extra"]},
        "long": {"buttons": ["é" * 65]},
        "wide": {"width": 4096, "height": 2161},
        "fps": {"fps_den": 0},
        "speed": {"fps_num": 2002001},
        "channels": {"audio_channels": 1},
        "rate": {"audio_rate_hz": 7999},
        "format": {"pixel_format": "xrgb8888"},
    }.get(mode, {}))
    respond(info, b"?" if mode == "surplus" else b"")


def picture(load=False):
    width = 1 if frame == 2 else 2
    pixel = bytes([frame, color, 0xA7]) + (b"\x11" if rgba else b"")
    video = pixel * width
    if load and (mode != "full" or not frame):
        video = b""
    h = dict(ok, frame_count=frame, width=width, height=1, video_bytes=len(video))
    if load:
        if mode == "badload":
            h["frame_count"] += 1
        if mode == "badsize":
            h["width"] += 1
        respond(h, video)
        return
    pcm = struct.pack("<hh", -32768, 32767) + struct.pack("<hh", 0x1234, -2)
    if frame == 2:
        pcm = b""
    if frame == 3:
        pcm = pcm[:4]
    if mode == "alignment":
        pcm += b"!"
    h["audio_bytes"] = len(pcm)
    if mode == "jump" and frame == 2:
        h["frame_count"] = 1
    if mode == "length":
        h["video_bytes"] -= 1
    if mode == "geometry":
        h["height"] = 4097
    if mode == "overflow":
        h["audio_bytes"] = 2**64 - 1
    if mode == "crash":
        sys.exit(7)
    if mode == "hang":
        time.sleep(60)
    if mode == "partial":
        stdout.write(struct.pack("<4sII", b"TPB1", 11, 40) + b'{"ok":true}x')
        sys.exit(0)
    if mode == "badmagic":
        stdout.write(b"junk")
        stdout.flush()
        return
    if mode == "oversize":
        stdout.write(struct.pack("<4sII", b"TPB1", 1, (64 << 20) + 1))
        stdout.flush()
        return
    if mode == "badrefusal":
        respond({"ok": False, "error": "failed"}, b"x")
        return
    respond(h, video + pcm)


while True:
    prefix = stdin.read(12)
    if not prefix:
        break
    magic, j, b = struct.unpack("<4sII", prefix)
    assert magic == b"TPB1" and 1 <= j <= 4 << 20 and b <= 64 << 20
    request = json.loads(stdin.read(j))
    body = stdin.read(b)
    cmd = request["cmd"]
    assert cmd == "load_state" or not body
    assert opened or cmd == "hello"
    if cmd == "hello":
        assert request == {"cmd": "hello", "protocol": 1} and not opened
        opened = True
        hello()
    elif cmd == "set_input":
        player, buttons = request["player"], request["buttons"]
        assert player in (0, 1) and all(s in ("Right", "A") for s in buttons)
        assert len(set(buttons)) == len(buttons)
        pads[player] = buttons
        respond(ok)
    elif cmd == "step":
        assert request == {"cmd": "step", "frames": 1}
        frame += 1
        color = int("Right" in pads[0]) + 2 * ("A" in pads[0]) + 4 * ("A" in pads[1])
        picture()
    elif cmd == "reset":
        frame = color = 0
        pads = [[], []]
        respond(dict(ok, frame_count=1 if mode == "badreset" else 0))
    elif cmd == "inspect":
        if mode == "stderr":
            sys.exit(7)
        query = request.get("query", "absent")
        if query == "deny":
            respond({"ok": False, "error": "unknown variable"})
        elif query == "null":
            respond(dict(ok, data=None))
        elif mode == "missing":
            respond(ok)
        else:
            respond(dict(ok, data=dict(query=query, frame=frame, pads=pads, color=color)))
    elif cmd == "save_state":
        if mode == "refuse":
            respond({"ok": False, "error": "busy"})
        elif mode == "hangload":
            respond(ok, bytes(4 << 20))
            time.sleep(60)
        else:
            respond(ok, struct.pack("<QBB", frame, color, 255))
    elif cmd == "load_state":
        frame, color, marker = struct.unpack("<QBB", body)
        assert marker == 255
        pads = [[], []]
        picture(load=True)
    elif cmd == "shutdown":
        respond(ok)
        break
    else:
        raise AssertionError(cmd)
