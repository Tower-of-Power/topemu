#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Check built media independently of the generator and guest checksum loop."""
import json
from pathlib import Path
from struct import unpack_from
import sys


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check(out, offsets):
    disc = (out / "pure-disc.bin").read_bytes()
    cart = (out / "mode1.32x").read_bytes()
    d = offsets["disc"]
    c = offsets["cart"]
    sh = offsets["sh"]
    stream = offsets["stream"]
    require(len(disc) == d["sector_count"] * d["sector_bytes"], "disc size")
    require(len(cart) == c["bytes"], "cart size")
    cooked = bytearray()
    for lba in range(d["sector_count"]):
        start = lba * d["sector_bytes"]
        minute, rem = divmod(150 + lba, 60 * 75)
        second, frame = divmod(rem, 75)
        msf = bytes(int(f"{part:02d}", 16) for part in (minute, second, frame))
        require(disc[start:start+16] == b"\0" + b"\xff" * 10 + b"\0" + msf + b"\x01",
                f"raw Mode 1 header at LBA {lba}")
        start += d["user_offset"]
        cooked.extend(disc[start:start+d["user_bytes"]])

    def extent(name):
        item = d[name]
        start = item["cooked_offset"]
        require(start == item["lba"] * d["user_bytes"], f"{name} cooked offset")
        require(item["raw_offset"] == item["lba"] * d["sector_bytes"] + d["user_offset"],
                f"{name} raw offset")
        return cooked[start:start+item["bytes"]]

    require(cooked[:16] == b"SEGADISCSYSTEM  ", "disc system identifier")
    require(cooked[0x100:0x110] == b"SEGA 32X        ", "disc target hint")
    require(not any(cooked[0x200:d["ip"]["cooked_offset"]]), "authored zero boot area")
    for field, name in ((0x30, "ip"), (0x40, "sp")):
        item = d[name]
        require(unpack_from(">4I", cooked, field) == (item["cooked_offset"], item["bytes"], 0, 0),
                f"{name} descriptor")

    ip, sp, payload = extent("ip"), extent("sp"), extent("sh")
    parameters = (
        int(sh["sdram_destination"], 16), sh["bytes"],
        int(sh["master_entry"], 16), int(sh["slave_entry"], 16),
        int(sh["master_vbr"], 16), int(sh["slave_vbr"], 16),
    )
    require(unpack_from(">6I", ip, d["ip_parameters_offset"]) == parameters, "IP parameter block")
    draw = offsets["draw_page"]
    require(draw == {"parameters_offset": 0x18, "payload_offset": 0x38}, "draw-page offsets")
    require(len(payload) == sh["bytes"] <= 0x20000 - draw["payload_offset"],
            "SH payload fits the draw page")
    require(cart[c["sh_offset"]:] == payload, "cart SH payload matches disc")
    require(cart[0x100:0x110] == b"SEGA 32X        " and cart[0x190:0x192] == b"JC",
            "Mode 1 cart identifiers")
    require(unpack_from(">I", cart, 4)[0] == c["reset_entry"], "cart reset entry")
    require(unpack_from(">8I", cart, c["header_offset"]+16) == (0, c["sh_offset"], *parameters),
            "Mode 1 cart SH header")

    words = unpack_from(f'>{stream["words"]}H', sp, stream["sp_offset"])
    require(words == tuple(0x8123 + 0x101 * i for i in range(32)), "SP sequence words")
    require(cart[c["sp_offset"]:c["sp_offset"]+stream["sp_offset"]+2*len(words)]
            == sp[:stream["sp_offset"]+2*len(words)], "cart SP matches disc")
    # Evaluate the polynomial directly, in reverse order, with unbounded
    # integers. The SH loop instead consumes DMA words in order with wrapping.
    checksum = sum(word * 3**power for power, word in enumerate(reversed(words))) % 2**32
    require(checksum == int(stream["checksum"], 16), "independent DMA checksum")
    sum_offset = stream["main_expected_sum_offset"]
    for main in (ip, cart[c["main_offset"]:]):
        require(unpack_from(">I", main, sum_offset)[0] == checksum, "Main checksum expectation")

    doubles = out / "doubles"
    for name, size in (("cd-bios", 0x20000), ("x32-vectors", 0x100),
                       ("sh-master", 0x800), ("sh-slave", 0x400)):
        require((doubles / f"{name}.bin").stat().st_size == size, f"{name} double size")
    print(f"Verified media offsets, matching SP/SH payloads and {len(words)}-word checksum {checksum:#010x}")


if __name__ == "__main__":
    offsets = json.loads(Path(__file__).with_name("offsets.json").read_text())
    check(Path(sys.argv[1]), offsets)
