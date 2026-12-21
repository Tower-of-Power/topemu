"""Extract the canonical reset trace and mono PCM from one capture run."""

import csv
import re
import struct
import wave
from pathlib import Path


def main():
    raw_trace = Path("boot.trace").read_text(encoding="ascii")
    trace = re.findall(r"^([0-9A-F]{4}),([0-9A-F]{2})$", raw_trace, re.MULTILINE)
    if not trace or trace[0] != ("FD23", "00") or len({v for _, v in trace}) < 2:
        raise ValueError("Missing reset trace or VCOUNT changes")
    reset_csv = "pc,vcount\n" + "".join(f"{pc.lower()},{v.lower()}\n" for pc, v in trace)
    Path("reset.csv").write_bytes(reset_csv.encode("ascii"))

    with wave.open("tone.wav", "rb") as wav:
        if (wav.getnchannels(), wav.getsampwidth(), wav.getframerate()) != (1, 2, 48000):
            raise ValueError("Expected 48 kHz mono signed 16-bit PCM")
        samples = wav.readframes(wav.getnframes())
    if len(set(struct.iter_unpack("<h", samples))) < 2:
        raise ValueError("Missing POKEY tone")
    Path("pokey.s16le").write_bytes(samples)

    with Path("inputs.csv").open(newline="", encoding="ascii") as file:
        inputs = list(csv.DictReader(file))
    if len(inputs) != 12 or any(row["ready"] != "a5" for row in inputs):
        raise ValueError("Incomplete cartridge run")
    if len({row["pot0"] for row in inputs}) < 2:
        raise ValueError("Missing pot transition")
    if {int(row["skstat"], 16) & 4 for row in inputs} != {0, 4}:
        raise ValueError("Missing keypad press or release")
    if len(Path("gtia-codes.u8").read_bytes()) != 335 * 232:
        raise ValueError("Incomplete GTIA frame")


if __name__ == "__main__":
    main()
