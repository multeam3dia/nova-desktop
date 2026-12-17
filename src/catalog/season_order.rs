//! Reihenfolge der Staffel-Chips: nummerierte Staffeln zuerst in ihrer
//! Reihenfolge, dann benannte oder mehrteilige Staffeln, dann Specials und Filme.

use regex::Regex;
use std::cmp::Ordering;

use crate::core::models::Season;

fn number_label() -> Regex {
    Regex::new(r"(?i)^\s*(?:staffel|season)\s*(\d+)\s*$").unwrap()
}

fn special_word() -> Regex {
    Regex::new(r"(?i)(?:^|[^a-zäöü])(filme?|specials?|ova|ona|movies?)(?:[^a-zäöü]|$)").unwrap()
}

fn number(season: &Season, re: &Regex) -> Option<i32> {
    if let Some(n) = season.number.filter(|n| *n > 0) {
        return Some(n as i32);
    }
    re.captures(&season.label)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
}

fn is_special(season: &Season, re: &Regex) -> bool {
    season.number == Some(0)
        || re.is_match(&season.label)
        || re.is_match(season.url.rsplit('/').next().unwrap_or(""))
}

fn group(season: &Season, num_re: &Regex, special_re: &Regex) -> u8 {
    if is_special(season, special_re) {
        2
    } else if number(season, num_re).is_some() {
        0
    } else {
        1
    }
}

/// Vergleichsschlüssel, der deutsche Umlaute wie ihre Grundbuchstaben behandelt.
fn collate_key(label: &str) -> String {
    let mut out = String::new();
    for ch in label.to_lowercase().chars() {
        match ch {
            'ä' => out.push('a'),
            'ö' => out.push('o'),
            'ü' => out.push('u'),
            'ß' => out.push_str("ss"),
            c => out.push(c),
        }
    }
    out
}

pub fn sort(seasons: impl IntoIterator<Item = Season>) -> Vec<Season> {
    let num_re = number_label();
    let special_re = special_word();
    let mut list: Vec<Season> = seasons.into_iter().collect();
    list.sort_by(|a, b| {
        let group_a = group(a, &num_re, &special_re);
        let group_b = group(b, &num_re, &special_re);
        if group_a != group_b {
            return group_a.cmp(&group_b);
        }
        if group_a == 0 {
            let by_number = number(a, &num_re)
                .unwrap_or(0)
                .cmp(&number(b, &num_re).unwrap_or(0));
            if by_number != Ordering::Equal {
                return by_number;
            }
        }
        let by_label = collate_key(&a.label).cmp(&collate_key(&b.label));
        if by_label != Ordering::Equal {
            by_label
        } else {
            a.url.cmp(&b.url)
        }
    });
    list
}
