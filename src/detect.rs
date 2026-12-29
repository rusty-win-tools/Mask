//! Local heuristics, not a guarantee of anonymity. Keep only kind and geometry.
use crate::{
    ocr::{self, PixelRect, Word},
    redact::{Kind, Mark},
};
use regex::Regex;
use std::{net::Ipv4Addr, ops::Range, sync::LazyLock};

struct Rules {
    email: Regex,
    tax: Regex,
    iban: Regex,
    labelled: Regex,
    ip: Regex,
    numeric: Regex,
    date: Regex,
}

static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let re = |pattern| Regex::new(pattern).expect("built-in detector");
    Rules {
        email: re(
            r"(?i)[\pL\pN_+%'-]+(?: *\. *[\pL\pN_+%'-]+)* *@ *[\pL\pN-]+(?: *\. *[\pL\pN-]+)* *\. *[\pL]{2,63}\b",
        ),
        tax: re(r"\b(?:[0-9]{3}(?: *- *| +)[0-9]{2}(?: *- *| +)[0-9]{4}|[0-9]{2} *- *[0-9]{7})\b"),
        iban: re(r"\b[A-Z]{2}[0-9]{2}(?:[ -]?[A-Z0-9]{4}){3,7}(?:[ -]?[A-Z0-9]{1,3})?\b"),
        labelled: re(
            r"(?i)\b(?:account|acct|routing|national|tax|vat|passport|employee|patient|customer|client|policy|member|licen[cs]e|id|ssn|ein|reference|order|claim|invoice)\b(?: +(?:number|num|no\.?|id))?[ :#=-]+(?<value>[A-Z0-9][A-Z0-9_-]{3,39})\b",
        ),
        ip: re(r"\b(?:[0-9]{1,3} *\. *){3}[0-9]{1,3}\b"),
        numeric: re(r"(?:\+ *)?\(?[0-9](?:[. ()-]{0,4}[0-9]){6,}"),
        date: re(
            r"^(?:[0-9]{4}[.-][0-9]{1,2}[.-][0-9]{1,2}|[0-9]{1,2}[.-][0-9]{1,2}[.-][0-9]{4})$",
        ),
    }
});

fn valid_card(digits: &[u8]) -> bool {
    if !(13..=19).contains(&digits.len()) || digits.iter().all(|&d| d == digits[0]) {
        return false;
    }
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| {
            let n = u32::from(d - b'0');
            if i % 2 == 0 {
                n
            } else if n >= 5 {
                n * 2 - 9
            } else {
                n * 2
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

fn numeric_kind(value: &str) -> Option<Kind> {
    if RULES.date.is_match(value) || value.matches('.').count() >= 3 {
        return None;
    }
    let digits: Vec<_> = value.bytes().filter(u8::is_ascii_digit).collect();
    let phone_hint = value.contains(['+', '(', ')']);
    if !phone_hint && valid_card(&digits) {
        return Some(Kind::Card);
    }
    match digits.len() {
        7..=9 if digits.len() < value.len() => Some(Kind::Phone),
        10..=12 => Some(Kind::Phone),
        13..=15 if phone_hint => Some(Kind::Phone),
        9 | 13.. => Some(Kind::Number),
        _ => None,
    }
}

struct Hit {
    range: Range<usize>,
    kind: Kind,
}

fn scan(text: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut add = |m: regex::Match<'_>, kind| {
        hits.push(Hit {
            range: m.range(),
            kind,
        })
    };
    for m in RULES.email.find_iter(text) {
        add(m, Kind::Email);
    }
    for m in RULES.tax.find_iter(text) {
        add(m, Kind::TaxId);
    }
    for m in RULES.iban.find_iter(text) {
        add(m, Kind::Account);
    }
    for m in RULES.ip.find_iter(text) {
        if m.as_str().replace(' ', "").parse::<Ipv4Addr>().is_ok() {
            add(m, Kind::Address);
        }
    }
    for capture in RULES.labelled.captures_iter(text) {
        if let Some(value) = capture.name("value")
            && value.as_str().bytes().any(|b| b.is_ascii_digit())
        {
            add(value, Kind::Identifier);
        }
    }
    for m in RULES.numeric.find_iter(text) {
        if let Some(kind) = numeric_kind(m.as_str()) {
            add(m, kind);
        }
    }
    hits
}

fn normalize(c: char) -> char {
    match c {
        '–' | '—' | '−' | '‑' => '-',
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{a0}' | '\u{202f}' => ' ',
        _ => c,
    }
}

fn union(a: PixelRect, b: PixelRect) -> PixelRect {
    PixelRect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn padded(r: PixelRect, size: (u32, u32)) -> PixelRect {
    let pad = (r.height() / 6).clamp(2, 10);
    PixelRect {
        left: r.left.saturating_sub(pad),
        top: r.top.saturating_sub(pad),
        right: (r.right + pad).min(size.0),
        bottom: (r.bottom + pad).min(size.1),
    }
}

pub fn find(words: &[Word], size: (u32, u32)) -> Vec<Mark> {
    let mut marks = Vec::new();
    for row in ocr::rows(words) {
        let mut text = String::new();
        let mut spans = Vec::new();
        for (i, word) in row.iter().enumerate() {
            if i != 0 {
                let prev = row[i - 1].rect;
                let gap = word.rect.left.saturating_sub(prev.right);
                // Do not join unrelated values across wide gutters.
                text.push(if gap > prev.height().max(word.rect.height()) * 4 {
                    '\t'
                } else {
                    ' '
                });
            }
            let start = text.len();
            text.extend(word.text.chars().map(normalize));
            spans.push(start..text.len());
        }
        let mut matches: Vec<(Range<usize>, Kind)> = Vec::new();
        for hit in scan(&text) {
            let start = spans.partition_point(|span| span.end <= hit.range.start);
            let end = spans.partition_point(|span| span.start < hit.range.end);
            if start < end {
                matches.push((start..end, hit.kind));
            }
        }
        matches.sort_by_key(|(range, _)| range.start);
        let mut merged: Vec<(Range<usize>, Kind)> = Vec::new();
        for (range, kind) in matches {
            if let Some((prev, label)) = merged.last_mut()
                && range.start < prev.end
            {
                prev.end = prev.end.max(range.end);
                if kind == Kind::Card {
                    *label = kind;
                }
            } else {
                merged.push((range, kind));
            }
        }
        for (range, kind) in merged {
            let area = row[range].iter().map(|w| w.rect).reduce(union).unwrap();
            marks.push(Mark::new(kind, padded(area, size)));
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, y: u32) -> Vec<Word> {
        let mut x = 0;
        text.split_whitespace()
            .map(|s| {
                let left = x;
                x += s.chars().count() as u32 * 8 + 4;
                Word {
                    text: s.to_owned(),
                    rect: PixelRect {
                        left,
                        top: y,
                        right: x - 4,
                        bottom: y + 16,
                    },
                }
            })
            .collect()
    }

    #[test]
    fn locates_multibyte_and_split_email_by_complete_word_boxes() {
        let words = line("Équipe zoë . lee ＠ example . org Office", 1);
        let marks = find(&words, (500, 18));
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].kind, Kind::Email);
        assert_eq!(
            marks[0].rect,
            PixelRect {
                left: words[1].rect.left - 2,
                top: 0,
                right: words[7].rect.right + 2,
                bottom: 18,
            }
        );
    }

    #[test]
    fn handles_punctuation_split_phone_card_ids_and_ip_but_skips_dates() {
        let cases = [
            ("Tel: +1 (415) 555 – 0123", Kind::Phone),
            ("+44 20 7946 0958", Kind::Phone),
            ("4111 1111 1111 1111", Kind::Card),
            ("4111 1111 1111 1112", Kind::Number),
            ("123-45-6789", Kind::TaxId),
            ("Passport: AZ1234567", Kind::Identifier),
            ("Employee ID: X-01234", Kind::Identifier),
            ("GB82 WEST 1234 5698 7654 32", Kind::Account),
            ("192.0.2.101", Kind::Address),
        ];
        for (value, kind) in cases {
            let marks = find(&line(value, 0), (500, 50));
            assert_eq!(marks.len(), 1, "{value}");
            assert_eq!(marks[0].kind, kind, "{value}");
        }
        assert!(find(&line("Date 2025-07-09 build 12.34", 4), (500, 50)).is_empty());
    }

    #[test]
    fn distinguishes_multiple_values_and_skips_unrelated_columns_and_rows() {
        let mut words = line("a@example.org and 555-0199", 4);
        words.extend(line("1234", 50));
        let mut value = line("5678", 50).remove(0);
        value.rect.left += 250;
        value.rect.right += 250;
        words.push(value);
        words.reverse();
        let marks = find(&words, (500, 100));
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].kind, Kind::Email);
        assert_eq!(marks[1].kind, Kind::Phone);
        assert!(marks[0].rect.right < marks[1].rect.left);
    }
}
