//! What in the text of a picture is nobody's business: mail addresses, phone and card numbers, keys.
use crate::reading::Line;
use crate::{rect, Rect};

/// From this many digits on, a number is one of a phone, a card, an account or a person.
const LONG: usize = 10;

fn digits(w: &str) -> usize {
    w.chars().filter(char::is_ascii_digit).count()
}
/// `27.12.2026`, `2026-12-27`: several in a row have as many digits as a card.
fn date(w: &str) -> bool {
    let parts: Vec<&str> = w.trim_matches([',', '.', ';', '(', ')']).split(['.', '/', '-']).collect();
    parts.len() == 3 && parts.iter().all(|p| matches!(p.len(), 1 | 2 | 4) && digits(p) == p.len()) && parts.iter().any(|p| p.len() == 4)
}
fn numeric(w: &str) -> bool {
    digits(w) + w.chars().filter(|c| "+-–().,№#*".contains(*c)).count() == w.chars().count() && !date(w)
}
fn mail(w: &str) -> bool {
    w.contains('@')
}
fn key(w: &str) -> bool {
    let w = w.trim_matches(['"', '\'', ',', ';', '`', '(', ')']);
    // `TOKEN=abc`: what counts comes last.
    let w = w.rsplit(['=', ':']).find(|p| !p.is_empty()).unwrap_or(w);
    let plain = w.chars().all(|c| c.is_ascii_alphanumeric() || "_-.+".contains(c));
    let known = ["sk-", "ghp_", "gho_", "github_pat_", "AKIA", "AIza", "xox", "eyJ"].iter().any(|p| w.starts_with(p));
    let mixed = digits(w) >= 3 && w.chars().any(|c| c.is_ascii_alphabetic());
    plain && (known && w.len() >= 12 || mixed && w.len() >= 20)
}

/// The places to cover.
pub fn places(lines: &[Line]) -> Vec<Rect> {
    let mut out = vec![];
    for l in lines {
        let words: Vec<&str> = l.text.split(' ').collect();
        let mut hide = vec![false; words.len()];
        for (i, w) in words.iter().enumerate() {
            hide[i] |= key(w);
            if mail(w) {
                hide[i] = true;
                // The reader sometimes sees a gap next to the sign.
                if w.starts_with('@') && i > 0 {
                    hide[i - 1] = true;
                }
                if w.ends_with('@') && i + 1 < words.len() {
                    hide[i + 1] = true;
                }
            }
        }
        let mut from = 0;
        while from < words.len() {
            let n = words[from..].iter().take_while(|w| numeric(w)).count();
            if words[from..from + n].iter().map(|w| digits(w)).sum::<usize>() >= LONG {
                hide[from..from + n].fill(true);
            }
            from += n.max(1);
        }
        for (r, _) in l.words.iter().zip(&hide).filter(|h| *h.1) {
            // As high as the line, or the tops of letters would look out.
            out.push(rect(r.x, l.r.y, r.w, l.r.h).inset(-3.0, -2.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hidden(t: &str) -> String {
        let words: Vec<&str> = t.split(' ').collect();
        let line = Line { text: t.into(), r: rect(0.0, 0.0, words.len() as f32 * 10.0, 10.0), words: (0..words.len()).map(|i| rect(i as f32 * 10.0, 0.0, 8.0, 10.0)).collect() };
        places(&[line]).iter().map(|r| words[((r.x + 3.0) / 10.0) as usize]).collect::<Vec<_>>().join(" ")
    }
    #[test]
    fn finds_what_is_private() {
        assert_eq!(hidden("Почта ola@example.com ответ"), "ola@example.com");
        assert_eq!(hidden("ola @example.com x"), "ola @example.com");
        assert_eq!(hidden("Тел. +7 (700) 123-45-67 звоните"), "+7 (700) 123-45-67");
        assert_eq!(hidden("Карта 4400 1234 5678 9010 до 12/29"), "4400 1234 5678 9010");
        assert_eq!(hidden("ИИН 010203500123"), "010203500123");
        assert_eq!(hidden("KEY=sk-abc123def456 ok"), "KEY=sk-abc123def456");
        assert_eq!(hidden("token a1b2c3d4e5f6a7b8c9d0e1f2"), "a1b2c3d4e5f6a7b8c9d0e1f2");
    }
    #[test]
    fn leaves_the_rest() {
        for t in ["27.12.2026 28.12.2026 2026-12-27", "Итого 15 000 ₸", "Windows 11 Pro 10.0.26300", "internationalization-of-everything", "https://example.com/a/b"] {
            assert_eq!(hidden(t), "", "{t}");
        }
    }
}
