"""Exact chapter id -> chapter script map from the launcher dumps.

The launcher (000015E3.lsb) and the old dispatcher (0000001C.lsb) select a chapter with
`If/Elseif 選択シナリオ == N` followed by PCReset/Jump into a Label block (in either script);
each block Calls the common start and Jumps to the chapter script.
Input: target/textstats/dump-<script>.txt (core_script_dump::dump_script_env).
Output: target/textstats/chapter-scripts.tsv  (chapter id, scripts comma separated).
"""
import re
from collections import defaultdict
from pathlib import Path

STATS = Path(r'D:\ns2\livemaker\target\textstats')
DISPATCHERS = ['000015e3.lsb', '0000001c.lsb', '0000001e.lsb']
TARGET = re.compile(r'Target\(Target \{ page: "([^"]+)", index: (\d+) \}\)')
CHOICE = re.compile(r'operator: 12, [^}]*operands: \[Variable\("選択シナリオ"\), Integer\((\d+)\)\]')

dumps = {}
for name in DISPATCHERS:
    cmds = []
    for line in (STATS / f'dump-{name.upper()}.txt').read_text('utf-8').splitlines():
        _, text = line.split('\t', 1)
        cmd = re.search(r'name: "(\w+)"', text).group(1)
        cmds.append((cmd, [(p.lower(), int(x)) for p, x in TARGET.findall(text)], text))
    dumps[name] = cmds


def follow(page, start):
    """Chapter scripts reached by falling through from a dispatcher index."""
    found, seen = [], set()
    cmds, i = dumps[page], start
    while 0 <= i < len(cmds) and (page, i) not in seen:
        seen.add((page, i))
        name, targets, text = cmds[i]
        if name in ('Exit', 'Return'):
            break
        if name in ('Jump', 'Call', 'PCReset') and targets:
            tpage, index = targets[0]
            if tpage in dumps:
                unconditional = name == 'PCReset' or (name == 'Jump' and 'operands: [Flag(1)] }])' in text)
                if unconditional and index > 1:
                    page, cmds, i = tpage, dumps[tpage], index
                    continue
            else:
                if 'ノベルシステム' not in tpage:
                    found.append(tpage)
                if name == 'Jump':
                    break
        i += 1
    return found


chapters = defaultdict(set)
for page, cmds in dumps.items():
    pending = None
    for name, targets, text in cmds:
        if name in ('If', 'Elseif'):
            m = CHOICE.search(text)
            pending = m.group(1) if m else None
        elif name in ('Else', 'End'):
            pending = None
        elif pending and name in ('PCReset', 'Jump', 'Call') and targets:
            tpage, index = targets[0]
            if tpage in dumps:
                chapters[pending].update(follow(tpage, index))
            elif 'ノベルシステム' not in tpage:
                chapters[pending].add(tpage)

out = ''.join(f'{cid}\t{",".join(sorted(s))}\n' for cid, s in sorted(chapters.items(), key=lambda kv: int(kv[0])))
(STATS / 'chapter-scripts.tsv').write_text(out, 'utf-8')
use = defaultdict(int)
for s in chapters.values():
    for n in s:
        use[n] += 1
print('chapters', len(chapters), 'empty', sum(1 for s in chapters.values() if not s),
      'shared', sorted((n, c) for n, c in use.items() if c > 2))
