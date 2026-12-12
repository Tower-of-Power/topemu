#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Generate authored MP3 qualification media in an explicitly supplied scratch dir.

Encoder is used only here, never by the importer or ordinary Rust tests.
No external/source media is read. Expected hashes live in audio-expectations.tsv.
"""
import argparse
import hashlib
from pathlib import Path
import shutil
import struct
import subprocess
import wave

PIN = "3486672ae0a90fc4fe6ea3006619180854caee18673c3748e4772cf280bb2ffd"
CASES = [
    ("cbr-stereo-44100", 44100, 2, False, True),
    ("vbr-stereo-44100", 44100, 2, True, True),
    ("vbr-mono-22050", 22050, 1, True, True),
    ("cbr-stereo-48000", 48000, 2, False, True),
    ("untagged-cbr-44100", 44100, 2, False, False),
    ("untagged-vbr-22050", 22050, 1, True, False),
]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    encoder = Path(shutil.which("lame"))
    if hashlib.sha256(encoder.read_bytes()).hexdigest() != PIN:
        raise SystemExit("LAME binary differs from qualification pin; use the documented encoder")
    args.output.mkdir(parents=True, exist_ok=True)
    for name, rate, channels, vbr, tagged in CASES:
        # Ramp plus isolated, asymmetric impulses at encoder/packet boundaries.
        frames = rate + 137
        samples = bytearray()
        for i in range(frames):
            left = (i * 43) % 40000 - 20000
            right = 16000 - (i * 29) % 32000
            if i in (0, 511, 575, 576, 1104, 1151, 1152, frames - 1):
                left, right = 30000, -28000
            samples += struct.pack("<h", left)
            if channels == 2:
                samples += struct.pack("<h", right)
        source = args.output / f"{name}.wav"
        with wave.open(str(source), "wb") as writer:
            writer.setnchannels(channels)
            writer.setsampwidth(2)
            writer.setframerate(rate)
            writer.writeframes(samples)
        output = args.output / f"{name}.mp3"
        options = ["--silent", "--noreplaygain", "-q", "0", "--resample", str(rate / 1000)]
        options += ["-V", "2"] if vbr else ["--cbr", "-b", "128"]
        if not tagged:
            options += ["-t"]
        subprocess.run([str(encoder), *options, str(source), str(output)], check=True)
        print(name, frames, hashlib.sha256(output.read_bytes()).hexdigest())

if __name__ == "__main__":
    main()
