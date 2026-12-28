"""Japanese text volume of 四月一日妖花 by the txthk metric (helpers.ts calculateStats:
chars = letters and numbers, \\p{L}\\p{N}). Writes target/textstats/stats.json (no game text)."""
import csv
import io
import json
import re
import sys
import unicodedata
from collections import defaultdict
from pathlib import Path

ROOT = Path(r'D:\ns2\livemaker\target')
DATA = ROOT / 'game-data'
OUT = ROOT / 'textstats'


def chars(text: str) -> int:
    return sum(1 for c in text if unicodedata.category(c)[0] in 'LN')


def table(name: str):
    raw = (DATA / f'データベース__{name}.tsv').read_bytes().decode('cp932', 'replace')
    rows = list(csv.reader(io.StringIO(raw), delimiter='\t'))
    return rows[0], rows[1:]


TEXT_COLUMN = re.compile(r'\s(cha|chr|CHA)\s')


def text_columns(header):
    return [i for i, h in enumerate(header) if TEXT_COLUMN.search(h)]


def table_text(name, extra=()):
    header, rows = table(name)
    cols = text_columns(header) + [header.index(e) for e in extra if e in header]
    total = 0
    entries = 0
    for r in rows:
        n = sum(chars(r[i].replace('\\n', '')) for i in cols if i < len(r))
        if n:
            entries += 1
            total += n
    return {'entries': entries, 'chars': total}


def main():
    stats = {}
    # --- dictionary (事典) -------------------------------------------------------------------
    people_files = sorted(DATA.glob('データベース__人物__*.tsv'))
    people = {'entries': 0, 'chars': 0}
    for p in people_files:
        r = table_text(p.stem.split('__', 1)[1])
        people['entries'] += r['entries']
        people['chars'] += r['chars']
    summary = table_text('事典人物')
    stats['dictionary'] = {
        '人物': {'entries': people['entries'] + summary['entries'],
                'chars': people['chars'] + summary['chars'], 'people': len(people_files)},
        '出来事': table_text('事典出来事', extra=('簡易説明',)),
        '場所': table_text('事典場所'),
        '物・概念': table_text('事典物', extra=('簡易説明',)),
        'ワード（リンク）': table_text('リンク'),
    }
    # --- reference descriptions ----------------------------------------------------------------
    header, rows = table('リファレンスデータベース')
    ix = {h: i for i, h in enumerate(header)}
    kinds = defaultdict(lambda: {'materials': 0, 'db_chars': 0})
    ref_kind = {}
    for r in rows:
        kind = r[ix['形式']] if len(r) > ix['形式'] else ''
        if not kind or kind == 'ブランク':
            continue
        ref_kind[r[ix['ID']]] = kind
        kinds[kind]['materials'] += 1
        try:
            kinds[kind]['db_chars'] += int(r[ix['文字数']] or 0)
        except (ValueError, KeyError):
            pass
    descr_cols = [ix[c] for c in ('概要', '解禁条件') if c in ix]
    descr = sum(chars(r[i]) for r in rows for i in descr_cols if i < len(r) and r[i] not in ('', '0'))
    stats['reference'] = {
        'kinds': kinds,
        'descriptions_chars': descr,
        'hotspots': table_text('リファレンスターゲット'),
    }
    # Document images: text from the doc-text database (verified + OCR).
    doc = {'pages': 0, 'chars': 0, 'verified_pages': 0, 'by_kind': defaultdict(int)}
    idx = ROOT / 'doc-text' / 'index.tsv'
    if idx.exists():
        drows = list(csv.reader(io.StringIO(idx.read_text('utf-8-sig')), delimiter='\t'))
        dh = drows[0]
        for r in drows[1:]:
            rec = dict(zip(dh, r))
            path = ROOT / 'doc-text' / (rec['archive_path'].rsplit('.', 1)[0] + '.txt')
            if not path.exists():
                continue
            n = chars(path.read_text('utf-8-sig'))
            doc['pages'] += 1
            doc['chars'] += n
            doc['verified_pages'] += rec.get('source') == 'verified'
            doc['by_kind'][ref_kind.get(rec.get('ref_id', ''), '?')] += n
    stats['reference']['documents'] = doc
    # --- chat / commentary extras ---------------------------------------------------------------
    stats['extras'] = {
        '雑談': {k: table_text(k) for k in ('雑談リスト', '雑談リスト2', '雑談リスト3')},
        '実況': {'tables': 0, 'chars': 0},
        'あらすじ': table_text('あらすじ'),
        'ルート概要': table_text('ルート概要'),
    }
    for p in sorted(DATA.glob('データベース__実況__*.tsv')):
        if '解禁' in p.name:
            continue
        r = table_text(p.stem.split('__', 1)[1])
        stats['extras']['実況']['tables'] += 1
        stats['extras']['実況']['chars'] += r['chars']
    OUT.mkdir(exist_ok=True)
    (OUT / 'tables.json').write_text(json.dumps(stats, ensure_ascii=False, indent=1), 'utf-8')
    print(json.dumps(stats, ensure_ascii=False)[:3000])


main()
