//! A copied text in another shape, for pasting.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Without what pages and messengers hide between the letters.
    Plain,
    Upper,
    Lower,
    Line,
    List,
}
impl Form {
    pub const ALL: [Form; 5] = [Form::Plain, Form::Upper, Form::Lower, Form::Line, Form::List];
    pub fn of(self, t: &str) -> String {
        match self {
            Form::Plain => {
                let t: String =
                    t.chars().filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{ad}')).map(|c| if matches!(c, '\u{a0}' | '\u{202f}') { ' ' } else { c }).collect();
                t.lines().map(str::trim_end).collect::<Vec<_>>().join("\r\n").trim().to_string()
            }
            Form::Upper => t.to_uppercase(),
            Form::Lower => t.to_lowercase(),
            Form::Line => t.split_whitespace().collect::<Vec<_>>().join(" "),
            Form::List => {
                let bare = |l: &str| l.trim().trim_start_matches(['•', '-', '*', '–', '—']).trim_start().to_string();
                t.lines().map(bare).filter(|l| !l.is_empty()).map(|l| format!("• {l}")).collect::<Vec<_>>().join("\r\n")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shapes() {
        let t = "\u{feff}Молоко\u{a0}1 л  \n\n - хлеб\n";
        assert_eq!(Form::Plain.of(t), "Молоко 1 л\r\n\r\n - хлеб");
        assert_eq!(Form::Line.of("a\r\n  b\tc "), "a b c");
        assert_eq!(Form::List.of(t.trim_start_matches('\u{feff}')), "• Молоко\u{a0}1 л\r\n• хлеб");
        assert_eq!((Form::Upper.of("ёж"), Form::Lower.of("ЁЖ")), ("ЁЖ".into(), "ёж".into()));
    }
}
