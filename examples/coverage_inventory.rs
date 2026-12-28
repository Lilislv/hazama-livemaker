//! Offline inventory; never emits literal novel text.
use hazama_livemaker::novel::{NovelText, Token};
use hazama_livemaker::script::{Argument, Expression, Operand, Script};
use serde_json::{Value, json};
use std::{collections::BTreeMap, error::Error, fs};

#[derive(Default)]
struct Inventory(BTreeMap<String, BTreeMap<String, (usize, String)>>);
impl Inventory {
    fn add(&mut self, group: &str, key: impl ToString, location: &str) {
        let row = self
            .0
            .entry(group.into())
            .or_default()
            .entry(key.to_string())
            .or_insert((0, location.into()));
        row.0 += 1;
    }
    fn expression(&mut self, expr: &Expression, at: &str) {
        for op in expr {
            self.add("operators", format!("0x{:02x}", op.operator), at);
            if let Some(id) = op.function {
                self.add("functions", format!("0x{id:02x}"), at);
                if matches!(id, 2 | 3) {
                    self.property(if id == 2 { "get" } else { "set" }, op.operands.get(1), at);
                }
            }
            for operand in &op.operands {
                if let Operand::Variable(name) = operand
                    && name.starts_with('@')
                {
                    self.add("system variables", name, at);
                }
            }
            if op.destination.starts_with('@') {
                self.add("system variable writes", &op.destination, at);
            }
        }
    }
    fn property(&mut self, kind: &str, value: Option<&Operand>, at: &str) {
        let key = match value {
            Some(Operand::Integer(n)) => format!("{}", n + 1),
            other => format!("dynamic {other:?}"),
        };
        self.add(&format!("properties {kind}"), key, at);
    }
}
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "--status") {
        let mut a = hazama_livemaker::archive::Archive::open("D:/ns2/orig-copy/save-at-copy.dat")?;
        fs::write(
            "target/codex-reading/coverage-original-status.bin",
            a.read("STATUSSAVEDATA")?,
        )?;
        return Ok(());
    }
    if let Some(id) = args.first() {
        let script = Script::parse(&fs::read(format!("target/game-data/{id}.lsb"))?)?;
        let start = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let end = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(u32::MAX);
        for (index, c) in script
            .commands
            .iter()
            .enumerate()
            .filter(|(_, c)| (start..=end).contains(&c.line))
        {
            print!("{index}/{} {} {} ", c.line, c.indent, c.name);
            for a in &c.arguments {
                if let Argument::Novel(raw) = a {
                    let n = NovelText::parse(raw)?;
                    if std::env::var_os("HAZAMA_TOKEN_KINDS").is_some() {
                        for (i, t) in n.tokens.iter().enumerate().take(50) {
                            match t {
                                Token::Event(e) => println!(
                                    "token {i}: event {}",
                                    e.trim_matches('\u{1}').lines().next().unwrap_or("")
                                ),
                                Token::Break(b) => println!("token {i}: break {b}"),
                                _ => println!("token {i}: glyph/variable"),
                            }
                        }
                    }
                    print!(
                        "[TpWord conditions={:?} variables={:?}] ",
                        n.conditions,
                        n.tokens
                            .iter()
                            .filter(|t| matches!(
                                t,
                                Token::Variable(_) | Token::StyledVariable { .. }
                            ))
                            .collect::<Vec<_>>()
                    );
                } else if let Argument::Expression(e) = a {
                    print!("[{}] ", compact(e));
                } else if let Argument::ExpressionList(es) = a {
                    for e in es {
                        print!("[{}] ", compact(e));
                    }
                } else if let Argument::Properties(ps) = a {
                    for (p, e) in ps {
                        if !e.is_empty() {
                            print!("{p}=[{}] ", compact(e));
                        }
                    }
                } else {
                    print!("{a:?} ");
                }
            }
            println!();
        }
        return Ok(());
    }
    let mut inv = Inventory::default();
    let mut files = fs::read_dir("target/game-data")?.collect::<Result<Vec<_>, _>>()?;
    files.sort_by_key(|e| e.file_name());
    let mut scripts = 0;
    let mut errors = Vec::new();
    let mut interesting = Vec::<Value>::new();
    for file in files {
        if file.path().extension().is_none_or(|x| x != "lsb") {
            continue;
        }
        scripts += 1;
        let id = file.file_name().to_string_lossy().into_owned();
        let script = match Script::parse(&fs::read(file.path())?) {
            Ok(s) => s,
            Err(e) => {
                errors.push(format!("{id}: {e}"));
                continue;
            }
        };
        for (instruction, c) in script.commands.into_iter().enumerate() {
            let at = format!("{id}:{}", c.line);
            inv.add("commands", c.name, &at);
            if c.muted {
                inv.add("muted commands", c.name, &at);
            }
            if matches!(c.name, "GetProp" | "SetProp" | "PropMotion") {
                let i = if c.name == "PropMotion" { 2 } else { 1 };
                if let Some(Argument::Expression(e)) = c.arguments.get(i) {
                    inv.property(
                        if c.name == "GetProp" { "get" } else { "set" },
                        e.last().and_then(|op| op.operands.first()),
                        &at,
                    );
                }
            }
            for arg in &c.arguments {
                match arg {
                    Argument::Expression(e) => inv.expression(e, &at),
                    Argument::ExpressionList(es) => {
                        for e in es {
                            inv.expression(e, &at);
                        }
                    }
                    Argument::Properties(ps) => {
                        for (p, e) in ps {
                            inv.add("properties create", p, &at);
                            if !e.is_empty() {
                                inv.add("properties configured", p, &at);
                            }
                            inv.expression(e, &at);
                        }
                    }
                    Argument::Novel(raw) => match NovelText::parse(raw) {
                        Ok(n) => {
                            for r in &n.records {
                                inv.add("TpWord record tags", r.tag, &at);
                                inv.add("TpWord condition references", r.condition, &at);
                                if let Some(s) = r.speed {
                                    inv.add("TpWord speed references", s, &at);
                                }
                            }
                            for _ in &n.conditions {
                                inv.add("TpWord conditions", "expression", &at);
                            }
                            for (token, t) in n.tokens.into_iter().enumerate() {
                                let name = match &t {
                                    Token::Character(_) => "Character".into(),
                                    Token::StyledCharacter { .. } => "StyledCharacter".into(),
                                    Token::StyledVariable { .. } => "StyledVariable".into(),
                                    Token::Variable(_) => "Variable".into(),
                                    Token::HistoryVariable(_) => "HistoryVariable".into(),
                                    Token::Image(_) => "Image".into(),
                                    Token::Break(n) => format!("Break({n})"),
                                    Token::Event(e) => {
                                        let name =
                                            e.trim_matches('\u{1}').lines().next().unwrap_or("");
                                        inv.add("TpWord events", name, &at);
                                        if !matches!(
                                            name,
                                            "PAUSE"
                                                | "REPAGE"
                                                | "NOREPAGE"
                                                | "TEXTCLEAR"
                                                | "MESEND"
                                        ) {
                                            interesting.push(json!({"at":at,"instruction":instruction,"token":token,"event":e}));
                                        }
                                        "Event".into()
                                    }
                                };
                                inv.add("TpWord tokens", name, &at);
                            }
                        }
                        Err(e) => errors.push(format!("{at}: {e}")),
                    },
                    _ => {}
                }
            }
        }
    }
    fs::create_dir_all("target/codex-reading")?;
    fs::write(
        "target/codex-reading/coverage-inventory.json",
        serde_json::to_vec_pretty(&json!({"scripts":scripts,"errors":errors,"groups":inv.0}))?,
    )?;
    fs::write(
        "target/codex-reading/coverage-events.json",
        serde_json::to_vec_pretty(&interesting)?,
    )?;
    println!("Scanned {scripts} scripts; {} parse errors", errors.len());
    for (group, rows) in inv.0 {
        println!(
            "{group}: {} kinds, {} uses",
            rows.len(),
            rows.values().map(|r| r.0).sum::<usize>()
        );
    }
    Ok(())
}

fn compact(e: &Expression) -> String {
    e.iter()
        .map(|o| {
            format!(
                "{}={}{:?}",
                o.destination,
                o.function
                    .map_or_else(|| format!("op{}", o.operator), |f| format!("fn{f:02x}")),
                o.operands
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}
