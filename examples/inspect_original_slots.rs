use hazama_livemaker::archive::Archive;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut a = Archive::open("D:/ns2/orig-copy/save-at-copy.dat")?;
    for n in [1, 2, 3, 4, 50, 150] {
        let b = a.read(&format!("GAMESAVEDATA{n}"))?;
        std::fs::write(format!("target/codex-reading/original-slot{n}.bin"), &b)?;
        println!("slot {n}: {} bytes", b.len());
    }
    let exe = std::fs::read_dir("D:/ns2/orig-copy/game")?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "exe"))
        .max_by_key(|p| p.metadata().map(|m| m.len()).unwrap_or(0))
        .ok_or("archive missing")?;
    let mut game = Archive::open(exe)?;
    let names: Vec<_> = game
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".lcm"))
        .map(|e| e.name.clone())
        .collect();
    let mut index = serde_json::Map::new();
    std::fs::create_dir_all("target/codex-reading/lcm-raw")?;
    for (i, name) in names.iter().enumerate() {
        let data = game.read(name)?;
        let path = format!("target/codex-reading/lcm-raw/{i}.bin");
        std::fs::write(&path, data)?;
        index.insert(name.clone(), serde_json::Value::String(path));
    }
    std::fs::write(
        "target/codex-reading/lcm-index.json",
        serde_json::to_vec(&index)?,
    )?;
    Ok(())
}
