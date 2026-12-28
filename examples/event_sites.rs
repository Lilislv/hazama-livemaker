//! Offline event metadata only; never prints dialogue or captions.
use hazama_livemaker::{
    novel::{NovelText, Token},
    script::{Argument, Script},
};
use std::{error::Error, fs};
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let s = Script::parse(&fs::read(format!("target/game-data/{}.lsb", args[0]))?)?;
    let start: u32 = args.get(1).and_then(|x| x.parse().ok()).unwrap_or(0);
    let end: u32 = args.get(2).and_then(|x| x.parse().ok()).unwrap_or(start);
    for (i, c) in s
        .commands
        .iter()
        .enumerate()
        .filter(|(_, c)| (start..=end).contains(&c.line))
    {
        for a in &c.arguments {
            if let Argument::Novel(raw) = a {
                let n = NovelText::parse(raw)?;
                println!("{i}/{} tokens={}", c.line, n.tokens.len());
                for (j, t) in n.tokens.iter().enumerate() {
                    match t {
                        Token::Event(e) => {
                            println!("{j} event {}", e.trim_matches('\u{1}').replace('\r', "|"))
                        }
                        Token::Break(b) => println!("{j} break {b}"),
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}
