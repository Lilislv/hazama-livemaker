use hazama_livemaker::{
    archive::Archive,
    cinema::{Cinema, audit_cinema},
    gal,
};
use serde_json::json;
use std::io::{BufWriter, Write};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ar = Archive::open(std::env::var_os("HAZAMA_EXE").unwrap())?;
    let all: Vec<_> = ar.entries().iter().map(|e| e.name.to_owned()).collect();
    let mut out = BufWriter::new(std::fs::File::create("resources.jsonl")?);
    for (id, p) in all.iter().enumerate() {
        let ext = p.rsplit('.').next().unwrap().to_ascii_lowercase();
        let mut row = json!({"id":id,"name":p,"ext":ext});
        let raw = ar.read(p)?;
        row["bytes"] = json!(raw.len());
        if ext == "gal" {
            match gal::decode(&raw) {
                Ok(img) => {
                    let (n, l) = gal::audit_gal(&raw)?;
                    row["meta"] = json!({"frames":n,"layers":l,"width":img.width,"height":img.height,"opaque":img.opaque});
                }
                Err(e) => row["error"] = json!(e.to_string()),
            }
        }
        if matches!(ext.as_str(), "lcm" | "lmt") {
            let mut deps = Vec::new();
            let mut aliases = 0;
            let r = Cinema::parse(&raw, p, false, |path| {
                deps.push(path.to_string());
                let file = ar.read(path).or_else(|e| {
                    let Some((dir, name)) = path.rsplit_once('/') else {
                        return Err(e);
                    };
                    let out = ar.read(&format!("{dir}/_{name}"))?;
                    aliases += 1;
                    Ok(out)
                })?;
                gal::decode(&file)
            });
            row["deps"] = json!(deps);
            row["aliases"] = json!(aliases);
            row["version"] = json!(String::from_utf8_lossy(&raw[..13]));
            match r {
                Ok(c) => row["meta"] = audit_cinema(&c),
                Err(e) => row["error"] = json!(e.to_string()),
            }
        }
        writeln!(out, "{row}")?;
    }
    out.flush()?;
    println!("Read {} entries", all.len());
    Ok(())
}
