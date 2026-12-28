use hazama_livemaker::{
    novel::{NovelText, Token},
    script::{Argument, Script},
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let s = Script::parse(&std::fs::read("target/game-data/000001DD.lsb")?)?;
    let Argument::Novel(raw) = &s.commands[11].arguments[0] else {
        return Ok(());
    };
    let n = NovelText::parse(raw)?;
    let mut groups = Vec::new();
    let (mut start, mut chars) = (0, 0);
    for (i, t) in n.tokens.iter().enumerate() {
        match t {
            Token::Character(_) | Token::StyledCharacter { .. } | Token::Image(_) => chars += 1,
            Token::Break(1) => {
                groups.push((start, i, chars));
                start = i + 1;
                chars = 0;
            }
            _ => {}
        }
    }
    groups.push((start, n.tokens.len(), chars));
    std::fs::write(
        "target/codex-reading/novel-groups.json",
        serde_json::to_vec(&groups)?,
    )?;
    Ok(())
}
