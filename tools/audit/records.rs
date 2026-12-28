//! Diagnostic header survey for the 0.6.16 fixtures. No images, paths or dialogue exported.
use hazama_livemaker::archive::Archive;
use std::io::{BufWriter, Write};

fn num(b: &[u8], i: usize) -> i32 {
    i32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn skip_string(b: &mut &[u8]) {
    let len = usize::try_from(num(b, 0)).unwrap();
    *b = &b[4 + len..];
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ar = Archive::open(std::env::var_os("HAZAMA_EXE").unwrap())?;
    let mut out = BufWriter::new(std::fs::File::create("timeline-fields.tsv")?);
    writeln!(
        out,
        "asset\tversion\tloop_from\tindex\tkind\tprev\tduration\torder\tstart\tperiod\tpriority\tflags\tcurves\tblur\tangle108\tspan0\tdelay0\tspan1\tdelay1"
    )?;
    let names: Vec<_> = ar.entries().iter().map(|e| e.name.to_owned()).collect();
    for (i, p) in names.iter().enumerate() {
        if !matches!(
            p.rsplit('.').next().unwrap().to_ascii_lowercase().as_str(),
            "lcm" | "lmt"
        ) {
            continue;
        }
        let raw = ar.read(p)?;
        let v = std::str::from_utf8(&raw[10..13])?.parse::<u32>()?;
        let mut b = &raw[42..];
        for j in 0..num(&raw, 38) {
            let (h, rest) = b.split_at(28);
            b = rest;
            if v == 113 {
                skip_string(&mut b)
            }
            let k = h[0];
            let size = match (k, v) {
                (0, 108) => 111,
                (0 | 1, _) => 135,
                (2, 108) => 100,
                (2, _) => 116,
                (4, _) => 0,
                _ => panic!("unrecognized record"),
            };
            let body = &b[..size];
            b = &b[size..];
            let mut curves = false;
            let mut blur = false;
            let mut angle = false;
            let mut trails = [0; 4];
            match k {
                0 | 1 => {
                    let alpha = if v == 108 { 51 } else { 59 };
                    curves = [
                        24,
                        25,
                        alpha - 1,
                        alpha + 8,
                        alpha + 41,
                        alpha + 42,
                        alpha + 59,
                    ]
                    .iter()
                    .any(|&x| body[x] != 0);
                    blur = v >= 109 && (119..135).step_by(4).any(|x| num(body, x) != 0);
                    if blur {
                        trails = [119, 123, 127, 131].map(|x| num(body, x));
                    }
                    angle = v == 108 && (num(body, 26) != 0 || num(body, 30) != 0);
                    skip_string(&mut b);
                    if k == 1 {
                        b = &b[1..];
                        skip_string(&mut b);
                        b = &b[14..];
                    }
                }
                4 => {
                    skip_string(&mut b);
                    b = &b[18..];
                }
                _ => {}
            }
            writeln!(
                out,
                "R{i:04}\t{v}\t{}\t{j}\t{k}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                num(&raw, 34),
                num(h, 1),
                num(h, 5),
                num(h, 9),
                num(h, 13),
                num(h, 17),
                num(h, 21),
                u32::from_le_bytes([h[25], h[26], h[27], 0]),
                curves as u8,
                blur as u8,
                angle as u8,
                trails[0],
                trails[1],
                trails[2],
                trails[3]
            )?;
        }
        assert!(b.is_empty(), "trailing bytes in R{i:04}");
    }
    out.flush()?;
    Ok(())
}
