from pathlib import Path
import json,csv,sys
A=Path(__file__).resolve().parents[2]/'target/audit-0616'
files={s['id']:s['name'] for s in map(json.loads,(A/'files.jsonl').read_text('utf8').splitlines())}
scripts={p:[] for p in files.values()}
for d in map(json.loads,(A/'commands.jsonl').read_text('utf8').splitlines()):
    scripts[files[d['id']]].append(d)
roots={r['script'] for r in csv.DictReader((A/'target/scenario-survey-10018.tsv').open(encoding='utf8'),delimiter='\t')}
group=sys.argv[1]
seen=set()
for g in ['survey','live','slots']+(['extra'] if group=='blocks' else []):
    for f in (A/'traces'/g).glob('*.tsv'):
        for row in f.read_text('utf8').splitlines():
            p,i,k,n=row.split('\t')
            if k=='N':seen.add((p.lower(),int(i)))
with (A/(group+'-jobs.tsv')).open('w',encoding='utf8',newline='\n') as f:
    for idx,p in files.items():
        cmds=scripts[p]
        if group=='extra' and p not in roots and [d['op'] for d in cmds[:6]]==['Jump','Label','Exit','Label','Jump','Wait'] and any(e and e[0]=='PAUSE' for d in cmds if d['text'] for *_,e in d['text']['events']):
            print(p[:8],p,0,sep='\t',file=f)
        if group=='blocks':
            for c in cmds:
                if c['text'] and (p.lower(),c['i']) not in seen:
                    print(f"R{idx:04}_{c['i']}",p,c['i'],sep='\t',file=f)
        if group=='edges':
            for c in cmds:
                if c['target'] and c['target'][0] and scripts.get(c['target'][0])==[]:
                    print(f"R{idx:04}_{c['i']}",p,c['i'],sep='\t',file=f)
        if group=='choices':
            for row in (A/'extra-results.tsv').read_text('utf8').splitlines():
                tag,status,pages=row.split('\t')
                if status=='wait' and p==tag+'.lsb':
                    print(tag,p,0,sep='\t',file=f)
