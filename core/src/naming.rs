//! Copy folder names from a user template, e.g. "{日期}_{项目}_{卡名}" -> "2026-11-23_PuraX_A003C9X2".
//!
//! Fields (Chinese or English names): 日期/date 2026-11-23, 短日期/shortdate 261123, 时间/time 0107,
//! 项目/project, 卡名/card, 卷号/reel (A003 from A003C9X2), 机型/camera (FX5).
//! An empty field disappears together with the separator next to it, so "{日期}_{项目}_{卡名}"
//! without a project gives "2026-11-23_A003C9X2". Keep ui/app.js `renderName` in step with this file.

use chrono::{DateTime, Local};

pub const DEFAULT_TEMPLATE: &str = "{日期}_{项目}_{卡名}";

/// Characters that may separate fields; dropped next to an empty field and at both ends.
const SEPARATORS: &[char] = &['_', '-', ' ', '.'];
/// Longest name kept, in bytes (file names stop at 255; reports add a suffix to it).
const MAX_BYTES: usize = 160;

pub struct Fields<'a> {
    pub project: &'a str,
    pub card_label: &'a str,
    pub camera: &'a str,
    pub at: DateTime<Local>,
}

/// Field values: letters, digits, '-' and '_' kept, anything else becomes '_'.
pub fn clean_value(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

/// Text typed between fields: only what a file name cannot hold is replaced.
fn clean_literal(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect()
}

/// Camera letter and reel number at the start of a card name: "A003C9X2" -> "A003".
pub fn reel(label: &str) -> String {
    let b = label.as_bytes();
    if b.len() >= 4 && b[0].is_ascii_alphabetic() && b[1..4].iter().all(u8::is_ascii_digit) {
        label[..4].to_ascii_uppercase()
    } else {
        String::new()
    }
}

fn field(name: &str, f: &Fields) -> Option<String> {
    Some(match name.trim() {
        "日期" | "date" => f.at.format("%Y-%m-%d").to_string(),
        "短日期" | "shortdate" => f.at.format("%y%m%d").to_string(),
        "时间" | "time" => f.at.format("%H%M").to_string(),
        "项目" | "project" => clean_value(f.project),
        "卡名" | "card" => clean_value(f.card_label),
        "卷号" | "reel" => reel(&clean_value(f.card_label)),
        "机型" | "camera" => clean_value(f.camera),
        _ => return None,
    })
}

enum Piece {
    Text(String),
    Field(String),
}

fn is_separator(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| SEPARATORS.contains(&c))
}

pub fn render(template: &str, f: &Fields) -> String {
    let template = if template.trim().is_empty() { DEFAULT_TEMPLATE } else { template };
    // split into text and fields; an unknown {name} stays as typed
    let mut pieces: Vec<Piece> = vec![];
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else { break };
        if open > 0 {
            pieces.push(Piece::Text(rest[..open].to_string()));
        }
        let name = &rest[open + 1..open + len];
        pieces.push(match field(name, f) {
            Some(v) => Piece::Field(v),
            None => Piece::Text(rest[open..=open + len].to_string()),
        });
        rest = &rest[open + len + 1..];
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest.to_string()));
    }

    // an empty field takes the separator after it with it (or the one before, at the end)
    let mut keep = vec![true; pieces.len()];
    for i in 0..pieces.len() {
        if !matches!(&pieces[i], Piece::Field(v) if v.is_empty()) {
            continue;
        }
        keep[i] = false;
        let sep_at = |j: usize| keep[j] && matches!(&pieces[j], Piece::Text(t) if is_separator(t));
        if i + 1 < pieces.len() && sep_at(i + 1) {
            keep[i + 1] = false;
        } else if i > 0 && sep_at(i - 1) {
            keep[i - 1] = false;
        }
    }
    let joined: String = pieces
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(p, _)| match p {
            Piece::Text(t) => clean_literal(t),
            Piece::Field(v) => v.clone(),
        })
        .collect();
    let mut name = joined.trim_matches(|c: char| SEPARATORS.contains(&c) || c.is_whitespace()).to_string();
    if name.len() > MAX_BYTES {
        let mut end = MAX_BYTES;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        name = name.trim_end_matches(|c: char| SEPARATORS.contains(&c)).to_string();
    }
    if name.is_empty() {
        name = clean_value(f.card_label);
    }
    if name.is_empty() {
        name = "kaola".into();
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn fields<'a>(project: &'a str, label: &'a str, camera: &'a str) -> Fields<'a> {
        Fields { project, card_label: label, camera, at: Local.with_ymd_and_hms(2026, 11, 23, 1, 7, 9).unwrap() }
    }

    #[test]
    fn templates() {
        let f = fields("华为 Pura X", "A003C9X2", "FX5");
        let none = fields("", "A003C9X2", "FX5");
        let cases: &[(&str, &Fields, &str)] = &[
            (DEFAULT_TEMPLATE, &f, "2026-11-23_华为_Pura_X_A003C9X2"),
            (DEFAULT_TEMPLATE, &none, "2026-11-23_A003C9X2"),
            ("", &none, "2026-11-23_A003C9X2"),
            ("{短日期}_{机型}_{卷号}", &f, "261123_FX5_A003"),
            ("{date}-{time}-{card}", &f, "2026-11-23-0107-A003C9X2"),
            ("Day01_{卡名}", &f, "Day01_A003C9X2"),
            // empty fields at the start, in the middle (twice in a row) and at the end
            ("{项目}_{卡名}", &none, "A003C9X2"),
            ("{日期}_{项目}_{项目}_{卡名}", &none, "2026-11-23_A003C9X2"),
            ("{卡名}_{项目}", &none, "A003C9X2"),
            ("{日期} {项目}", &none, "2026-11-23"),
            // unknown field kept as typed; characters a file name cannot hold replaced
            ("{日期}_{镜头}", &f, "2026-11-23_{镜头}"),
            ("A/B:{卡名}", &f, "A_B_A003C9X2"),
            // nothing usable left: the card name
            ("{项目}", &none, "A003C9X2"),
            ("..", &none, "A003C9X2"),
        ];
        for (tpl, f, want) in cases {
            assert_eq!(render(tpl, f), *want, "template {tpl:?}");
        }
        // reel only when the card name starts like a Sony reel
        assert_eq!(render("{卷号}_{日期}", &fields("", "Untitled", "")), "2026-11-23");
        assert_eq!(reel("a001c2ul"), "A001");
        // very long names are cut on a character boundary
        let long = "长".repeat(100);
        let n = render(&long, &none);
        assert!(n.len() <= MAX_BYTES && n.chars().all(|c| c == '长'));
    }
}
