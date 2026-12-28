use hazama_livemaker::script::{Argument, Script};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let s = Script::parse(&std::fs::read("target/game-data/0000001E.lsb")?)?;
    let mut out = String::new();
    for (i, c) in s.commands.iter().enumerate() {
        if true {
            out += &format!(
                "i={i} line={} {} {:?}\n",
                c.line,
                c.name,
                c.arguments
                    .iter()
                    .filter(|a| !matches!(a, Argument::Novel(_))
                        && !matches!(c.name, "Caption" | "MesNew"))
                    .collect::<Vec<_>>()
            );
        }
    }
    std::fs::write("target/codex-reading/report-script-structure.txt", out)?;
    Ok(())
}
