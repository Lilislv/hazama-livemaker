"""Join the original archive and sandbox VM traces. Export no story strings."""
from collections import Counter, defaultdict
from pathlib import Path
import json,csv,re
ROOT=Path(__file__).resolve().parents[2]
A=ROOT/'target/audit-0616'
OUT=ROOT/'notes/2026-12-15-audit'
OUT.mkdir(exist_ok=True)
def load(name):
    with (A/name).open(encoding='utf8') as f:return [json.loads(l) for l in f]
def table(file,head,rows):
    with (OUT/(file+'.tsv')).open('w',encoding='utf8',newline='') as f:
        writer=csv.writer(f,delimiter='\t',lineterminator='\n')
        writer.writerow(head.split())
        for row in rows:
            assert len(row)==len(head.split()), (file,len(row))
            # Whitelisted technical vocabulary, never Japanese names or paths.
            assert all(str(t).isascii() and '\t' not in str(t) and '\n' not in str(t) for t in row),file
            writer.writerow(row)
def key(s):return s.replace('\\','/').lower()
def join(s):return ','.join(map(str,sorted(set(s))))
def aid(i):return f'R{i:04}'
D=load('commands.jsonl')
R={r['id']:r for r in load('resources.jsonl')}
files={r['id']:r for r in load('files.jsonl')}
lookup={key(r['name']):i for i,r in R.items()}
assert len(lookup)==len(R)
assert all(s['cache'] for s in files.values())
def sid(i):
    n=files[i]['name']
    return n[:8] if re.fullmatch(r'[0-9A-Fa-f]{8}\.lsb',n) else f'S{i:04}'
def site(x):
    return sid(x[0])+':'+str(x[1])
scripts=defaultdict(list)
cs={}
for c in D:
    x=c['id'],c['i']
    scripts[x[0]].append(c);cs[x]=c
assert all(len(scripts[i])==files[i]['count'] for i in files)
survey=list(csv.DictReader((A/'target/scenario-survey-10018.tsv').open(encoding='utf8'),delimiter='\t'))
roots={lookup[key(r['script'])]:int(r['pages']) for r in survey}
assert len(roots)==221 and all(r['result']=='exit' for r in survey)
def results(group):
    path=A/('prefixes.tsv' if group=='choices' else group+'-results.tsv')
    return {tag:(out,int(pages)) for tag,out,pages in csv.reader(path.open(encoding='utf8'),delimiter='\t')}
extra=results('extra')
prefixes=results('choices')
isolated=results('blocks')
groups=['survey','live','slots','extra','choices']
letters=dict(zip(groups,'SLCXM'))
marked=defaultdict(set)
ran=defaultdict(set)
menu_hits=defaultdict(set)
menu_events=defaultdict(set)
hits={g:set() for g in groups}
evhits={g:set() for g in groups}
asset_runs=defaultdict(set)
branches=defaultdict(set)
loaded=set(); routes={}; motion=Counter(); flips=Counter(); stops=Counter()
seeds=defaultdict(set)
for g in groups:
    tracefiles=sorted((A/'traces'/g).glob('*.tsv'))
    assert len(tracefiles)==dict(survey=221,live=11,slots=3,extra=183,choices=len(prefixes))[g]
    for f in tracefiles:
        root=sid(lookup[key(f.stem)]) if g=='survey' else g+'_'+f.stem.removeprefix('live_')
        if g=='choices': assert f.stem in prefixes
        if g=='extra': assert f.stem in extra
        for line in f.read_text(encoding='utf8').splitlines():
            p,i,k,n=line.split('\t')
            if k=='A' and key(p) not in lookup: continue  # separate save archive
            idx=lookup[key(p)]
            x=(idx,int(i));n=int(n)
            if k=='A':
                asset_runs[idx].add(root);ran[idx].add(letters[g])
                continue
            assert x in cs,x
            if k=='H':hits[g].add(x);seeds[idx].add(root)
            if k=='N':loaded.add(x);marked[x].add(letters[g])
            if k=='H' and g=='choices':menu_hits[f.stem].add(x)
            if k.startswith('B'):branches[x].add(k[1])
            if k.startswith('T'):
                y=x+(int(k[2:]),)
                evhits[g].add(y)
                if g=="choices":menu_events[f.stem].add(y)
                routes.setdefault(y,set()).add(k[1])
            if k.startswith('F'):flips[g,root,*k[1:].split(':')]+=n
            if k.startswith('M'):motion[g,root,*k[1:].split(':')]+=n
            if k.startswith('D'):stops[g,root,*k[1:].split(':')]+=n
H=set.union(*hits.values()); E=set.union(*evhits.values())
assert loaded<=H
def groups_hit(k,fields):return ''.join(letters[g] for g in groups if k in fields[g]) or '-'
def bhit(x):return ''.join(sorted(branches.get(x,()))) or '-'
def branch(c):
    return c['op'] in ('If','Else','Elseif','While','Exit','Call','Jump','Break','Continue','Wait')
def dynamic(c):
    return branch(c) and c['op']!='Else' and c['args'][0]=='?'
def txt(c):
    return c['text'] or {}
def token(k,ev):
    if not ev:return 'END'
    return ev[0]
def transition(e):
    if e and e[0] in ('CREATECG','CHANGECG','DELETECG'):
        j={'CREATECG':8,'CHANGECG':4,'DELETECG':2}[e[0]]
        return (e[j] or 'none',e[j+1],e[j+2],e[j+3],e[j+5])
def variant(e):
    if not e:return 'END'
    name=e[0]
    w=transition(e)
    if w:
        asset=''
        if name!='DELETECG':
            asset='color' if e[2].startswith('$') else e[2].rsplit('.',1)[-1].lower()
            if asset not in ['gal','lcm','lmt','color']:asset='other'
            asset+=':'+e[3]+':'
        return name+':'+asset+w[0]+':'+('timed' if int(w[1]) else 'instant')
    positions={'WAIT':[2,3],'PLAYMOVIE':[2,5,6,8],'QUAKE':[2,3],'MOTION':[3,6,7],
        'MESON':[1],'MESOFF':[1],'WAITPLAY':[2],'PLAYSND':[3],'CHGVOL':[4],'STOPSND':[3]}
    return ':'.join([name]+[e[j] for j in positions.get(name,[])])
def find_resource(e):
    if not e:return None
    k=e[0]
    if k in ['CREATECG','CHANGECG']:path=e[2]
    elif k=='PLAYMOVIE':path='MOVIE/'+e[1]
    elif k=='PLAYSND':path='サウンド/'+e[1]
    else:return None
    return lookup.get(key(path))
events={}; sequences=defaultdict(list); features=defaultdict(set); tok_sites=defaultdict(list)
cmd_sites=defaultdict(list); script_events=defaultdict(list); resource_sources=defaultdict(set)
condition_rows=[];edges=[]; refs=defaultdict(set)
for x,c in cs.items():
    i=x[0];op=c['op']; t=txt(c)
    if c['muted']:continue
    for s in c['refs']:
        dep=lookup.get(key(s))
        if dep!=None:resource_sources[dep].add(site(x))
    cmd_sites[op].append(x)
    for k in ['op:'+op]+['prop:'+op+'/'+str(v) for v in c['props']]+['fn:%02X/%s'%(fn,n) for fn,n in c['fn']]:
        features[i].add(k)
    if c['target']:
        dst,index=c['target']
        dest=lookup.get(key(dst).replace('.lsc','.lsb')) if dst else i
        valid=dest in files and index<files[dest]['count']
        edges.append([sid(i),x[1],c['line'],op,sid(dest) if dest in files else '-',index,int(valid),groups_hit(x,hits),bhit(x)])
        if valid:refs[dest].add(i)
    if branch(c):
        condition_rows.append([sid(i),x[1],c['line'],op,c['args'][0] if op!='Else' else 'else',groups_hit(x,hits),bhit(x)])
    if not t:continue
    for speed in t['speeds']:features[i].add('speed:'+speed)
    for tag in t['tags']:features[i].add('record:'+tag)
    prev=[]
    for n,run,neg,e in t['events']:
        y=x+(n,);k=token(y,e);v=variant(e)
        events[y]=(k,v,e,run,neg)
        tok_sites[k].append(y)
        script_events[i].append(y)
        features[i].add('event:'+v)
        dep=find_resource(e)
        if dep is not None:resource_sources[dep].add(site(x)+':'+str(n))
        prev.append((y,('neg+' if neg else 'text+' if run else '')+k))
        if len(prev)>=3:
            seq=prev[-3:]
            sequences['>'.join(z[1] for z in seq)].append(tuple(z[0] for z in seq))
assert not E-events.keys(),list(E-events.keys())[:3]
assert all(cs[x]['text'] for x in loaded)
table('branches','script index line op condition runs outcomes',condition_rows)
table('targets','script index line op dest dest_index valid runs outcomes',edges)
def frequencies(sites,obs,allhits):
    for k,xs in sorted(sites.items()):
        yield [k,len(xs),len(set(x[0] for x in xs)),*[sum(x in obs[g] for x in xs) for g in groups],sum(x in allhits for x in xs),sum(x not in allhits for x in xs)]
head='kind sites scripts survey live current extra choices seen missed'
table('commands',head,frequencies(cmd_sites,hits,H))
table('events',head+' via_script via_vm',[row+[sum(route in routes.get(y,()) for y in tok_sites[row[0]]) for route in ['S','V']] for row in frequencies(tok_sites,evhits,E)])
table('flips','group run mode ms reverse stop stay delete p0 p1 calls', [list(t)+[n] for t,n in sorted(flips.items())])
table('motion','group run property_1based ms easing calls',[list(t)+[n] for t,n in sorted(motion.items())])
table('stops','group run video ms calls',[list(t)+[n] for t,n in sorted(stops.items())])


def label(y):
    return site(y)+':'+str(y[2]) if len(y)==3 else site(y)
def mask(s):
    return ''.join(k for k in letters.values() if k in s) or '-'
def count_seen(xs,pool):
    return sum(x in pool for x in xs)
def short_counts(xs):
    return ','.join(str(k)+'='+str(v) for k,v in sorted(Counter(xs).items()))
def ordered(d):
    return ','.join(str(k)+'='+str(v) for k,v in sorted(d.items()))
baseline=hits['survey']|hits['live']|hits['slots']|hits['extra']
base_e=evhits['survey']|evhits['live']|evhits['slots']|evhits['extra']
def runrows():
    for tag,(status,pages) in prefixes.items():
        path=tag.split('_')
        h=menu_hits[tag];e=menu_events[tag]
        yield [path[0],'.'.join(path[1:]) or '-',len(path)-1,status,pages,len(h),len(e),len(h-baseline),len(e-base_e)]
table('choices','script path depth status pages reached events outside_base events_outside_base',runrows())
table('edge_tests','script index outcome pages',[[sid(int(t.split('_')[0][1:])),t.split('_')[1],s,p] for t,(s,p) in results('edges').items()])
direct={};direct_load=set();direct_ev=set()
for tag,(status,pages) in isolated.items():
    i,j=map(int,tag[1:].split('_'))
    x=i,j
    direct[x]=(status,pages)
    for line in (A/'traces/blocks'/(tag+'.tsv')).read_text('utf8').splitlines():
        p,n,k,_=line.split('\t')
        if key(p)!=key(files[i]['name']) or int(n)!=j:continue
        if k=='N':direct_load.add(x)
        if k.startswith('T'):direct_ev.add(x+(int(k[2:]),))
assert direct_ev<=events.keys()
assert direct_load<=direct.keys()
blocks={x for x,c in cs.items() if txt(c)}
assert blocks==loaded|direct.keys()
def blockrows():
    for x in sorted(blocks):
        c=cs[x];t=txt(c);ys=[x+(e[0],) for e in t['events']]
        yield [*site(x).split(':'),c['line'],int(c['no_update']),','.join(c['args'][1:]),t['records'],t['literal'],t['variables'],ordered(t['speeds']),ordered(t['tags']),ordered(t['breaks']),join(t['styles']),short_counts(events[y][0] for y in ys),len(ys),groups_hit(x,hits),mask(marked[x]),count_seen(ys,E),*direct.get(x,('-',0)),int(x in direct_load),count_seen(ys,direct_ev),sum(y not in E and y not in direct_ev for y in ys)]
table('blocks','script index line no_update params records chars vars speeds tags breaks styles event_counts events hit parsed seen isolated_status isolated_pages isolated_parsed isolated_seen unseen_even_isolated',blockrows())
variants=defaultdict(list)
for y,(k,v,*_) in events.items():variants[v].append(y)
table('variants',head,frequencies(variants,evhits,E))
variant_counts={v:len({x[0] for x in sites}) for v,sites in variants.items()}
def event_rows():
    for y,(k,v,e,chars,neg) in events.items():
        if y in E and len(variants[v])>10 and variant_counts[v]>1:continue
        yield [sid(y[0]),y[1],y[2],v,chars,int(neg),groups_hit(y,evhits),int(y in direct_ev)]
table('special_events','script index token variant preceding_chars negative runs isolated',event_rows())
def triples():
    for seq,occ in sorted(sequences.items(),key=lambda z:(len(z[1]),z[0])):
        ys=[triple[0] for triple in occ]
        yield [seq,len(occ),len({y[0] for y in ys}),sum(all(y in E for y in triple) for triple in occ),','.join(map(label,ys[:10]))]
table('chains','sequence sites scripts all_three_seen first_ten',triples())
feature_files=defaultdict(set)
for i,fs in features.items():
    for feat in fs:feature_files[feat].add(i)
def feature_rows():
    for feat,ids in sorted(feature_files.items(),key=lambda t:(len(t[1]),t[0])):
        yield [feat,len(ids),join(sid(i) for i in ids)]
table('features','feature scripts locations',feature_rows())
def rare(i):
    return [k for k in features[i] if len(feature_files[k])==1]
unique_sequences=Counter(occ[0][0][0] for occ in sequences.values() if len(occ)==1)
has_pause={y[0] for y in tok_sites['PAUSE']}
def category(i):
    if i in roots:return 'survey'
    if sid(i) in extra:return 'extra'
    if i in has_pause:return 'shared'
    if not scripts[i]:return 'empty'
    return 'other'
def script_rows():
    for i in sorted(files):
        xs=[(i,c['i']) for c in scripts[i]]
        ys=script_events[i];bs=[x for x in xs if x in blocks]
        ps=[y for y in ys if events[y][0]=='PAUSE']
        yield [sid(i),aid(i),category(i),*extra.get(sid(i),('exit',roots[i]) if i in roots else ('-',0)),len(xs),count_seen(xs,H),sum(cs[x]['no_update'] for x in xs),len(refs[i]-{i}),len(seeds[i]),len(bs),count_seen(bs,loaded),count_seen(bs,direct_load-loaded),sum(txt(cs[x])['literal'] for x in bs),len(ys),count_seen(ys,E),count_seen(ys,direct_ev-E),len(ps),count_seen(ps,E),sum(dynamic(cs[x]) for x in xs),sum(dynamic(cs[x]) and len(branches[x])==2 for x in xs),unique_sequences[i],join(rare(i)),short_counts(cs[x]['op'] for x in xs),short_counts(events[y][0] for y in ys)]
table('scripts','script archive group status pages commands seen no_update incoming seeds blocks parsed isolated_only chars events reached isolated_events_only pauses pauses_reached dynamic two_outcomes unique_chains sole_features ops event_counts',script_rows())


anims={i:r['meta'] for i,r in R.items() if r['ext'] in ('lcm','lmt')}
gals={i:r['meta'] for i,r in R.items() if r['ext']=='gal'}
assert not any(r.get('error') or r.get('aliases') for r in R.values())
absent=sorted({key(p) for i in anims for p in R[i]['deps'] if key(p) not in lookup})
missing={p:f'U{n:03}' for n,p in enumerate(absent,1)}
def anim_rows():
    for i,m in anims.items():
        deps=[key(p) for p in R[i]['deps']]
        yield [aid(i),R[i]['ext'],m['width'],m['height'],m['duration'],m['clips'],m['tracks'],m['peak'],m['last_visible'],m['empty'],m['cue_count'],m['fired'],join(m['flags']),len(m['missing']),join(missing[p] for p in deps if p in missing),','.join('/'.join(map(str,x)) for x in m['missing']),len(resource_sources[i]),mask(ran[i]),len(asset_runs[i]),join(resource_sources[i]),join(asset_runs[i])]
table('animations','asset ext w h duration clips tracks peak last empty_frames cues fired flags missing_clips missing_ids track_start_end literal_sites reads run_count sources runs',anim_rows())
table('multiframe','asset frames layers0 w h reads run_count sources runs',[[aid(i),m['frames'],m['layers'],m['width'],m['height'],mask(ran[i]),len(asset_runs[i]),join(resource_sources[i]),join(asset_runs[i])] for i,m in gals.items() if m['frames']>1])
table('archive','type entries bytes reads_unique',[[ext,len(ids),sum(R[i]['bytes'] for i in ids),sum(bool(ran[i]) for i in ids)] for ext in sorted({r['ext'] for r in R.values()}) if (ids:=[i for i,r in R.items() if r['ext']==ext])])
def coverage():
    stages=[('S',groups[:1]),('SLC',groups[:3]),('SLCX',groups[:4]),('SLCXM',groups)]
    for name,gs in stages:
        h=set.union(*(hits[g] for g in gs))
        e=set.union(*(evhits[g] for g in gs))
        b={x for x in marked if marked[x]&set(name)}
        yield [name,len({x[0] for x in h}),len(h),len(b),len(e),count_seen(tok_sites['PAUSE'],e)]
    yield ['all',len(files),len(cs),len(blocks),len(events),len(tok_sites['PAUSE'])]
table('coverage','groups scripts instructions parsed_blocks event_positions pause_positions',coverage())


assert len(prefixes)==sum(len(status[8:].split(',')) for status,_ in prefixes.values() if status.startswith('options-') and status!='options-')+sum(s=='wait' for s,_ in extra.values())
assert all(tag+'_'+option in prefixes for tag,(status,_) in prefixes.items() if status.startswith('options-') and status!='options-' for option in status[8:].split(','))
assert all(y[:2] in loaded for y in E)
assert all(y[:2] in direct_load for y in direct_ev)
assert not events.keys()-(E|direct_ev)
def gaps():
    for i,commands in scripts.items():
        start=None
        for j in range(len(commands)+1):
            if j<len(commands) and (i,j) not in H:
                if start is None:start=j
            elif start is not None:
                rows=commands[start:j]
                yield [sid(i),start,j-1,rows[0]['line'],rows[-1]['line'],j-start,short_counts(c['op'] for c in rows)]
                start=None
table('unreached','script first_index last_index first_line last_line count ops',gaps())
assert sum(r[5] for r in gaps())==len(cs)-len(H)
def aggs():
    for i in sorted(files):
        for c in scripts[i]:
            x=i,c['i']
            if c['op'] in ('Flip','MovieStop','TextIns','GameSave','GameLoad','MenuClose','PrevMenuNew','DoEvent','MapImgNew','MemoNew','CGCaption','ClrRead') or c['fn']:
                yield [sid(i),x[1],c['line'],c['op'],int(c['no_update']),groups_hit(x,hits),join('%02X/%s'%(k,n) for k,n in c['fn']),join(c['props']),'/'.join(c['args']) if c['op'] in ('Flip','MovieStop','TextIns') else '-']
table('code_sites','script index line op no_update runs functions props params',aggs())
def unknown_refs():
    roots={p.split('/')[0] for p in lookup if '/' in p}
    unresolved={}
    def ref(p):
        return unresolved.setdefault(p,f'V{len(unresolved)+1:03}')
    for y,(k,v,e,*_) in events.items():
        if k not in ('CREATECG','CHANGECG','PLAYSND','PLAYMOVIE') or e[2].startswith('$') or find_resource(e)!=None:continue
        p=key(e[2] if k in ('CREATECG','CHANGECG') else e[1])
        yield [ref(p),label(y),k,p.split('.')[-1],groups_hit(y,evhits),int(y in direct_ev),'-']
    for x,c in cs.items():
        for p in map(key,c['refs']):
            if not p.endswith(('.gal','.wmv','.ogg','.lmt','.lcm')) or p in lookup or '/' not in p or p.split('/')[0] not in roots:continue
            base,name=p.rsplit('/',1)
            alias=lookup.get(base+'/_'+name)
            yield [ref(p),label(x),c['op'],p.split('.')[-1],groups_hit(x,hits),'-',aid(alias) if alias!=None else '-']
table('unresolved','ref site kind extension runs isolated underscore_alias',unknown_refs())
# Selection includes unseen sites. A candidate is a location to verify in the original player.
def candidate_rows():
    for i in files:
        ys=script_events[i]
        problems=[]
        if sid(i) in extra and extra[sid(i)][0]=='wait':problems.append('interaction')
        if any(c['text'] and c['no_update'] for c in scripts[i]):problems.append('no_update_text')
        if any('5' in txt(c).get('tags',{}) for c in scripts[i]):problems.append('indent')
        if any(events[y][0] in ('SAVELOADENABLE','SAVELOADDISABLE','LOCK','UNLOCK') for y in ys):problems.append('control')
        if any(events[y][0] in ('CREATECG','CHANGECG') and not events[y][2][2].startswith('$') and find_resource(events[y][2])==None for y in ys):problems.append('missing_image')
        if any(s==sid(i) and not ok for s,_,_,_,_,_,ok,*_ in edges):problems.append('invalid_target')
        if any(c['text'] and (i,c['i']) not in loaded and (i,c['i']) not in direct_load for c in scripts[i]):problems.append('no_target')
        if any(y not in E for y in ys):problems.append('event_gap')
        if any(variant_counts[events[y][1]]==1 for y in ys):problems.append('sole_variant')
        if unique_sequences[i]:problems.append('unique_chain')
        if not problems:continue
        relevant=[y for y in ys if variant_counts[events[y][1]]==1 or y not in E]
        yield [sid(i),category(i),join(problems),len(ys)-count_seen(ys,E),unique_sequences[i],join(events[y][1] for y in ys if variant_counts[events[y][1]]==1),','.join(label(y) for y in relevant[:3])]
table('candidates','script group reasons unseen_events unique_chains sole_variants first_events',sorted(candidate_rows(),key=lambda row:(-row[3],-row[4],row[0])))


# Static order of the embedded event records. No runtime branching is inferred.
def layers():
    ids={}
    def alias(k):
        return ids.setdefault(k,'L%04d'%(len(ids)+1))
    prev={}
    for y,(k,v,e,n,neg) in events.items():
        w=transition(e)
        if not w and k not in ('WAITPLAY','MESON','MESOFF','MOTION','WAIT','TEXTCLEAR','NOREPAGE','PAUSE','MESEND'):continue
        targets=e[1].split(',') if w else [e[2]] if k=='MOTION' else [e[1]] if k=='WAITPLAY' else []
        names=[alias(t) for t in targets]
        r=find_resource(e)
        resource=aid(r) if r!=None else ('color' if e[2].startswith('$') else 'absent') if k in ('CREATECG','CHANGECG') else '-'
        ms=w[1] if w else e[5] if k=='MOTION' else e[1] if k=='WAIT' else '-'
        args='/'.join(w) if w else '/'.join(e[3:]) if k=='MOTION' else e[1] if k in ('MESON','MESOFF') else '-'
        prior=[]
        for name in names:
            key_=y[:2]+(name,)
            if key_ in prev:
                z=prev[key_]
                prior.append(name+'='+events[z][0]+'@'+str(z[2]))
            if w:prev[key_]=y
        yield [sid(y[0]),y[1],y[2],v,n,int(neg),','.join(names),resource,ms,args,','.join(prior),groups_hit(y,evhits),int(y in direct_ev)]
table('layers','script index token variant chars_before negative targets asset ms params previous_cg_in_block runs isolated',layers())

