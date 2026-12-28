//! Shared line wrapping for message rendering, cursors, and history.
#[derive(Clone, Debug)]
pub struct GlyphStyle {
    pub index: usize,
    pub color: i32,
    pub link: i32,
    pub style: i32,
}

pub fn line_height(size: f32, spacing: i32) -> f32 {
    (size + spacing as f32).max(1.0)
}

// LiveMaker reserves an extra pixel for emboldened or outlined glyph cells.
pub fn glyph_advance(advance: f32, expanded_cell: bool) -> f32 {
    advance + if expanded_cell { 1.0 } else { 0.0 }
}

/// Keep layout in logical pixels, independent of HD output. In the native
/// bold message control a 30px em has a 31px cell plus 3px of tracking.
fn control_advance(raw: f32, size: f32, style: i32, border: bool, ui_message: bool) -> f32 {
    let bold = style & 1 != 0;
    if ui_message && bold {
        glyph_advance(raw.round(), true) + (size * 0.1).round()
    } else {
        glyph_advance(raw, bold || border)
    }
}

pub fn message_line_height(size: f32, spacing: i32, bold: bool) -> f32 {
    line_height(size, spacing) + if bold { (size * 0.1).round() } else { 0.0 }
}

pub struct TextGlyph {
    pub index: usize,
    pub character: char,
    pub advance: f32,
}

/// Use the same logical advances for painting, the caret and scrollback.
/// Style indices refer to the unfiltered source, including carriage returns.
pub fn control_glyphs(
    text: &str,
    styles: &[GlyphStyle],
    default_style: i32,
    size: f32,
    border: bool,
    ui_message: bool,
    width: impl Fn(char) -> f32,
) -> Vec<TextGlyph> {
    let mut flags = vec![default_style; text.chars().count()];
    for style in styles.iter().rev() {
        if style.style >= 0
            && let Some(flag) = flags.get_mut(style.index)
        {
            *flag = style.style;
        }
    }
    text.chars()
        .zip(flags)
        .enumerate()
        .filter(|&(_, (ch, _))| ch != '\r')
        .map(|(index, (character, style))| TextGlyph {
            index,
            character,
            advance: control_advance(width(character), size, style, border, ui_message),
        })
        .collect()
}

pub struct TextLine {
    pub range: std::ops::Range<usize>,
    pub width: f32,
}

pub fn wrap_lines(glyphs: &[TextGlyph], limit: f32) -> Vec<TextLine> {
    let mut lines = Vec::new();
    let mut start = 0;
    for paragraph in glyphs.split(|glyph| glyph.character == '\n') {
        let mut rest = paragraph;
        loop {
            let mut width = 0.0;
            let mut end = 0;
            let mut opportunity = None;
            for (index, glyph) in rest.iter().enumerate() {
                if index != 0 {
                    if line_break_allowed(rest[index - 1].character, glyph.character) {
                        opportunity = Some((index, width));
                    }
                    if width + glyph.advance > limit {
                        (end, width) = opportunity.unwrap_or((index, width));
                        break;
                    }
                }
                width += glyph.advance;
                end = index + 1;
            }
            lines.push(TextLine {
                range: start..start + end,
                width,
            });
            if end == rest.len() {
                start += end + 1;
                break;
            }
            rest = &rest[end..];
            start += end;
            while rest.first().is_some_and(|glyph| glyph.character == ' ') {
                rest = &rest[1..];
                start += 1;
            }
        }
    }
    lines
}

fn line_break_allowed(left: char, right: char) -> bool {
    let japanese = |ch| matches!(ch, '\u{2e80}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}');
    // The native control may split a pair of ellipses across two rows.
    (left == '…' && right == '…')
        || left.is_whitespace()
        || (japanese(left) || japanese(right))
            && !"（([{「『【〈《".contains(left)
            && !"、。，．！？）」』】〉》)]}…".contains(right)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_message_can_split_ellipses_at_the_margin() {
        let glyphs = control_glyphs("日月……星", &[], 1, 30.0, true, true, |_| 30.0);
        let lines = wrap_lines(&glyphs, 102.0);
        assert_eq!(lines[0].range, 0..3);
        assert_eq!(lines[1].range, 3..5);
        assert_eq!(lines[1].width, 68.0);
        assert_eq!(message_line_height(30.0, 4, true), 37.0);
    }
}
