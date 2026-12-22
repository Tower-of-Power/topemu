#!/usr/bin/env python3
"""Extract trace columns and raw PCM from local emulator outputs."""

import re
import sys
import wave
from pathlib import Path


def normalize_reset(engine):
    raw = Path("boot.trace").read_text()
    if engine == "mame":
        header = "pc,vcount"
        rows = re.findall(r"^([0-9A-F]{4},[0-9A-F]{2})$", raw, re.MULTILINE)
    else:
        header = "pc,ypos,antic_cycles"
        samples = re.findall(r"^ *([0-9]+) +([0-9]+) A=.*? PC=([0-9A-F]{4}):",
                             raw, re.MULTILINE)
        rows = [f"{pc},{line},{cycle}" for line, cycle, pc in samples]
    if not rows:
        raise SystemExit("Missing debugger PC/beam samples")
    Path("reset.csv").write_text(header + "\n" + "\n".join(rows) + "\n")


def normalize_mame_sio():
    raw = Path("sio-io.csv").read_text().splitlines(keepends=True)
    for index, row in enumerate(raw[1:], start=1):
        _, _, _, access, address, value = row.strip().split(",")
        # PBCTL drives CB2 (SIO COMMAND) low in output mode 110.
        if access == "write" and address == "d303" and (int(value, 16) & 0x38) == 0x30:
            Path("sio.csv").write_text(raw[0] + "".join(raw[index:]), encoding="ascii")
            return
    raise SystemExit("Missing first MAME SIO command assertion")


def normalize_mame_audio():
    with wave.open("tone.wav", "rb") as wav:
        if (wav.getnchannels(), wav.getsampwidth(), wav.getframerate()) != (1, 2, 48000):
            raise SystemExit(f"Unexpected MAME WAV format: {wav.getparams()}")
        pcm = wav.readframes(wav.getnframes())
        if not pcm or pcm == pcm[:2] * (len(pcm) // 2):
            raise SystemExit("Missing varying PCM samples")
        Path("audio-1ch.s16le").write_bytes(pcm)


if __name__ == "__main__":
    engine = sys.argv[1]
    normalize_reset(engine)
    if engine == "mame":
        normalize_mame_sio()
        normalize_mame_audio()
