"""Create an isolated instrumented crate for the LiveMaker archive audit."""
from pathlib import Path
import shutil
import hashlib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = ROOT / 'target/audit-0616'
for sub in ['traces','target/game-data','examples']:
    (OUT/sub).mkdir(parents=True,exist_ok=True)
for path in [ROOT/'Cargo.toml',ROOT/'Cargo.lock',*(ROOT/'src').rglob('*.rs')]:
    target = OUT / path.relative_to(ROOT)
    target.parent.mkdir(parents=True,exist_ok=True)
    shutil.copyfile(path,target)
(OUT/'sources.sha256').write_text(''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(ROOT)}\n' for p in sorted((ROOT/'src').rglob('*.rs'))))
def edit(name, a,b,expected=1):
    p=OUT/'src'/name
    s=p.read_text('utf8')
    assert s.count(a)==expected, (name,a,s.count(a))
    p.write_text(s.replace(a,b),'utf8')
def append(name,text):
    with (OUT/'src'/name).open('a',encoding='utf8') as f:f.write('\n'+text+'\n')

append('vm.rs',r'''
#[derive(Default)]
struct Audit {
    tag: String,
    rows: std::collections::BTreeMap<(String,usize,String),u64>,
}
impl Drop for Audit {
    fn drop(&mut self) {
        if self.rows.is_empty() {return;}
        let dir = std::env::var("AUDIT_RUN").expect("audit group");
        let tag = if self.tag.is_empty() {std::thread::current().name().unwrap_or("runner").rsplit("::").next().unwrap().to_string()} else {self.tag.clone()};
        let mut f=std::io::BufWriter::new(std::fs::File::create(format!("traces/{dir}/{tag}.tsv")).unwrap());
        for ((p,i,k),n) in &self.rows {writeln!(f,"{p}\t{i}\t{k}\t{n}").unwrap();}
        f.flush().unwrap();
    }
}
thread_local!{static AUDIT:std::cell::RefCell<Audit>=Default::default();}
pub fn audit_name(page:&str) {AUDIT.with_borrow_mut(|v|v.tag=page.into());}
fn seen(page:&str,idx:usize,tag:&str){
    AUDIT.with_borrow_mut(|v|*v.rows.entry((page.into(),idx,tag.into())).or_default()+=1);
}
''')
edit('vm.rs','        let continuation = matches!(command.name,','''        seen(&position.page,position.index,"H");
        let continuation = matches!(command.name,''')
edit('vm.rs','        let mut next = position.clone();\n        next.index += 1;\n        if !active {','''        seen(&position.page,position.index,if active {"B1"} else {"B0"});
        let mut next = position.clone();
        next.index += 1;
        if !active {''')
edit('vm.rs','            let previous_len = state.text.len();','''            if let Token::Event(e) = token {
                let route = if live_script && scripted_text_event(e) {"S"} else {"V"};
                seen(&position.page, self.text_instruction(position,state) as usize,&format!("T{route}{}",state.cursor));
            }
            let previous_len = state.text.len();''')
edit('vm.rs','                self.scene.flip(stay, &names, delete);','''                seen(&position.page,position.index,&format!("F{mode}:{}:{}:{}:{}:{}:{}:{}",duration,reverse as u8,stop as u8,stay as u8,delete as u8,params[0],params[1]));
                self.scene.flip(stay, &names, delete);''')
edit('vm.rs','                        let easing = match self.required(position, easing)?.number()? {','''                        let audit_easing=self.required(position,easing)?.number()?;
                        seen(&position.page,position.index,&format!("M{key}:{duration}:{audit_easing}"));
                        let easing = match audit_easing {''')
edit('vm.rs','                let novel = NovelText::parse(raw).map_err(|error| error.to_string())?;','''                seen(&position.page,position.index,"N");
                let novel = NovelText::parse(raw).map_err(|error| error.to_string())?;''')
edit('scenario_test.rs','    let (mut vm, _) = Vm::boot_project(open(source)?)?;','''    hazama_livemaker::vm::audit_name(page);
    let (mut vm, _) = Vm::boot_project(open(source)?)?;''')
for name in ['cinema','gal']:
    p=HERE/(name+'.rs')
    if p.exists():append(name+'.rs',p.read_text('utf8'))
for name in ['scan','assets','records']:
    p=HERE/(name+'.rs')
    if p.exists():shutil.copyfile(p,OUT/'examples'/p.name)

edit("lib.rs","mod cinema;","pub mod cinema;")
edit("cinema.rs","pub(crate) struct Cinema {","pub struct Cinema {")
edit('vm.rs','if condition_true(self.value(position, condition, None)?)? {','''let enabled = condition_true(self.value(position, condition, None)?)?;
                seen(&position.page,position.index,if enabled {"B1"} else {"B0"});
                if enabled {''',5)
edit('vm.rs','("While", [Expression(condition), Argument::Word(end)]) => {\n                if !condition_true(self.value(position, condition, None)?)? {','''("While", [Expression(condition), Argument::Word(end)]) => {
                let enabled = condition_true(self.value(position, condition, None)?)?;
                seen(&position.page,position.index,if enabled {"B1"} else {"B0"});
                if !enabled {''')
edit('vm.rs','                if self.scene.stop_movie(&track, millis == 0) {','''                let video = self.scene.stop_movie(&track,millis==0);
                seen(&position.page,position.index,&format!("D{}:{millis}",video as u8));
                if video {''')
edit('vm.rs','fn seen(page:&str','pub(crate) fn seen(page:&str')
edit('archive.rs','        Ok(decoded)\n','''        if std::env::var_os("AUDIT_RUN").is_some() {
            crate::vm::seen(&entry.name,0,"A");
        }
        Ok(decoded)
''')
edit('scenario_test.rs','fn probe(source: &Path, page: &str, limit: usize) -> Result<String, Box<dyn Error>> {\n    hazama_livemaker::vm::audit_name(page);','''fn probe(source: &Path, page: &str, limit: usize) -> Result<String, Box<dyn Error>> {
    explore(source,page,limit,0,"survey",page)
}
fn explore(source:&Path,page:&str,limit:usize,entry:u32,group:&str,tag:&str)->Result<String,Box<dyn Error>> {
    hazama_livemaker::vm::audit_name(tag);''')
edit('scenario_test.rs','hazama-survey-{}-{page}', 'hazama-survey-{}-{tag}')
edit('scenario_test.rs','    vm.capture_at(page, 0)?;', '''    vm.capture_at(page, entry)?;''')
edit('scenario_test.rs','    for _ in 0..2_000_000 {','''    for step in 0..2_000_000 {
        if group=="blocks" && step>0 && vm.call_depth()==0 && vm.text_cursor().is_none(){
            return Ok(format!("returned\\t{pages}"));
        }
        if group=="extra" && vm.call_depth()==0 && vm.instruction_location().is_some_and(|(p,_)|p!=page){
            return Ok(format!("transfer\\t{pages}"));
        }''')
edit('scenario_test.rs','if repeated > 7500 {','if repeated > if group=="survey"{7500}else{250} {')
append('scenario_test.rs',r'''
#[test]
#[ignore]
fn extended_audit()->Result<(),Box<dyn Error>>{
    let source=PathBuf::from(std::env::var_os("HAZAMA_GAME").unwrap());
    let group=std::env::var("AUDIT_RUN")?;
    let input=fs::read_to_string(format!("{group}-jobs.tsv"))?;
    let mut f=fs::File::create(format!("{group}-results.tsv"))?;
    let jobs=input.lines().collect::<Vec<_>>();
    for batch in jobs.chunks(4){
        std::thread::scope(|scope|{
            let mut tasks=Vec::new();
            for job in batch{
                let p=job.split('\t').collect::<Vec<_>>();
                let (tag,page,entry)=(p[0],p[1],p[2].parse::<u32>().unwrap());
                let (path,g)=(&source,group.as_str());
                tasks.push((tag,scope.spawn(move||explore(path,page,10000,entry,g,tag).unwrap_or_else(|e|{eprintln!("{tag}: {e}");"error\t0".into()}))));
            }
            for (tag,task) in tasks{
                writeln!(f,"{tag}\t{}",task.join().unwrap()).unwrap();
            }
        });
    }
    Ok(())
}
''')

edit('scenario_test.rs','if group=="extra" &&','if matches!(group,"extra"|"choices") &&')
edit('scenario_test.rs','    for step in 0..2_000_000 {','''    let mut options = tag.split('_').skip(1);
    for step in 0..2_000_000 {''')
edit('scenario_test.rs','                if repeated == 10',r'''                if group=="choices" && repeated==30 && vm.instruction_location().is_some_and(|(p,l)|p.ends_with("選択実行.lsb") && l==48) {
                    let mut title=Title{vm,reading:false,reading_choices:false,idle_delay:None};
                    let items=title.vm.scene().layers().iter().filter(|l|l.accepts_click).filter_map(|l|l.menu_item).collect::<BTreeSet<_>>();
                    let Some(option)=options.next() else {
                        let list=items.iter().map(|n|n.to_string()).collect::<Vec<_>>().join(",");
                        return Ok(format!("options-{list}\t{pages}"));
                    };
                    let item=option.parse::<usize>()?;
                    let Some(button)=title.find_button(|l|l.menu_item==Some(item)) else {return Ok(format!("absent\t{pages}"));};
                    title.run_click(&button)?;
                    vm=title.vm;
                    repeated=0;
                    wait_at=None;
                    continue;
                }
                if repeated == 10''')


# The common exit script is a valid isolated target in its own right.
edit('scenario_test.rs','if vm.instruction_location().is_some_and(|(p, _)| p == EXIT) {',
    'if group!="blocks" && vm.instruction_location().is_some_and(|(p, _)| p == EXIT) {')

