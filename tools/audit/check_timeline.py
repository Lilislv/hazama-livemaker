"""Compare the released port's raw clip starts with predecessor-linked starts.
Only the header duration is used. No substitution of image delays or decoded frames.
"""
import csv
from collections import Counter, defaultdict
from pathlib import Path

root = Path(__file__).resolve().parents[2]
audit = root / 'notes/2026-12-15-audit'
source = root / 'target/audit-0616/timeline-fields.tsv'
with (audit / 'animations.tsv').open(encoding='utf8') as f:
    files = {r['asset']: r for r in csv.DictReader(f, delimiter='\t')}
tracks = defaultdict(list)
with source.open(encoding='utf8') as f:
    for row in csv.DictReader(f, delimiter='\t'):
        name = row.pop('asset')
        tracks[name].append({k:int(v) for k,v in row.items()})
assert tracks.keys() == files.keys()
summary = Counter()
with (audit / 'timeline-comparison.tsv').open('w', encoding='ascii', newline='') as f:
    writer = csv.writer(f, delimiter='\t', lineterminator='\n')
    writer.writerow('asset version reads records links changed changes_to_cues port_end linked_end first_difference nonzero_curve nonzero_blur nonzero_angle108 flags loop_from first_active_diff active_frames_diff first_order_diff order_frames_diff'.split())
    for name,rows in tracks.items():
        starts = {}
        for j,r in enumerate(rows):
            assert j == r['index']
            i = j
            path = []
            while i != -1 and i not in starts:
                assert 0 <= i < len(rows) and i not in path
                path.append(i)
                i = rows[i]['prev']
            for ix in reversed(path):
                prev = rows[ix]['prev']
                starts[ix] = max(rows[ix]['start'],0) if prev == -1 else starts[prev] + max(rows[prev]['duration'],0)
        ref = files[name]
        diff = [i for i,r in enumerate(rows) if max(0,r['start']) != starts[i]]
        changes_to_cues = sum(rows[i]['kind']==4 for i in diff)
        end = max(max(r['start'],0)+max(0,r['duration']) for r in rows)
        linked = max(starts[i]+max(0,r['duration']) for i,r in enumerate(rows))
        assert end == int(ref['duration'])
        counts = [sum(bool(r[k]) for r in rows) for k in ('curves','blur','angle108','flags')]
        links = sum(r['prev']!=-1 for r in rows)
        moved = ','.join(f"{i}/{rows[i]['start']}/{starts[i]}" for i in diff[:4])
        # Compare segment IDs before blending. Exclude timelines with absent art
        # and frames outside the common duration. Count equal sets in different
        # order separately. Limit checks to change points.
        changes = [-1,0,-1,0]
        if int(ref['missing_clips'])==0:
            limit = min(end, linked)
            points = {0, limit}
            for ix,r in enumerate(rows):
                points.update([max(0,r['start']), starts[ix], starts[ix]+max(0,r['duration'])])
            cuts = sorted(x for x in points if x <= limit)
            for a,b in zip(cuts,cuts[1:]):
                visible = [r for r in rows if r['kind']!=4]
                old = sorted(visible,key=lambda r:(max(r['order'],0),max(r['start'],0)))
                by_order = {max(r['order'],0):r for r in old if max(r['start'],0)<=a}
                current = [r['index'] for r in by_order.values() if r['duration']>0]
                proposed = [r['index'] for r in sorted(visible,key=lambda r:r['priority'])
                            if 0<=a-starts[r['index']]<r['duration']]
                if current!=proposed:
                    pos = 2 if set(current)==set(proposed) else 0
                    if changes[pos]<0:
                        changes[pos] = a
                    changes[pos+1] += b-a
        else:
            changes = ['NA']*4
        writer.writerow([name,rows[0]['version'],ref['reads'],len(rows),links,len(diff),changes_to_cues,end,linked,moved,*counts,rows[0]['loop_from'],*changes])
        summary.update(files=1,records=len(rows),with_links=int(links>0),links=links,
                       with_diff=int(bool(diff)),different_starts=len(diff),cue_diff=changes_to_cues,
                       end_diff=int(linked!=end),read_diff=int(bool(diff) and ref['reads']!='-'),
                       forward_links=sum(r['prev']>r['index'] for r in rows),
                       files_curves=int(counts[0]>0),files_blur=int(counts[1]>0),
                       files_angle108=int(counts[2]>0),files_flags=int(counts[3]>0))
print(dict(summary))

