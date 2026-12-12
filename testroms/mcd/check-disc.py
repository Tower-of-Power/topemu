#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Normalize the authored raw CUE layout; compare a pinned CHD round trip."""
from hashlib import sha256
from pathlib import Path
import shlex
import struct
import subprocess
import sys
import tempfile


def frames(msf):
    m, s, f = map(int, msf.split(':'))
    return (m * 60 + s) * 75 + f


def timeline(cue, sub):
    tracks = []
    for line in cue.read_text('ascii').splitlines():
        op, *args = shlex.split(line)
        if op == 'FILE':
            path = cue.parent / args[0]
            assert args[1] == 'BINARY'
        elif op == 'TRACK':
            assert int(args[0]) == len(tracks) + 1
            tracks.append((path, args[1], {}))
        elif op == 'INDEX':
            tracks[-1][2][args[0]] = frames(args[1])
        elif op == 'PREGAP':
            tracks[-1][2]['gap'] = frames(args[0])
        else:
            raise ValueError(op)
    pos = 0
    digest = sha256()
    sectors = bytearray()
    toc = bytearray()
    for i, (path, mode, indices) in enumerate(tracks):
        raw = path.read_bytes()
        assert len(raw) % 2352 == 0
        start = indices.get('00', indices['01'])
        end = len(raw) // 2352
        if i+1 < len(tracks) and tracks[i+1][0] == path:
            upcoming = tracks[i+1][2]
            end = upcoming.get('00', upcoming['01'])
        gap = indices.get('gap', 0)
        origin = pos + gap + indices['01'] - start
        toc += struct.pack('>IIB', pos+150, origin+150, mode != 'AUDIO')
        for sector in range(start-gap, end):
            data = bytes(2352) if sector < start else raw[sector*2352:(sector+1)*2352]
            digest.update(bytes([i+1, int(pos >= origin), int(sector < start)]))
            symbols = sub[pos*96:(pos+1)*96]
            sectors.extend(data + symbols)
            digest.update(mode.encode('ascii') + data + symbols)
            pos += 1
    assert len(sub) == pos*96
    toc += struct.pack('>I', pos+150)
    digest.update(toc)
    return toc, digest.hexdigest(), sectors


def verify(out, compare_chd):
    cue = out/'fixture.cue'
    sub = (out/'fixture.sub').read_bytes()
    toc, digest, sectors = timeline(cue, sub)
    expected = (Path(__file__).parent/'timeline.sha256').read_text().split()[0]
    assert digest == expected, digest
    (out/'fixture.toc').write_bytes(toc)
    (out/'fixture.frames').write_bytes(sectors)
    if compare_chd:
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            image = temp/'fixture.chd'
            extract = temp/'from-chd.cue'
            log = subprocess.check_output(['chdman', 'createcd', '-i', cue,
                                           '-o', image, '-c', 'zlib'], text=True)
            assert '0.289 (mame0289-dirty)' in log.splitlines()[0]
            assert sha256(image.read_bytes()).hexdigest() == 'cb7c3955dd08769ceff986ea589b82d67adee3e7afcf2a8e11d8ee747cfb8c2f'
            subprocess.run(['chdman', 'extractcd', '-i', image, '-o', extract], check=True)
            assert timeline(extract, sub) == (toc, digest, sectors)


if __name__ == '__main__':
    verify(Path(sys.argv[1]), '--chd' in sys.argv[2:])
