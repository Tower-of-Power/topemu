#!/usr/bin/env python3
"""Generate the private TLCS-900/H qualification corpus and print its manifest."""

import copy
import hashlib
import json
import os
import random
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
LUA = Path(__file__).with_name("tlcs900h_mame.lua").resolve()
MAME_REVISION = "0.289 (mame0289-dirty)"
MAME_SHA256 = "fcb54790e1837ed653020dc25a4e51d9ba7288d789cf556299d5d4d2cf2f3bc1"
# The pinned executable is the unmodified distribution build of MAME, member
# usr/lib/mame/mame of this package. The "-dirty" suffix in MAME_REVISION is
# the package's own build string; nothing in this project patched MAME. The
# generator drives that executable directly with tools/tlcs900h_mame.lua and
# does not use the MAME-for-ai harness. docs/tools/MAME-NGPC-PRODUCER.md has
# the recipe to fetch and verify this build.
MAME_BUILD = {
    "distribution": "Arch Linux package mame 0.289-1 (x86_64)",
    "package_archive": (
        "https://archive.archlinux.org/packages/m/mame/mame-0.289-1-x86_64.pkg.tar.zst"
    ),
    "package_member": "usr/lib/mame/mame",
    "package_build_date": "2026-07-31T06:25:03Z",
    "patches": [],
    "mame_for_ai": None,
    "recipe": "docs/tools/MAME-NGPC-PRODUCER.md",
}
BIOS_SHA1 = "edc13192054a59be49c6d55f83b70e2510968e86"
TOSHIBA_MAPS = (
    "https://toshiba.semicon-storage.com/info/docget.jsp?did=7765&prodName=TMP95C061BDFG"
)
COMMAND = ["python3", "tools/generate_tlcs900h_vectors.py"]
MAME_ARGS = [
    "ngpc", "-noreadconfig", "-noplugins", "-rompath", ".",
    "-debug", "-debugger", "none", "-autoboot_delay", "0",
    "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
]

PC, DATA, SP = 0x4100, 0x51FC, 0x5200
EDGES = (0, 1, 7, 0x0F, 0x3F, 0x40, 0x7F, 0x80, 0x81, 0xFE, 0xFF,
         0x55, 0xAA, 0x10, 0x99, 0xC0)
GENERAL = ("xwa", "xbc", "xde", "xhl")
SHARED = ("xix", "xiy", "xiz", "xnsp", "xssp")
DMA = ("source", "destination", "count", "mode")
PREFIX = ("pc", "sr", "f_alt", "bank")


def flatten(state):
    return (
        [state[name] for name in PREFIX]
        + [bank[name] for bank in state["banks"] for name in GENERAL]
        + [state[name] for name in SHARED]
        + [channel[name] for channel in state["dma"] for name in DMA]
    )


def read_registers(values):
    fields = iter(values)
    state = {name: next(fields) for name in PREFIX}
    state["banks"] = [{name: next(fields) for name in GENERAL} for _ in range(4)]
    state.update({name: next(fields) for name in SHARED})
    state["dma"] = [{name: next(fields) for name in DMA} for _ in range(4)]
    if next(fields, None) is not None:
        raise ValueError("unexpected register fields in capture")
    return state


def block(address, data):
    return {"address": address, "bytes": data.hex()}


@dataclass(frozen=True)
class Case:
    form: str
    index: int
    opcode: bytes
    registers: dict
    data: bytes

    @property
    def id(self):
        return f"{self.form}-{self.index:02}"

    @property
    def stream(self):
        # A PUSH immediate sentinel starts at fall-through and the JR target.
        return (self.opcode + b"\x09\xd5" * 8)[:16]

    def stimulus(self):
        return {
            "id": self.id,
            "instruction": self.opcode.hex(),
            "initial": self.registers,
            "memory_initial": [block(PC, self.stream), block(DATA, self.data)],
        }

    def wire(self):
        registers = " ".join(f"{value:x}" for value in flatten(self.registers))
        return f"{self.stream.hex()} {DATA:x} {self.data.hex()} {registers}\n"


def seed_cases():
    rng = random.Random(900)
    for index, value in enumerate(EDGES):
        bank = index % 4
        flags = ((index * 0x15) & 0x97) | ((index & 1) << 6)
        state = {
            "pc": PC,
            "sr": 0xF800 | (bank << 8) | flags,
            "f_alt": (~flags) & 0xD7,
            "bank": bank,
            "banks": [{name: rng.getrandbits(32) for name in GENERAL} for _ in range(4)],
            "xix": SP,
            "xiy": rng.getrandbits(32),
            "xiz": rng.getrandbits(32),
            "xnsp": SP + 8,
            "xssp": SP,
            "dma": [dict.fromkeys(DMA, 0) for _ in range(4)],
        }
        selected = state["banks"][bank]
        selected["xwa"] = (selected["xwa"] & ~0xFF) | value
        next_bank = (bank + 1) % 4
        data = bytes((0x12, 0x34, 0x56, 0x78, value, 0xF8 | next_bank,
                      0x9A, 0xBC, 0xDE, 0xF0, 0x11, 0x22))
        sr_data = data[:4] + bytes((value & 0xD7,)) + data[5:]
        forms = (
            ("nop", bytes.fromhex("00")),
            ("ld-a-imm", bytes((0x21, value ^ 0xFF))),
            ("ld-wa-imm", bytes((0x30, value, value ^ 0xFF))),
            ("ld-xbc-imm", bytes((0x41, value, 0xFF, 0, value ^ 0xFF))),
            ("add-a-a", bytes.fromhex("c981")),
            ("rcf", bytes.fromhex("10")),
            ("ex-f-alt", bytes.fromhex("16")),
            ("ldf", bytes((0x17, next_bank))),
            ("incf", bytes.fromhex("0c")),
            ("decf", bytes.fromhex("0d")),
            ("push-a", bytes.fromhex("14")),
            ("pop-a", bytes.fromhex("15")),
            ("push-sr", bytes.fromhex("02")),
            ("pop-sr", bytes.fromhex("03")),
            ("jr-z", bytes.fromhex("6606")),
            ("inc-xix-mem", bytes.fromhex("8461")),
        )
        for form, opcode in forms:
            yield Case(form, index, opcode, state, sr_data if form == "pop-sr" else data)


def successor(case):
    taken = case.form == "jr-z" and case.registers["sr"] & 0x40
    return PC + len(case.opcode) + (6 if taken else 0)


def read_capture(path, cases):
    with path.open(encoding="ascii") as output:
        for case in cases:
            before = output.readline().split()
            if before[:1] != ["before"] or read_registers(
                [int(value, 16) for value in before[1:]]
            ) != case.registers:
                raise ValueError(f"{case.id}: injected state differs: {before}")

            events, accesses, fetched = [], set(), set()
            stream = case.stream
            data = bytearray(case.data)
            for line in output:
                kind, *fields = line.split()
                if kind == "after":
                    break
                if kind not in {"read", "write"}:
                    raise ValueError(f"{case.id}: unexpected capture row: {line.rstrip()}")
                address, value, mask = (int(field, 16) for field in fields)
                if mask != 0xFF:
                    raise ValueError(f"{case.id}: unexpected byte mask {mask:#x}")
                if PC <= address < PC + len(stream) and kind == "read":
                    region = "instruction-stream"
                    if stream[address - PC] != value:
                        raise ValueError(f"{case.id}: instruction stream differs")
                    fetched.add(address)
                elif DATA <= address < DATA + len(data):
                    region = "data"
                    if kind == "write":
                        data[address - DATA] = value
                    elif data[address - DATA] != value:
                        raise ValueError(f"{case.id}: traced read disagrees with RAM")
                    accesses.add((address, kind, value))
                else:
                    raise ValueError(f"{case.id}: access outside synthetic fixture: {address:#x}")
                events.append(event(kind, address, value) | {"region": region, "cycle": None})
            else:
                raise ValueError(f"{case.id}: capture ended during instruction")

            if not fetched.issuperset(range(PC, PC + len(case.opcode))):
                raise ValueError(f"{case.id}: capture missed part of the cold instruction stream")
            final = read_registers([int(value, 16) for value in fields])
            if final["pc"] != successor(case):
                raise ValueError(f"{case.id}: unexpected retirement PC {final['pc']:#x}")
            kind, *fields = output.readline().split()
            if kind != "data" or bytes(int(field, 16) for field in fields) != data:
                raise ValueError(f"{case.id}: tapped writes disagree with final RAM")
            yield case.stimulus() | {
                "final": final,
                "memory_final": [block(DATA, data)],
                "data_accesses": [event(kind, address, value) for address, kind, value
                                  in sorted(accesses)],
                "bus_events": events,
            }
        if output.read() != "done\n":
            raise ValueError("capture contains extra or incomplete results")


def event(kind, address, value):
    return {"kind": kind, "address": address, "value": value}


def manual_fixtures(cases):
    selections = {
        "nop-00": "Appendix B, instruction list 7, NOP",
        "ld-a-imm-02": "Appendix B, instruction list 1, LD R,n and register codes",
        "push-a-06": "Appendix B, instruction list 1, PUSH A",
        "pop-a-07": "Appendix B, instruction list 1, POP A",
        "jr-z-00": "Appendix B, instruction list 9, JR cc,d8 and condition Z",
        "jr-z-01": "Appendix B, instruction list 9, JR cc,d8 and condition Z",
    }
    for case in cases:
        if case.id not in selections:
            continue
        state = copy.deepcopy(case.registers)
        data = bytearray(case.data)
        accesses = []
        state["pc"] = successor(case)
        selected = state["banks"][state["bank"]]
        if case.form == "ld-a-imm":
            selected["xwa"] = (selected["xwa"] & ~0xFF) | case.opcode[1]
        if case.form == "push-a":
            state["xssp"] -= 1
            data[SP - 1 - DATA] = selected["xwa"] & 0xFF
            accesses = [event("write", SP - 1, data[SP - 1 - DATA])]
        if case.form == "pop-a":
            state["xssp"] += 1
            selected["xwa"] = (selected["xwa"] & ~0xFF) | data[SP - DATA]
            accesses = [event("read", SP, data[SP - DATA])]
        yield case.stimulus() | {
            "final": state,
            "memory_final": [block(DATA, data)],
            "data_accesses": accesses,
            "bus_events": None,
            "reference": selections[case.id],
        }


def verify_version(mame):
    result = subprocess.run([str(mame), "-version"], capture_output=True, text=True, timeout=60)
    if result.returncode or result.stdout.strip() != MAME_REVISION:
        raise ValueError(f"MAME_BIN must report version {MAME_REVISION!r}: {result.stdout!r}")


def capture(mame, bios, cases):
    scratch = os.environ.get("TLCS900H_SCRATCH_DIR") or os.path.join(
        os.path.expanduser("~"), ".cache", "tlcs900h-vectors"
    )
    os.makedirs(scratch, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="tlcs900h-", dir=scratch) as temporary:
        path = Path(temporary)
        (path / "ngpc").mkdir()
        (path / "ngpc" / "ngpcbios.rom").write_bytes(bios)
        (path / "cases.txt").write_text("".join(case.wire() for case in cases), encoding="ascii")
        command = [str(mame), *MAME_ARGS, "-autoboot_script", str(LUA)]
        result = subprocess.run(command, cwd=path, capture_output=True, text=True, timeout=180)
        if result.returncode or "[LUA ERROR]" in result.stdout + result.stderr:
            raise ValueError(f"MAME failed:\n{result.stdout}{result.stderr}")
        return list(read_capture(path / "capture.txt", cases))


def publish(directory, name, provenance, vectors):
    header = {
        "format": "tlcs900h-single-step",
        "version": 1,
        "suite": name.removesuffix(".jsonl"),
        "entry": "cold",
        "boundary": "one-instruction",
        "bus_clock": None,
        "provenance": provenance | {"generation_command": COMMAND},
    }
    directory.mkdir(parents=True, exist_ok=True)
    destination = directory / name
    with tempfile.NamedTemporaryFile(mode="wb", dir=directory, delete=False) as output:
        temporary = Path(output.name)
        try:
            digest = hashlib.sha256()
            for record in [header, *vectors]:
                line = (json.dumps(record, sort_keys=True, separators=(",", ":")) + "\n").encode()
                output.write(line)
                digest.update(line)
            output.close()
            temporary.replace(destination)
        finally:
            temporary.unlink(missing_ok=True)
    print(f"{digest.hexdigest()}  {name}")


def main():
    directory = (Path(os.environ["TOP_CORPUS_DIR"]) / "oracles" / "tlcs900h").resolve()
    if directory.is_relative_to(ROOT):
        raise ValueError("TOP_CORPUS_DIR must put vectors outside the repository")
    mame = Path(os.environ["MAME_BIN"]).resolve()
    with mame.open("rb") as binary:
        if hashlib.file_digest(binary, "sha256").hexdigest() != MAME_SHA256:
            raise ValueError(f"MAME_BIN must match the pinned {MAME_REVISION} binary")
    verify_version(mame)
    bios = Path(os.environ["NGPC_BIOS"]).read_bytes()
    if len(bios) != 65536 or hashlib.sha1(bios).hexdigest() != BIOS_SHA1:
        raise ValueError("NGPC_BIOS must match the pinned NGPC BIOS SHA-1")

    cases = list(seed_cases())
    observed = capture(mame, bios, cases)
    manual = list(manual_fixtures(cases))
    by_id = {vector["id"]: vector for vector in observed}
    for fixture in manual:
        match = by_id[fixture["id"]]
        for field in ("final", "memory_final", "data_accesses"):
            if fixture[field] != match[field]:
                raise ValueError(f"{fixture['id']}: independent fixture disagrees on {field}")

    publish(directory, "mame-ngpc-v1.jsonl", {
        "producer": "MAME NGPC Lua debugger",
        "revision": MAME_REVISION,
        "binary_sha256": MAME_SHA256,
        "confidence": "single-source (MAME)",
        "options": {
            "arguments": [*MAME_ARGS, "-autoboot_script", "tools/tlcs900h_mame.lua"],
            "campaign": "seed-v1",
            "bios_sha1": BIOS_SHA1,
            "build": MAME_BUILD,
            "lua_sha256": hashlib.sha256(LUA.read_bytes()).hexdigest(),
            "cartridge": None,
            "capture": "maincpu program-space byte taps",
        },
    }, observed)
    publish(directory, "toshiba-manual-v1.jsonl", {
        "producer": "Toshiba TLCS-900/H CPU manual fixtures",
        "revision": "2001-03-16, Appendix B",
        "confidence": "official",
        "options": {"reference": TOSHIBA_MAPS, "campaign": "seed-v1"},
    }, manual)
    print(f"Generated {len(observed)} MAME vectors and {len(manual)} manual fixtures.",
          file=sys.stderr)


if __name__ == "__main__":
    try:
        main()
    except (OSError, KeyError, ValueError, StopIteration, subprocess.TimeoutExpired) as error:
        sys.exit(f"TLCS-900/H generation failed: {error}")
