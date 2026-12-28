//! Private scratch data only. No dialogue, variable values or captions.
use hazama_livemaker::{
    archive::Archive,
    novel::{NovelText, Token},
    script::{Argument, Expression, Operand, Script},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufWriter, Write};
fn shape(e: &Expression) -> String {
    if e.is_empty() {
        return "_".into();
    }
    if let [op] = e.as_slice()
        && op.operator == 1
        && let [v] = op.operands.as_slice()
    {
        return match v {
            Operand::Flag(n) => n.to_string(),
            Operand::Integer(n) => n.to_string(),
            Operand::Text(s) if s.is_empty() => "empty".into(),
            Operand::Text(_) => "string".into(),
            Operand::Extended(_) => "real".into(),
            _ => "?".into(),
        };
    }
    "?".into()
}
fn novel(data: &[u8]) -> Result<Value, std::io::Error> {
    let n = NovelText::parse(data)?;
    let mut tags = BTreeMap::new();
    let mut cond = BTreeMap::new();
    let mut speeds = BTreeMap::new();
    let mut breaks = BTreeMap::new();
    let mut events = Vec::new();
    let mut variables = 0;
    let mut run = 0usize;
    let mut negative = false;
    let mut total = 0;
    let mut style = BTreeSet::new();
    for r in &n.records {
        *tags.entry(r.tag).or_insert(0) += 1;
        *cond.entry(r.condition).or_insert(0) += 1;
        if let Some(s) = r.speed {
            *speeds.entry(s).or_insert(0) += 1;
            negative |= s < 0;
        }
        let Some(i) = r.token else { continue };
        match &n.tokens[i] {
            Token::Break(b) => {
                *breaks.entry(*b).or_insert(0) += 1;
            }
            Token::Event(e) => {
                events.push((
                    i,
                    run,
                    negative,
                    e.trim_matches('\u{1}').lines().collect::<Vec<_>>(),
                ));
                run = 0;
                negative = false;
            }
            Token::StyledCharacter { style: s, .. } => {
                style.insert(*s);
                run += 1;
                total += 1;
            }
            Token::Character(_) => {
                run += 1;
                total += 1;
            }
            Token::Variable(_) | Token::StyledVariable { .. } | Token::HistoryVariable(_) => {
                variables += 1
            }
            Token::Image(_) => {}
        }
    }
    Ok(
        json!({"records":n.records.len(),"tokens":n.tokens.len(),"tags":tags,"conditions":cond,"nonempty_conditions":n.conditions.iter().filter(|s|!s.is_empty()).count(),"speeds":speeds,"breaks":breaks,"variables":variables,"literal":total,"events":events,"styles":style}),
    )
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ar = Archive::open(std::env::var_os("HAZAMA_EXE").unwrap())?;
    let all: Vec<_> = ar.entries().iter().map(|e| e.name.to_owned()).collect();
    let mut out = BufWriter::new(std::fs::File::create("commands.jsonl")?);
    let mut ids = BufWriter::new(std::fs::File::create("files.jsonl")?);
    let mut cached = BTreeMap::new();
    for f in std::fs::read_dir("target/game-data")? {
        let p = f?.path();
        if p.extension().is_some_and(|s| s == "lsb") {
            let raw = std::fs::read(&p)?;
            cached
                .entry(raw)
                .or_insert_with(Vec::new)
                .push(p.file_name().unwrap().to_string_lossy().to_string());
        }
    }
    let mut n = 0;
    let mut matching = 0;
    for (id, p) in all
        .iter()
        .enumerate()
        .filter(|(_, name)| name.to_ascii_lowercase().ends_with(".lsb"))
    {
        let data = ar.read(p)?;
        let s = Script::parse(&data)?;
        let cache = cached.get(&data);
        if cache.is_some() {
            matching += 1;
        }
        writeln!(
            ids,
            "{}",
            json!({"id":id,"name":p,"count":s.commands.len(),"cache":cache})
        )?;
        for (i, c) in s.commands.iter().enumerate() {
            n += 1;
            let mut props = Vec::new();
            let mut funcs = Vec::new();
            let mut ops = Vec::new();
            let mut refs = BTreeSet::new();
            let mut sys = BTreeSet::new();
            let mut args = Vec::new();
            let mut target = Value::Null;
            let mut text = Value::Null;
            let mut see = |e: &Expression| {
                for op in e {
                    ops.push(op.operator);
                    if let Some(f) = op.function {
                        funcs.push((f, op.operands.len()));
                    }
                    for v in &op.operands {
                        match v {
                            Operand::Text(t)
                                if [".gal", ".lsb", ".lsc", ".lcm", ".lmt", ".ogg", ".wmv"]
                                    .iter()
                                    .any(|ext| t.to_ascii_lowercase().contains(ext)) =>
                            {
                                refs.insert(t.to_string());
                            }
                            Operand::Variable(v) if v.starts_with('@') => {
                                sys.insert(v.to_ascii_lowercase());
                            }
                            _ => {}
                        }
                    }
                }
            };
            for a in &c.arguments {
                match a {
                    Argument::Expression(e) => {
                        args.push(shape(e));
                        see(e);
                    }
                    Argument::ExpressionList(es) => {
                        args.push(es.iter().map(shape).collect::<Vec<_>>().join(","));
                        for e in es {
                            see(e);
                        }
                    }
                    Argument::Properties(ps) => {
                        for (k, e) in ps {
                            if !e.is_empty() {
                                props.push(*k);
                                see(e);
                            }
                        }
                    }
                    Argument::Target(t) => {
                        target = json!([t.page, t.index]);
                    }
                    Argument::Novel(raw) => {
                        text = novel(raw)?;
                    }
                    _ => {}
                }
            }
            let row = json!({"id":id,"i":i,"line":c.line,"level":c.indent,"op":c.name,"muted":c.muted,"no_update":c.no_update,
                "args":args,"target":target,"props":props,"fn":funcs,"ops":ops,"refs":refs,"sys":sys,"text":text});
            writeln!(out, "{row}")?;
        }
    }
    println!("{n} instructions, {matching} cached scripts matched by bytes");
    Ok(())
}
