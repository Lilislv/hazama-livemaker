pub fn audit_cinema(c: &Cinema) -> serde_json::Value {
    use serde_json::json;
    let mut tracks = std::collections::BTreeSet::new();
    let mut flags = std::collections::BTreeSet::new();
    let mut missing = Vec::new();
    let mut ends = std::collections::HashMap::new();
    let mut prior = None;
    for clip in &c.clips {
        let a = &clip.from;
        let b = &clip.to;
        tracks.insert(clip.track);
        let mut mark = |k, yes| {
            if yes {
                flags.insert(k);
            }
        };
        mark("sameStart", prior == Some((clip.track, clip.start)));
        prior = Some((clip.track, clip.start));
        mark("zeroLength", clip.start == clip.end);
        if let Some(end) = ends.insert(clip.track, clip.end) {
            mark("overlap", end > clip.start);
            mark("gap", end < clip.start);
        }
        mark("move", a.x != b.x || a.y != b.y);
        mark("rotate", a.angle != 0.0 || b.angle != 0.0);
        mark("opacity", a.alpha != b.alpha);
        mark("scale", a.scale_x != b.scale_x || a.scale_y != b.scale_y);
        mark(
            "nonuniform",
            a.scale_x != a.scale_y || b.scale_x != b.scale_y,
        );
        mark(
            "negativeScale",
            a.scale_x.min(a.scale_y).min(b.scale_x).min(b.scale_y) < 0.0,
        );
        mark("text", matches!(clip.content, ClipContent::Text { .. }));
        mark(
            "rectangle",
            matches!(clip.content, ClipContent::Rectangle { .. }),
        );
        if matches!(clip.content, ClipContent::Missing) {
            missing.push((clip.track, clip.start, clip.end));
        }
    }
    let mut peak = 0;
    let mut held = 0;
    let mut empty = 0;
    let mut seq = c.clone();
    seq.looping = false;
    for i in 0..=c.duration {
        seq.set_frame(i);
        let mut n = 0;
        for s in seq.sprites() {
            assert!(
                [s.x, s.y, s.angle, s.scale.0, s.scale.1]
                    .iter()
                    .all(|v| v.is_finite())
            );
            if s.alpha > 0 {
                n += 1;
            }
        }
        if n == 0 {
            empty += 1;
        }
        if i == c.duration {
            held = n;
        }
        peak = peak.max(n);
    }
    let mut fired = 0;
    seq.set_frame(0);
    seq.tick(seq.millis(), |_, _, _| fired += 1);
    json!({"duration":c.duration,"width":c.size.0,"height":c.size.1,"clips":c.clips.len(),"tracks":tracks.len(),"flags":flags,
        "cue_count":c.cues.len(),"fired":fired,"peak":peak,"last_visible":held,"empty":empty,"missing":missing})
}
