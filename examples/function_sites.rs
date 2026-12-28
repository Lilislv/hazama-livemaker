//! Offline call signatures; string literals and novel text are never emitted.
use hazama_livemaker::script::{Argument, Expression, Operand, Script};
use std::{error::Error, fs};
fn show(expression: &Expression, at: &str) {
    for op in expression {
        if let Some(
            id @ (0x17 | 0x19 | 0x1b | 0x33 | 0x34 | 0x40 | 0x41 | 0x46 | 0x7d | 0x87 | 0x9d | 0x9e
            | 0xa3 | 0xaa),
        ) = op.function
        {
            let args = op
                .operands
                .iter()
                .map(|x| match x {
                    Operand::Text(s) => format!("Text[{}]", s.len()),
                    other => format!("{other:?}"),
                })
                .collect::<Vec<_>>();
            println!("{at} fn{id:02x} {args:?}");
        }
    }
}
fn main() -> Result<(), Box<dyn Error>> {
    let mut files = fs::read_dir("target/game-data")?.collect::<Result<Vec<_>, _>>()?;
    files.sort_by_key(|x| x.file_name());
    for f in files {
        if f.path().extension().is_some_and(|x| x == "lsb") {
            let s = Script::parse(&fs::read(f.path())?)?;
            for c in s.commands {
                let at = format!("{}:{}", f.file_name().to_string_lossy(), c.line);
                for a in c.arguments {
                    match a {
                        Argument::Expression(e) => show(&e, &at),
                        Argument::Properties(p) => {
                            for (_, e) in p {
                                show(&e, &at);
                            }
                        }
                        Argument::ExpressionList(es) => {
                            for e in es {
                                show(&e, &at);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}
