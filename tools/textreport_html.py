"""Spoiler-free HTML report of the Japanese text volume (txthk helpers.ts metric)."""
import csv
import html
import io
import json
import re
import statistics
from collections import defaultdict, OrderedDict
from pathlib import Path

ROOT = Path(r'D:\ns2\livemaker\target')
DATA = ROOT / 'game-data'
STATS = ROOT / 'textstats'
LOG = ROOT / 'core-audit' / 'campaign-scriptmap.log'
OUT = Path(r'D:\ns2\livemaker\notes\text-volume-report.html')
FIRST_ARC = '呪殺編'


def table(name):
    raw = (DATA / f'データベース__{name}.tsv').read_bytes().decode('cp932', 'replace')
    rows = list(csv.reader(io.StringIO(raw), delimiter='\t'))
    return rows[0], rows[1:]


def num(s):
    try:
        return float(s or 0)
    except ValueError:
        return 0.0


script_chars = {}
for r in list(csv.reader(io.StringIO((STATS / 'scripts.tsv').read_text('utf-8')), delimiter='\t'))[1:]:
    script_chars[r[0].replace(chr(92), '__').lower()] = int(r[2])

# Chapters: exact static map from the launcher (tools/launcher_map.py).
chapter_scripts = defaultdict(set)
for line in (STATS / 'chapter-scripts.tsv').read_text('utf-8').splitlines():
    cid, names = line.split(chr(9))
    chapter_scripts[cid] = {n.replace(chr(92), '__').lower() for n in names.split(',') if n}
# References: scripts the campaign run opened from each reference.
ref_scripts = defaultdict(set)
for line in LOG.read_text('utf-8', 'replace').splitlines():
    m = re.match(r'SCRIPTMAP ref (\S+) ?(.*)$', line.strip())
    if m:
        ref_scripts[re.sub(r'[^0-9]', '', m.group(1))] |= {s.lower() for s in m.group(2).split(',') if s}
calls = {}
for line in (STATS / 'callgraph.tsv').read_text('utf-8').splitlines():
    src, dsts = line.split(chr(9))
    calls[src.lower()] = {d.lower() for d in dsts.split(',') if d}

# Shared scripts (dispatchers, novel system, the common chapter start, helpers called from
# many chapters) are not story text of one chapter.
system = {'000015e3.lsb', '0000001c.lsb', '0000001e.lsb'}
system |= {k for k in script_chars if k.startswith('ノベルシステム')}
use = defaultdict(int)
for names in chapter_scripts.values():
    for n in names:
        use[n] += 1
system |= {n for n, c in use.items() if c >= 3}
callers = defaultdict(set)
for cid, names in chapter_scripts.items():
    seen, todo = set(), list(names)
    while todo:
        n = todo.pop()
        if n in seen or n in system:
            continue
        seen.add(n)
        todo.extend(calls.get(n, ()))
    for n in seen:
        callers[n].add(cid)
system |= {n for n, c in callers.items() if len(c) >= 5}


def with_scenes(names):
    """Chapter scripts plus every scene they call, without shared/system scripts."""
    seen, todo = set(), [n for n in names if n not in system]
    while todo:
        n = todo.pop()
        if n in seen or n in system:
            continue
        seen.add(n)
        todo.extend(calls.get(n, ()))
    return seen


owner = {}
# A script launched by several chapters belongs to the most specific one (fewest launch targets);
# called scenes then go to the chapter that reaches them in the fewest calls.
for cid, names in sorted(chapter_scripts.items(), key=lambda kv: (len(kv[1]), int(kv[0]))):
    for n in names - system:
        owner.setdefault(n, cid)
frontier = [(n, cid) for n, cid in owner.items()]
while frontier:
    nxt = []
    for n, cid in sorted(frontier, key=lambda x: (int(x[1]), x[0])):
        for m in sorted(calls.get(n, ())):
            if m not in system and m not in owner:
                owner[m] = cid
                nxt.append((m, cid))
    frontier = nxt

# --- story -------------------------------------------------------------------------------------
h, rows = table('シナリオデータベース')
ix = {k: i for i, k in enumerate(h)}
chapters = []
for r in rows:
    if not r or not r[ix['連番']].isdigit():
        continue
    arc = r[ix['解禁編']]
    if not arc or arc == '0':
        continue
    cid = r[ix['連番']]
    names = {n for n in with_scenes(chapter_scripts.get(cid, set())) if owner.get(n) == cid}
    exact = sum(script_chars.get(n, 0) for n in names) if names else None
    chapters.append({'id': int(cid), 'arc': arc, 'db1': num(r[ix['文字数1']]), 'db2': num(r[ix['文字数2']]),
                     'exact': exact})
ratios = [c['exact'] / c['db1'] for c in chapters if c['exact'] and c['db1']]
RATIO = statistics.median(ratios)
# Arc order as the game defines it (編 table), arcs missing there go last.
eh, erows = table('編')
arc_order = {r[1]: int(r[0]) for r in erows if len(r) > 1 and r[0].isdigit()}
arcs = OrderedDict()
for name in sorted({c['arc'] for c in chapters}, key=lambda n: (arc_order.get(n, 99), min(c['id'] for c in chapters if c['arc'] == n))):
    arcs[name] = {'chapters': 0, 'exact': 0, 'estimate': 0, 'measured': 0}
for c in sorted(chapters, key=lambda c: c['id']):
    a = arcs.setdefault(c['arc'], {'chapters': 0, 'exact': 0, 'estimate': 0, 'measured': 0})
    a['chapters'] += 1
    if c['exact'] is not None:
        a['exact'] += c['exact']
        a['measured'] += 1
    else:
        a['estimate'] += round((c['db1'] + c['db2']) * RATIO)
story_total = sum(a['exact'] + a['estimate'] for a in arcs.values())
story_exact = sum(a['exact'] for a in arcs.values())

# --- reference -----------------------------------------------------------------------------------
rh, rrows = table('リファレンスデータベース')
rix = {k: i for i, k in enumerate(rh)}
kinds = OrderedDict()
for r in rrows:
    if len(r) <= rix['形式']:
        continue
    kind = r[rix['形式']]
    if not kind or kind == 'ブランク':
        continue
    k = kinds.setdefault(kind, {'materials': 0, 'scene_exact': 0, 'scene_estimate': 0, 'scene_count': 0,
                                'doc': 0})
    k['materials'] += 1
    rid = r[rix['ID']]
    db = num(r[rix['文字数']]) if '文字数' in rix else 0
    names = {n for n in with_scenes(ref_scripts.get(rid, set())) if owner.setdefault(n, 'ref' + rid) == 'ref' + rid}
    if names:
        k['scene_count'] += 1
        k['scene_exact'] += sum(script_chars.get(n, 0) for n in names)
    elif db and kind in ('シナリオ', '外伝'):
        k['scene_count'] += 1
        k['scene_estimate'] += round(db * RATIO)
tables = json.loads((STATS / 'tables.json').read_text('utf-8'))
docs = tables['reference']['documents']
for kind, n in docs['by_kind'].items():
    if kind in kinds:
        kinds[kind]['doc'] = n
ref_descr = tables['reference']['descriptions_chars'] + tables['reference']['hotspots']['chars']
ref_scene_total = sum(k['scene_exact'] + k['scene_estimate'] for k in kinds.values())
ref_total = ref_scene_total + docs['chars'] + ref_descr

dic = tables['dictionary']
dic_total = sum(v['chars'] for v in dic.values())
ex = tables['extras']
chat_total = sum(v['chars'] for v in ex['雑談'].values())
grand = story_total + ref_total + dic_total
loose = sum(v for k, v in script_chars.items() if k not in owner and k not in system)
loose_n = sum(1 for k in script_chars if k not in owner and k not in system)


def fmt(n):
    return f'{int(round(n)):,}'.replace(',', '\u202f')


def bar(value, top):
    return f'<div class="bar"><span style="width:{100 * value / top:.1f}%"></span></div>'


arc_rows = []
top_arc = max(a['exact'] + a['estimate'] for a in arcs.values())
for i, (name, a) in enumerate(arcs.items(), 1):
    total = a['exact'] + a['estimate']
    share = a['exact'] / total * 100 if total else 0
    title = html.escape(name)
    label = (f'<span class="arcname">{title}</span>' if name == FIRST_ARC else
             f'<button class="spoiler" onclick="this.classList.toggle(\'open\')" title="Показать название">'
             f'<span class="hidden">{title}</span><span class="cover">Арка {i} · спойлер</span></button>')
    arc_rows.append(f'''<tr><td class="num">{i}</td><td>{label}</td><td class="num">{a['chapters']}</td>
<td class="num big">{fmt(total)}</td><td>{bar(total, top_arc)}</td>
<td class="num muted">{share:.0f}%</td></tr>''')

ref_rows = []
for name, k in kinds.items():
    scene = k['scene_exact'] + k['scene_estimate']
    ref_rows.append(f'''<tr><td>{html.escape(name)}</td><td class="num">{k['materials']}</td>
<td class="num">{k['scene_count'] or '—'}</td><td class="num">{fmt(scene) if scene else '—'}</td>
<td class="num">{fmt(k['doc']) if k['doc'] else '—'}</td></tr>''')

dic_rows = ''.join(f'<tr><td>{html.escape(n)}</td><td class="num">{v["entries"]}</td><td class="num">{fmt(v["chars"])}</td>'
                   f'<td>{bar(v["chars"], max(x["chars"] for x in dic.values()))}</td></tr>' for n, v in dic.items())

page = f'''<!DOCTYPE html>
<html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>四月一日妖花 — объём японского текста</title>
<style>
:root {{ --bg:#141217; --card:#1d1a22; --line:#2c2733; --text:#ece6f2; --muted:#9a90a8; --accent:#d2335c; --accent2:#f0a33c; }}
* {{ box-sizing:border-box }}
body {{ margin:0; background:radial-gradient(1200px 600px at 10% -10%, #3a1020 0, transparent 60%), var(--bg);
  color:var(--text); font:15px/1.5 "Segoe UI", "Yu Gothic UI", system-ui, sans-serif; }}
main {{ max-width:1060px; margin:0 auto; padding:40px 24px 64px }}
h1 {{ font-size:30px; margin:0 0 4px; letter-spacing:.02em }}
h1 small {{ color:var(--muted); font-size:15px; font-weight:400; margin-left:8px }}
.sub {{ color:var(--muted); margin:0 0 28px }}
.kpis {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(200px,1fr)); gap:14px; margin-bottom:30px }}
.kpi {{ background:var(--card); border:1px solid var(--line); border-radius:14px; padding:16px 18px }}
.kpi b {{ display:block; font-size:28px; font-variant-numeric:tabular-nums; color:#fff }}
.kpi span {{ color:var(--muted); font-size:13px }}
.kpi.main {{ border-color:#5a2033; background:linear-gradient(135deg,#2a1520,#1d1a22) }}
section {{ background:var(--card); border:1px solid var(--line); border-radius:16px; padding:22px 22px 14px; margin-bottom:22px }}
h2 {{ margin:0 0 4px; font-size:19px }}
h2 + p {{ color:var(--muted); margin:0 0 14px; font-size:13.5px }}
table {{ width:100%; border-collapse:collapse }}
th {{ text-align:left; color:var(--muted); font-weight:500; font-size:12.5px; padding:6px 8px; border-bottom:1px solid var(--line) }}
td {{ padding:8px; border-bottom:1px solid var(--line); vertical-align:middle }}
tr:last-child td {{ border-bottom:0 }}
.num {{ text-align:right; font-variant-numeric:tabular-nums; white-space:nowrap }}
.big {{ font-weight:600; color:#fff }}
.muted {{ color:var(--muted) }}
.bar {{ height:8px; background:#2a2531; border-radius:5px; overflow:hidden; min-width:120px }}
.bar span {{ display:block; height:100%; background:linear-gradient(90deg,var(--accent),var(--accent2)); border-radius:5px }}
.arcname {{ font-weight:600 }}
.spoiler {{ background:#2a2531; border:1px dashed #4a4156; color:var(--muted); border-radius:8px; padding:3px 10px;
  font:inherit; font-size:13.5px; cursor:pointer }}
.spoiler .hidden {{ display:none }}
.spoiler.open {{ background:transparent; border-color:transparent; color:var(--text); font-weight:600; padding:0 }}
.spoiler.open .hidden {{ display:inline }}
.spoiler.open .cover {{ display:none }}
.notes {{ color:var(--muted); font-size:13px }}
.notes li {{ margin:4px 0 }}
code {{ background:#2a2531; padding:1px 5px; border-radius:5px }}
</style></head><body><main>
<h1>四月一日妖花 <small>объём японского текста</small></h1>
<p class="sub">Символы считаются как в txthk (<code>helpers.ts</code>, <code>calculateStats</code>): только буквы и цифры
<code>\\p{{L}}\\p{{N}}</code>, без пробелов и знаков препинания. Названия арок, кроме первой, скрыты под спойлер.</p>

<div class="kpis">
<div class="kpi main"><b>{fmt(grand)}</b><span>сюжет + референсы + 事典</span></div>
<div class="kpi"><b>{fmt(story_total)}</b><span>сюжет ({len(chapters)} глав)</span></div>
<div class="kpi"><b>{fmt(ref_total)}</b><span>референсы</span></div>
<div class="kpi"><b>{fmt(dic_total)}</b><span>事典</span></div>
</div>

<section><h2>Сюжет по аркам</h2>
<p>Текст сценариев (окно сообщений). «Точно» — доля символов, посчитанная по самим скриптам; остальное — оценка по
игровому счётчику (×{RATIO:.2f}) для глав, которых нет в таблице запуска.</p>
<table><tr><th class="num">#</th><th>Арка</th><th class="num">Глав</th><th class="num">Символов</th><th></th><th class="num">Точно</th></tr>
{''.join(arc_rows)}
<tr><td></td><td class="big">Всего</td><td class="num big">{len(chapters)}</td><td class="num big">{fmt(story_total)}</td><td></td>
<td class="num muted">{story_exact / story_total * 100:.0f}%</td></tr></table></section>

<section><h2>Референсы</h2>
<p>«Сценой» читаются материалы типов シナリオ и 外伝 — у них свой текст в окне сообщений. В остальных текст напечатан
на картинке (данные из базы <code>doc-text</code>: {docs['pages']} страниц, {docs['verified_pages']} выверены вручную, остальное OCR).</p>
<table><tr><th>Тип</th><th class="num">Материалов</th><th class="num">Читаются сценой</th><th class="num">Текст сцен</th><th class="num">Текст на картинках</th></tr>
{''.join(ref_rows)}
<tr><td>Описания материалов и точек</td><td></td><td></td><td></td><td class="num">{fmt(ref_descr)}</td></tr>
<tr><td class="big">Всего</td><td></td><td></td><td class="num big">{fmt(ref_scene_total)}</td><td class="num big">{fmt(docs['chars'] + ref_descr)}</td></tr></table></section>

<section><h2>事典</h2><p>Описания в словаре игры.</p>
<table><tr><th>Раздел</th><th class="num">Записей</th><th class="num">Символов</th><th></th></tr>{dic_rows}
<tr><td class="big">Всего</td><td></td><td class="num big">{fmt(dic_total)}</td><td></td></tr></table></section>

<section><h2>Для справки</h2><p>Не входит в итог выше.</p>
<table><tr><th>Что</th><th class="num">Символов</th></tr>
<tr><td>雑談 (разговоры)</td><td class="num">{fmt(chat_total)}</td></tr>
<tr><td>実況 (комментарии к главам)</td><td class="num">{fmt(ex['実況']['chars'])}</td></tr>
<tr><td>あらすじ (краткое содержание)</td><td class="num">{fmt(ex['あらすじ']['chars'])}</td></tr>
<tr><td>Текст в скриптах вне глав и референсов ({loose_n} скриптов: обучение, системные сцены, непройденные ветки)</td><td class="num">{fmt(loose)}</td></tr></table></section>

<section><h2>Как считалось</h2><ul class="notes">
<li>Скрипты главы взяты из таблицы запуска глав в самой игре (<code>選択シナリオ</code> → скрипт главы) плюс все сцены,
которые они вызывают, включая все ветки развилок: точно посчитано {sum(a['measured'] for a in arcs.values())} глав из {len(chapters)}.
Оставшиеся оценены по игровому счётчику главы × {RATIO:.3f} (медианное отношение «helpers.ts / счётчик» по точным главам).</li>
<li>Арка главы — поле <code>解禁編</code> игры (в какой арке глава открывается). Короткие арки действительно короткие
по самой игре: их главы маленькие и по скриптам, и по игровому счётчику.</li>
<li>Каждый скрипт считается один раз: общий для нескольких глав отдаётся самой конкретной главе.
Общие системные скрипты (запуск, начало/конец главы, окно сообщений) не считаются сюжетом.</li>
<li>Текст на картинках — OCR, точность ±несколько процентов.</li>
</ul></section>
</main></body></html>'''
OUT.write_text(page, 'utf-8')
print('ok', int(grand), int(story_total), int(ref_total), int(dic_total), f'ratio {RATIO:.3f}')
