#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Independent ADPCM-B model of OPNB section 8.3 and the comparison with MAME.

I-NG-OPNB2 (#879). This module is written from the section text only: it shares no
code with `top-opnb`. `model_updates` plays one block the way the synthetic
cartridge's Z80 programs it (Delta-N $2000, level $FF, both channels) and
returns the left output after every FM update. `compare` measures the wave MAME
wrote for the same program and prints the facts for the oracle manifest.
"""
import hashlib
import struct
import wave

FM_RATE = 8_000_000 / 144
STEP_SCALE = (57, 57, 57, 57, 77, 102, 128, 153)


def model_updates(block: bytes, delta: int = 0x2000, level: int = 0xFF, updates: int = 4200) -> list:
    """Left output after each FM update of one non-repeating block, then silence."""
    phase = prev = acc = 0
    step = 127
    cursor, low, byte = 0, False, 0
    last = len(block) - 1
    out, playing = [], True
    for _ in range(updates):
        if playing:
            total = phase + delta
            phase = total & 0xFFFF
            if total > 0xFFFF:
                if low and cursor == last:
                    playing, phase, prev, acc = False, 0, 0, 0
                    out.append(0)
                    continue
                if low:
                    cursor, low, nibble = cursor + 1, False, byte & 15
                else:
                    byte, low = block[cursor], True
                    nibble = byte >> 4
                magnitude = nibble & 7
                change = (2 * magnitude + 1) * step // 8
                prev, acc = acc, max(-32768, min(32767, acc + (-change if nibble & 8 else change)))
                step = max(127, min(24576, step * STEP_SCALE[magnitude] // 64))
            level_value = (prev * (65536 - phase) + acc * phase) >> 16
            out.append((level_value * level) >> 9)
        else:
            out.append(0)
    return out


def frame_hash(values: list) -> str:
    return hashlib.sha256(struct.pack(f"<{len(values)}h", *values)).hexdigest()


def read_wave(path):
    with wave.open(str(path), "rb") as w:
        assert w.getsampwidth() == 2
        channels, rate = w.getnchannels(), w.getframerate()
        raw = w.readframes(w.getnframes())
    samples = struct.unpack(f"<{len(raw) // 2}h", raw)
    return [samples[i::channels] for i in range(channels)], rate


def resample(model: list, count: int, shift: float, rate: int = 48000) -> list:
    """The model at `rate`, linear between FM updates, `shift` updates late."""
    out = []
    for j in range(count):
        x = j / rate * FM_RATE - shift
        if x < 0:
            out.append(0.0)
            continue
        k = int(x)
        f = x - k
        a = model[k] if k < len(model) else 0
        b = model[k + 1] if k + 1 < len(model) else 0
        out.append(a * (1 - f) + b * f)
    return out


def compare(path, block: bytes) -> list:
    """Facts for the manifest: MAME's wave of the tone against the model.

    The wave is MAME's mixed output (the only audio MAME gives a script-less
    run). Before the cartridge's command the board is silent, so the first
    non-zero frame is the tone. The fit slides the model, resampled to the
    wave's rate, over the burst and takes the best normalised correlation and
    the least-squares gain.
    """
    chans, rate = read_wave(path)
    left = chans[0]
    model = model_updates(block)
    first = next(i for i, v in enumerate(left) if v != 0)
    burst = int(4096 / FM_RATE * rate) - 120  # 4,096 updates carry the tone; leave the tail out
    seg = left[first:first + burst]
    best = (-1.0, 0.0, 0.0)
    energy = sum(b * b for b in seg)
    for tenth in range(-400, 400):
        shift = tenth / 10
        fit = resample(model, burst, shift, rate)
        fit_energy = sum(a * a for a in fit)
        if fit_energy == 0:
            continue
        dot = sum(a * b for a, b in zip(fit, seg))
        corr = dot / (fit_energy * energy) ** 0.5
        if corr > best[0]:
            best = (corr, shift, dot / fit_energy)
    held = left[-1]
    settle = next(i for i in range(len(left) - 1, -1, -1) if left[i] != held) + 1
    hold = [i for i in range(first, len(left)) if left[i] == held]
    return [
        f"wave channels={len(chans)} rate={rate} frames={len(left)} channels-equal={'yes' if all(a == b for a, b in zip(*chans[:2])) else 'no'}",
        f"wave first-nonzero-frame={first} silent-before={'yes' if all(v == 0 for v in left[:first]) else 'no'}",
        f"fit frames={burst} correlation={best[0]:.6f} gain={best[2]:.4f} shift-updates={best[1]:.1f} "
        f"peak-wave={max(left[first:first + burst])}/{min(left[first:first + burst])} "
        f"peak-model={max(model)}/{min(model)}",
        f"tail wave-holds-level={held} from-frame={settle} model-last-level-before-end={model[4094]} "
        f"model-after-end=0 contract=geolith-zero",
        f"model updates={len(model)} nibbles-decoded=511 sha256={frame_hash(model)}",
    ]
