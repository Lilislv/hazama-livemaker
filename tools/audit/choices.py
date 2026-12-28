"""Explore menu prefixes by replaying the same entry in a fresh VM."""
from pathlib import Path
import os, subprocess
A=Path(__file__).resolve().parents[2]/'target/audit-0616'
os.chdir(A)
os.environ['AUDIT_RUN']='choices'
jobs=Path('choices-jobs.tsv')
results=Path('choices-results.tsv')
out=Path('prefixes.tsv')
seen={}
for depth in range(10):
    batch=[s.split('\t') for s in results.read_text('utf8').splitlines()]
    assert len(batch)==len(jobs.read_text('utf8').splitlines())
    queue=[]
    for tag,status,pages in batch:
        assert tag not in seen
        seen[tag]=[tag,status,pages]
        if status.startswith('options-') and status!='options-':
            for index in status[8:].split(','):
                queue.append([tag+'_'+index,tag.split('_')[0]+'.lsb','0'])
    out.write_text(''.join('\t'.join(row)+'\n' for row in seen.values()),encoding='utf8')
    print(depth,len(batch),len(queue),flush=True)
    if not queue or depth>=9 or len(queue)+len(seen)>600:break
    jobs.write_text(''.join('\t'.join(row)+'\n' for row in queue),encoding='utf8')
    with Path(f'choices-{depth+1}.log').open('wb') as log:
        subprocess.run('cargo test --release --locked --offline --bin hazama-livemaker -- extended_audit --ignored --nocapture'.split(),stdout=log,stderr=log,check=True)

