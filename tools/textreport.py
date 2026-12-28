"""Build the spoiler-free HTML text-volume report from target/textstats + the campaign script map."""
import csv
import html
import io
import json
import re
import sys
from collections import defaultdict, OrderedDict
from pathlib import Path

ROOT = Path(r'D:\ns2\livemaker\target')
DATA = ROOT / 'game-data'
STATS = ROOT / 'textstats'
LOG = ROOT / 'core-audit' / 'campaign-scriptmap.log'
OUT = Path(r'D:\ns2\livemaker\notes\text-volume-report.html')


def table(name):
    raw = (DATA / f'データベース__{name}.tsv').read_bytes().decode('cp932', 'replace')
    rows = list(csv.reader(io.StringIO(raw), delimiter='\t'))
    return rows[0], rows[1:]


def script_key(name):
    return name.replace('\\', '__').lower()


# Characters per script (novel text only).
script_chars = {}
for r in list(csv.reader(io.StringIO((STATS / 'scripts.tsv').read_text('utf-8')), delimiter='\t'))[1:]:
    script_chars[script_key(r[0])] = int(r[2])

# Campaign map: chapter id / reference id -> scripts that were read.
chapter_scripts = defaultdict(set)
ref_scripts = defaultdict(set)
for line in LOG.read_text('utf-8', 'replace').splitlines():
    m = re.match(r'SCRIPTMAP (chapter|ref) (\S+) ?(.*)$', line)
    if not m:
        continue
    kind, key, scripts = m.groups()
    key = re.sub(r'^Text\("?|"?\)$', '', key).strip('"')
    names = {script_key(s) for s in scripts.split(',') if s}
    (chapter_scripts if kind == 'chapter' else ref_scripts)[key] |= names

# Scripts shared by many chapters are system scripts (opening/closing), not story text.
use = defaultdict(int)
for names in chapter_scripts.values():
    for n in names:
        use[n] += 1
system = {n for n, c in use.items() if c >= 5}

# Arcs in order of their first chapter.
header, rows = table('シナリオデータベース')
ix = {h: i for i, h in enumerate(header)}
arcs = OrderedDict()
chapter_arc = {}
db_chars = {}
for r in sorted((r for r in rows if r and r[ix['連番']].isdigit()), key=lambda r: int(r[ix['連番']])):
    arc = r[ix['解禁編']] or '?'
    cid = r[ix['連番']]
    chapter_arc[cid] = arc
    arcs.setdefault(arc, {'chapters': 0, 'chars': 0, 'db_chars': 0, 'mapped': 0})
    arcs[arc]['chapters'] += 1
    try:
        db = int(float(r[ix['文字数1']] or 0)) + int(float(r[ix['文字数2']] or 0))
    except ValueError:
        db = 0
    db_chars[cid] = db
    arcs[arc]['db_chars'] += db

counted = set()
for cid, arc in chapter_arc.items():
    names = chapter_scripts.get(cid, set()) - system
    if names:
        arcs[arc]['mapped'] += 1
    for n in sorted(names):
        if n in counted:
            continue
        counted.add(n)
        arcs[arc]['chars'] += script_chars.get(n, 0)

# Reference scenario texts.
rh, rrows = table('リファレンスデータベース')
rix = {h: i for i, h in enumerate(rh)}
ref_kind = {r[rix['ID']]: r[rix['形式']] for r in rrows if len(r) > rix['形式']}
ref_text = defaultdict(int)
ref_count = defaultdict(int)
for rid, names in ref_scripts.items():
    kind = ref_kind.get(rid, '?')
    ref_count[kind] += 1
    for n in names - system - counted:
        counted.add(n)
        ref_text[kind] += script_chars.get(n, 0)

tables = json.loads((STATS / 'tables.json').read_text('utf-8'))
story_total = sum(a['chars'] for a in arcs.values())
unmapped = sum(v for k, v in script_chars.items() if k not in counted and k not in system)
result = {
    'arcs': arcs, 'story_total': story_total, 'ref_text': ref_text, 'ref_count': ref_count,
    'tables': tables, 'unmapped_script_chars': unmapped, 'system_scripts': len(system),
    'chapters_total': len(chapter_arc), 'chapters_mapped': sum(a['mapped'] for a in arcs.values()),
}
(STATS / 'report.json').write_text(json.dumps(result, ensure_ascii=False, indent=1), 'utf-8')
print(json.dumps({k: v for k, v in result.items() if k != 'tables'}, ensure_ascii=False)[:2500])
