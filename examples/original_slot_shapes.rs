//! Offline extraction for save-format investigation; never prints saved dialogue.
use hazama_livemaker::archive::Archive;
use std::{error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let mut archive = Archive::open("D:/ns2/orig-copy/save-at-copy.dat")?;
    let folder = "target/codex-reading/original-slots";
    fs::create_dir_all(folder)?;
    for slot in [1, 2, 3, 4, 50, 150] {
        let bytes = archive.read(&format!("GAMESAVEDATA{slot}"))?;
        fs::write(format!("{folder}/slot{slot}.bin"), &bytes)?;
        println!(
            "slot={slot} bytes={} header={:02x?}",
            bytes.len(),
            &bytes[..64.min(bytes.len())]
        );
    }
    Ok(())
}
