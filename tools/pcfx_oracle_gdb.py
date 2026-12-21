# SPDX-License-Identifier: MPL-2.0
"""Run inside GDB against the pinned PCFXemu debug build."""

import hashlib
import json
import os
from pathlib import Path

import gdb


DISPATCH = "v810_oploop.inc:141"
ACCESS = {
    "mem_rbyte": ("mem", "r", 1),
    "mem_rhword": ("mem", "r", 2),
    "mem_rword": ("mem", "r", 4),
    "mem_wbyte": ("mem", "w", 1),
    "mem_whword": ("mem", "w", 2),
    "mem_wword": ("mem", "w", 4),
    "port_rbyte": ("io", "r", 1),
    "port_rhword": ("io", "r", 2),
    "port_wbyte": ("io", "w", 1),
    "port_whword": ("io", "w", 2),
}


class Probe(gdb.Breakpoint):
    hit = None

    def stop(self):
        Probe.hit = self.location
        return True


def cpu_global(name):
    return gdb.parse_and_eval(f"'v810_cpu.c'::{name}")


def board_bytes(name, size):
    address = gdb.parse_and_eval(f"'core.c'::{name}")
    return bytes(gdb.selected_inferior().read_memory(int(address), size))


def words(values):
    return [int(values[index]) for index in range(32)]


def is_cpu_data_access():
    frame = gdb.newest_frame().older()
    while frame:
        name = frame.name()
        if name in ACCESS or name in {"V810_RDOP", "V810_RDOP_Slow", "pcfx_event_handler"}:
            return False
        if name == "V810_Run_Accurate":
            return True
        frame = frame.older()
    return False


def resume(command):
    Probe.hit = None
    gdb.execute(command)
    return Probe.hit


def capture():
    end_pc = int(os.environ["TOP_PCFX_STOP_PC"], 16)
    hooks = [Probe(name, internal=True) for name in (DISPATCH, "KING_EndFrame", *ACCESS)]
    events = []
    instructions = 0
    hit = resume("run")
    while hit and hit != "KING_EndFrame":
        if hit == DISPATCH:
            pc = int(cpu_global("PC"))
            if not events:
                if pc != 0xFFFFFFF0 or any(board_bytes("RAM", 0x200000)):
                    raise ValueError("expected reset PC and zero main RAM")
                rom = board_bytes("BIOSROM", 0x100000)
                if hashlib.sha256(rom).hexdigest() != os.environ["TOP_PCFX_BOOT_SHA256"]:
                    raise ValueError("loaded BIOS differs from the fixture")
            events.append({
                "kind": "cpu",
                "cycle": int(gdb.parse_and_eval("timestamp_rl")),
                "pc": pc,
                "op": int(gdb.parse_and_eval("tmpop")),
                "gpr": words(cpu_global("P_REG")),
                "sys": words(cpu_global("S_REG")),
            })
            if pc == end_pc:
                for hook in hooks:
                    hook.delete()
                gdb.execute("continue")
                return events
            instructions += 1
            if instructions >= 256:
                raise ValueError("fixture did not reach stop PC within 256 dispatches")
        elif is_cpu_data_access():
            space, direction, width = ACCESS[hit]
            cycle = int(gdb.parse_and_eval("*timestamp"))
            address = int(gdb.parse_and_eval("A"))
            if direction == "r":
                for hook in hooks:
                    hook.enabled = False
                result = gdb.FinishBreakpoint(internal=True)
                gdb.execute("continue")
                if result.return_value is None:
                    raise ValueError(f"{hit} did not return a readable value")
                value = int(result.return_value)
                for hook in hooks:
                    hook.enabled = True
            else:
                value = int(gdb.parse_and_eval("V"))
            events.append({
                "kind": "bus", "cycle": cycle, "space": space,
                "direction": direction, "width": width, "address": address,
                "value": value,
            })
        hit = resume("continue")
    raise ValueError("fixture did not reach stop PC before first field ended")


try:
    trace = capture()
    with Path("trace.jsonl").open("x", encoding="ascii", newline="\n") as output:
        output.write("pcfx-trace-v1\n")
        for event in trace:
            output.write(json.dumps(event, sort_keys=True, separators=(",", ":")) + "\n")
except (gdb.error, OSError, ValueError) as error:
    gdb.write(f"PC-FX oracle: {error}\n", gdb.STDERR)
    gdb.execute("quit 1")
