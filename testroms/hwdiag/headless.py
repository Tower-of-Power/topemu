# SPDX-License-Identifier: MPL-2.0
"""Generate cheap scripts for the existing headless app (no GUI)."""
import json
import sys
from pathlib import Path

shipped = "--shipped" in sys.argv[2:]
rom = "vdp-diagnostic" if shipped else "validation-without-plane"
script = "complete" if shipped else "validation"
out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)
for pal in (False, True):
    suffix = '-pal' if pal else ''
    fps = 50 if pal else 60
    config = f'config{suffix}.toml'
    (out / config).write_text(
        '[options]\nmd_strict_video = "off"\nmd_region = "'
        + ('europe' if pal else 'usa') + '"\n')
    commands = [dict(op='open', rom=f'{rom}.md',
                     symbols=f'{rom}.map'),
                dict(op='play', fields=30),
                dict(op='screenshot', path=f'title{suffix}.ppm')]
    captures = {1: 'staircase', 2: 'reverse-staircase', 4: 'width',
                5: 'reverse-width', 7: 'debug-normal',
                8: 'debug-backdrop', 9: 'debug-objects',
                10: 'debug-a', 11: 'debug-b'}
    if shipped:
        captures = {stage: name for stage, name in captures.items() if stage < 7}
        captures.update({7: 'plane-02', 10: 'plane', 16: 'plane-33',
                         18: 'debug-normal', 19: 'debug-backdrop',
                         20: 'debug-objects', 21: 'debug-a',
                         22: 'debug-b'})
    for stage in range(1, 24 if shipped else 13):
        # Host mask is RetroPad: Start=8, not the native MD mask=128.
        commands.append(dict(op='play', fields=20, input=[
            dict(field=0, port=0, buttons=8),
            dict(field=3, port=0, buttons=0)]))
        if stage in captures:
            commands.append(dict(op='screenshot', path=f'{captures[stage]}{suffix}.ppm'))
        if shipped and stage == 10:
            # Exercise both index bytes and a scroll-origin change at R10=20.
            commands.extend([dict(op='play', fields=fps),
                             dict(op='screenshot', path=f'plane-high{suffix}.ppm'),
                             dict(op='play', fields=2*fps),
                             dict(op='screenshot', path=f'plane-origin{suffix}.ppm')])
    # The final completion advances automatically after two seconds. A real
    # breakpoint proves arrival, rather than assuming a screenshot is final.
    commands.extend([dict(op='break_at', label='final_screen'),
                     dict(op='hit', within_fields=3*fps),
                     dict(op='clear_breakpoint'),
                     dict(op='play', fields=5),
                     dict(op='screenshot', path=f'end{suffix}.ppm'),
                     dict(op='play', fields=3),
                     dict(op='screenshot', path=f'end-retained{suffix}.ppm'),
                     dict(op='quit')])
    (out / f'{script}{suffix}.json').write_text(
        json.dumps(dict(config=config, commands=commands), indent=2)+'\n')
