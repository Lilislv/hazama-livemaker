//! Offline control-flow scan. Never prints literal script strings or novel text.
use hazama_livemaker::script::{Argument, Script};
use std::{error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    for file in fs::read_dir("target/game-data")? {
        let file = file?;
        if file.path().extension().is_none_or(|s| s != "lsb") {
            continue;
        }
        let name = file.file_name().to_string_lossy().into_owned();
        let script = Script::parse(&fs::read(file.path())?)?;
        for (index, c) in script.commands.iter().enumerate() {
            if args.first().is_some_and(|s| s == "--component") {
                for a in &c.arguments {
                    if let Argument::Properties(ps) = a
                        && ps.iter().any(|(key,e)|*key==1 && e.iter().any(|op|op.operands.iter().any(|o|matches!(o,hazama_livemaker::script::Operand::Text(t) if Some(t)==args.get(1))))) {
                            println!("{name}:{} {index} {}",c.line,c.name);
                            for (key,e) in ps.iter().filter(|(k,_)|matches!(k,1|2|4|5|6|7|117|118|119|120)) {
                                println!(" {key}: {e:?}");
                            }
                    }
                }
            }
            let selected = args.first().is_some_and(|s| name.starts_with(s));
            let exit_target = c.arguments.iter().any(|a| matches!(a, Argument::Target(t) if t.page.contains("000000F2") && (874..=877).contains(&t.index)));
            let mut vars = Vec::new();
            let mut functions = Vec::new();
            for a in &c.arguments {
                let expressions = match a {
                    Argument::Expression(e) => vec![e],
                    Argument::ExpressionList(es) => es.iter().collect(),
                    Argument::Properties(ps) => ps.iter().map(|(_, e)| e).collect(),
                    _ => Vec::new(),
                };
                for e in expressions {
                    for op in e {
                        if let Some(id) = op.function {
                            functions.push(id);
                        }
                        if op.destination.starts_with('@') {
                            vars.push(op.destination.clone());
                        }
                    }
                }
            }
            if selected
                || exit_target
                || c.name == "Terminate"
                || vars
                    .iter()
                    .any(|v| matches!(v.to_ascii_lowercase().as_str(), "@fullscr" | "@title"))
            {
                println!(
                    "{name}:{} index={index} indent={} muted={} {} functions={functions:x?} writes={vars:?}",
                    c.line, c.indent, c.muted, c.name
                );
                for a in &c.arguments {
                    if let Argument::Target(t) = a {
                        println!(" target {}:{}", t.page, t.index);
                    }
                }
            }
        }
    }
    Ok(())
}
