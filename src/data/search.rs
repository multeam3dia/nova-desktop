//! Suche über alle drei Kataloge auf einmal.

use std::collections::HashSet;
use std::thread;

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::catalog::sources;
use crate::core::errors::AppResult;
use crate::core::models::{Card, Kind};
use crate::core::net::Net;

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::MOVIE => "MOVIE",
        Kind::SERIES => "SERIES",
        Kind::ANIME => "ANIME",
    }
}

/// Kleinschreibung, Umlaute ausgeschrieben, Akzente entfernt: "Pokémon" -> "pokemon".
fn fold(text: &str) -> String {
    let lower = text
        .to_lowercase()
        .replace('ä', "ae")
        .replace('ö', "oe")
        .replace('ü', "ue")
        .replace('ß', "ss");
    lower
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect()
}

/// Teilt einen Titel in Wörter. "&" und "+" zählen als "und", das englische
/// "and" zählt auch als "und", Umlaute werden zu ae/oe/ue und Akzente fallen weg.
fn words(title: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut Vec<String>| {
        if !token.is_empty() {
            let word = if token == "and" { "und" } else { token.as_str() };
            out.push(word.to_string());
            token.clear();
        }
    };
    for ch in fold(title).chars() {
        if ch.is_alphanumeric() {
            token.push(ch);
        } else if ch == '&' || ch == '+' {
            flush(&mut token, &mut out);
            out.push("und".to_string());
        } else {
            flush(&mut token, &mut out);
        }
    }
    flush(&mut token, &mut out);
    out
}

/// Kleinbuchstaben und Ziffern nur: "One Piece" und "one-piece!" ergeben denselben Schlüssel.
pub fn title_key(title: &str) -> String {
    words(title).join("")
}

fn replace_connector(base: &str, replacement: &str) -> String {
    let chars: Vec<char> = base.chars().collect();
    let is_word = |c: char| c.is_alphabetic();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        let prev_is_letter = i > 0 && is_word(chars[i - 1]);
        let mut matched: Option<usize> = None;
        if !prev_is_letter {
            for candidate in ["und", "and"] {
                let len = candidate.chars().count();
                if i + len <= chars.len() {
                    let piece: String = chars[i..i + len].iter().collect();
                    if piece.to_lowercase() == candidate {
                        let next_is_letter = i + len < chars.len() && is_word(chars[i + len]);
                        if !next_is_letter {
                            matched = Some(len);
                            break;
                        }
                    }
                }
            }
        }
        if let Some(len) = matched {
            out.push_str(replacement);
            i += len;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Texte, die an eine Katalogsuche gehen. Der getippte Text kommt immer zuerst.
/// Nutzt er "und", "and" oder "&", werden die anderen üblichen Schreibweisen
/// ergänzt, damit "Dick und Doof" auch "Dick & Doof" findet und umgekehrt.
pub fn queries(query: &str) -> Vec<String> {
    let base = collapse_spaces(query);
    if base.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let push = |out: &mut Vec<String>, seen: &mut HashSet<String>, text: &str| {
        if seen.insert(text.to_string()) {
            out.push(text.to_string());
        }
    };
    push(&mut out, &mut seen, &base);
    // Ein einzelnes "und", "and" oder "&" hat kein anderes Wort zum Suchen.
    if !words(&base).iter().any(|w| w != "und") {
        return out;
    }
    let mut add = |text: String| {
        let clean = collapse_spaces(&text).trim().to_string();
        if !clean.is_empty() && clean.chars().any(|c| c.is_alphanumeric()) {
            push(&mut out, &mut seen, &clean);
        }
    };
    if base.contains('&') || base.contains('+') {
        let plain = base.replace('+', "&");
        let re = regex::Regex::new(r"\s*[&+]\s*").unwrap();
        add(re.replace_all(&plain, " und ").to_string());
        add(re.replace_all(&plain, " and ").to_string());
    } else {
        add(replace_connector(&base, "&"));
        add(replace_connector(&base, "und"));
        add(replace_connector(&base, "and"));
    }
    out
}

/// Verbindet die Listen in der gegebenen Reihenfolge. Der gleiche Link bleibt
/// einmal. Der gleiche Titel bleibt einmal je Kategorie. Ein Film und ein
/// filmartiger Titel einer anderen Kategorie sind verschiedene Werke, also
/// bleibt der Film. Zwischen Anime und Serie gewinnt der Anime.
pub fn merge(lists: &[Vec<Card>]) -> Vec<Card> {
    let mut anime_titles: HashSet<String> = HashSet::new();
    for list in lists {
        for card in list {
            if card.kind != Kind::ANIME {
                continue;
            }
            let key = title_key(&card.title);
            if !key.is_empty() {
                anime_titles.insert(key);
            }
        }
    }
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut seen_titles: HashSet<String> = HashSet::new();
    let mut out: Vec<Card> = Vec::new();
    for list in lists {
        for card in list {
            if card.url.trim().is_empty() {
                continue;
            }
            if !seen_urls.insert(card.url.clone()) {
                continue;
            }
            let key = title_key(&card.title);
            if !key.is_empty() {
                if card.kind == Kind::SERIES && anime_titles.contains(&key) {
                    continue;
                }
                if !seen_titles.insert(format!("{}|{}", kind_name(card.kind), key)) {
                    continue;
                }
            }
            out.push(card.clone());
        }
    }
    out
}

/// Setzt die nächsten Titeltreffer nach vorn: exakter Titel, dann Titel, die
/// mit der Suche beginnen, dann ein ganzes Wort, dann jeder andere Treffer.
/// Titel, die die Suche nicht enthalten, fallen weg, wenn mindestens ein Titel
/// passt. Passt keiner, bleibt die Liste wie sie ist.
pub fn relevance(cards: Vec<Card>, query: &str) -> Vec<Card> {
    let needle = title_key(query);
    if needle.is_empty() {
        return cards;
    }
    let wanted = words(query);
    let rank = |card: &Card| -> u8 {
        let key = title_key(&card.title);
        let title_words = words(&card.title);
        if key == needle {
            0
        } else if key.starts_with(&needle) {
            1
        } else if title_words.iter().any(|w| *w == needle) {
            2
        } else if key.contains(&needle) {
            3
        } else if in_order(&title_words, &wanted) {
            4
        } else {
            5
        }
    };
    let mut ranked = cards.clone();
    // Rusts sort_by_key ist stabil wie Kotlins sortedBy.
    ranked.sort_by_key(|card| rank(card));
    let matching: Vec<Card> = ranked.iter().filter(|c| rank(c) < 5).cloned().collect();
    if !matching.is_empty() {
        matching
    } else {
        cards
    }
}

/// Die gleichen Schreibregeln wie bei der Suche: "Dick & Doof" und "Dick und Doof" passen.
pub fn matches(title: &str, query: &str) -> bool {
    let needle = title_key(query);
    if needle.is_empty() {
        return true;
    }
    title_key(title).contains(&needle)
}

/// True, wenn jedes gesuchte Wort im Titel in derselben Reihenfolge vorkommt.
fn in_order(title: &[String], wanted: &[String]) -> bool {
    if wanted.is_empty() {
        return false;
    }
    let mut at = 0usize;
    for word in title {
        if at < wanted.len() && *word == wanted[at] {
            at += 1;
        }
    }
    at == wanted.len()
}

fn search_kind(net: &Net, kind: Kind, variants: &[String]) -> AppResult<Vec<Card>> {
    let net = net.clone();
    let source = sources::of(kind);
    let results: Vec<AppResult<Vec<Card>>> = thread::scope(|scope| {
        let handles: Vec<_> = variants
            .iter()
            .map(|variant| {
                let net = net.clone();
                scope.spawn(move || source.search(&net, variant))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err(crate::core::AppError::msg("Suche fehlgeschlagen"))))
            .collect()
    });
    if results.iter().all(|r| r.is_err()) {
        let first = results
            .into_iter()
            .find_map(|r| r.err())
            .unwrap_or_else(|| crate::core::AppError::msg("Suche fehlgeschlagen"));
        return Err(first);
    }
    let flat: Vec<Card> = results.into_iter().filter_map(|r| r.ok()).flatten().collect();
    Ok(merge(&[flat]))
}

/// Sucht eine Kategorie mit allen Schreibvarianten und verbindet die Treffer.
pub fn one(net: &Net, kind: Kind, query: &str) -> AppResult<Vec<Card>> {
    let variants = queries(query);
    if variants.is_empty() {
        return Ok(Vec::new());
    }
    search_kind(net, kind, &variants)
}

/// Sucht Filme, Serien und Anime zugleich und verbindet die Treffer in dieser Reihenfolge.
pub fn all(net: &Net, query: &str) -> AppResult<Vec<Card>> {
    let variants = queries(query);
    if variants.is_empty() {
        return Ok(Vec::new());
    }
    let results: Vec<AppResult<Vec<Card>>> = thread::scope(|scope| {
        let handles: Vec<_> = Kind::ALL
            .iter()
            .map(|kind| {
                let net = net.clone();
                let variants = variants.clone();
                scope.spawn(move || search_kind(&net, *kind, &variants))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err(crate::core::AppError::msg("Suche fehlgeschlagen"))))
            .collect()
    });
    if results.iter().all(|r| r.is_err()) {
        let first = results
            .into_iter()
            .find_map(|r| r.err())
            .unwrap_or_else(|| crate::core::AppError::msg("Suche fehlgeschlagen"));
        return Err(first);
    }
    let lists: Vec<Vec<Card>> = results.into_iter().filter_map(|r| r.ok()).collect();
    Ok(merge(&lists))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::SourceId;

    fn card(title: &str, url: &str, kind: Kind) -> Card {
        Card {
            title: title.into(),
            url: url.into(),
            poster: None,
            source: SourceId::ANIWORLD,
            kind,
            note: None,
        }
    }

    fn urls(cards: &[Card]) -> Vec<String> {
        cards.iter().map(|c| c.url.clone()).collect()
    }

    #[test]
    fn merge_keeps_order_and_drops_doubles() {
        let movies = vec![card("A", "m1", Kind::MOVIE), card("B", "m2", Kind::MOVIE)];
        let series = vec![card("C", "s1", Kind::SERIES), card("B neu", "m2", Kind::SERIES)];
        let anime = vec![card("D", "a1", Kind::ANIME)];
        let merged = merge(&[movies, series, anime]);
        assert_eq!(urls(&merged), ["m1", "m2", "s1", "a1"]);
        assert_eq!(merged[0].title, "A");
    }

    #[test]
    fn merge_skips_empty_links() {
        let merged = merge(&[vec![card("A", "", Kind::MOVIE), card("B", "m2", Kind::MOVIE)]]);
        assert_eq!(urls(&merged), ["m2"]);
    }

    #[test]
    fn anime_wins_over_series_with_same_title() {
        let movies = vec![card("One Piece Film", "m1", Kind::MOVIE)];
        let series = vec![card("Naruto", "s1", Kind::SERIES)];
        let anime = vec![card("naruto", "a1", Kind::ANIME)];
        let merged = merge(&[movies, series, anime]);
        assert_eq!(urls(&merged), ["m1", "a1"]);
        assert_eq!(merged[1].kind, Kind::ANIME);
    }

    #[test]
    fn anime_title_match_ignores_case_and_punctuation() {
        let series = vec![card("One-Piece!", "s1", Kind::SERIES)];
        let anime = vec![card("one piece", "a1", Kind::ANIME)];
        let merged = merge(&[series, anime]);
        assert_eq!(urls(&merged), ["a1"]);
    }

    #[test]
    fn film_and_anime_with_same_title_both_stay() {
        let movies = vec![card("Attack on Titan", "m1", Kind::MOVIE)];
        let anime = vec![card("Attack on Titan", "a1", Kind::ANIME)];
        let merged = merge(&[movies, anime]);
        assert_eq!(urls(&merged), ["m1", "a1"]);
    }

    #[test]
    fn film_and_series_with_same_title_both_stay() {
        let movies = vec![card("Dune", "m1", Kind::MOVIE)];
        let series = vec![card("dune", "s1", Kind::SERIES)];
        let merged = merge(&[movies, series]);
        assert_eq!(urls(&merged), ["m1", "s1"]);
    }

    #[test]
    fn film_stays_when_anime_replaces_series() {
        let movies = vec![card("Attack on Titan", "m1", Kind::MOVIE)];
        let series = vec![card("Attack on Titan", "s1", Kind::SERIES)];
        let anime = vec![card("attack on titan!", "a1", Kind::ANIME)];
        let merged = merge(&[movies, series, anime]);
        assert_eq!(urls(&merged), ["m1", "a1"]);
    }

    #[test]
    fn same_title_in_one_kind_stays_once() {
        let anime = vec![card("Naruto", "a1", Kind::ANIME), card("naruto", "a2", Kind::ANIME)];
        let merged = merge(&[anime]);
        assert_eq!(urls(&merged), ["a1"]);
    }

    #[test]
    fn title_key_keeps_letters_and_digits() {
        assert_eq!(title_key("One Piece"), "onepiece");
        assert_eq!(title_key("Zimmer 1303"), "zimmer1303");
        assert_eq!(title_key(" - "), "");
    }

    #[test]
    fn relevance_puts_exact_and_prefix_first() {
        let cards = vec![
            card("Der Naruto Film", "1", Kind::MOVIE),
            card("Naruto", "2", Kind::ANIME),
            card("Naruto Shippuden", "3", Kind::ANIME),
            card("Boruto", "4", Kind::ANIME),
        ];
        let sorted = relevance(cards, "naruto");
        assert_eq!(urls(&sorted), ["2", "3", "1"]);
    }

    #[test]
    fn relevance_drops_other_titles_when_one_matches() {
        let cards = vec![
            card("One Piece", "1", Kind::ANIME),
            card("One Punch Man", "2", Kind::ANIME),
        ];
        assert_eq!(urls(&relevance(cards.clone(), "one piece")), ["1"]);
        assert_eq!(urls(&relevance(cards.clone(), "xyz")), ["1", "2"]);
        assert_eq!(urls(&relevance(cards, "  ")), ["1", "2"]);
    }

    #[test]
    fn empty_titles_are_not_merged_by_title() {
        let movies = vec![card("", "m1", Kind::MOVIE), card("...", "m2", Kind::MOVIE)];
        let merged = merge(&[movies]);
        assert_eq!(urls(&merged), ["m1", "m2"]);
    }

    #[test]
    fn spelling_rules_treat_ampersand_connector_and_umlauts_alike() {
        assert_eq!(title_key("Dick und Doof"), title_key("Dick & Doof"));
        assert_eq!(title_key("Dick und Doof"), title_key("Dick and Doof"));
        assert_eq!(title_key("Ärger"), title_key("Aerger"));
        assert_eq!(title_key("Pokémon"), "pokemon");
        assert_eq!(title_key("Straße"), "strasse");
        assert_eq!(title_key("Spider-Man"), "spiderman");
    }

    #[test]
    fn queries_add_the_other_connector_spelling() {
        assert_eq!(
            queries("Dick und Doof"),
            ["Dick und Doof", "Dick & Doof", "Dick and Doof"]
        );
        assert_eq!(
            queries(" Dick & Doof "),
            ["Dick & Doof", "Dick und Doof", "Dick and Doof"]
        );
        assert_eq!(
            queries("Beauty and the Beast"),
            ["Beauty and the Beast", "Beauty & the Beast", "Beauty und the Beast"]
        );
        assert_eq!(queries("Naruto"), ["Naruto"]);
        assert!(queries("  ").is_empty());
        assert_eq!(queries("und"), ["und"]);
        assert_eq!(queries("&"), ["&"]);
    }

    #[test]
    fn spelling_variants_match_and_rank_together() {
        let cards = vec![
            card("Dick & Doof", "1", Kind::SERIES),
            card("Dick und Doof", "2", Kind::MOVIE),
            card("Andere Serie", "3", Kind::SERIES),
        ];
        let by_und: HashSet<String> = urls(&relevance(cards.clone(), "Dick und Doof"))
            .into_iter()
            .collect();
        assert_eq!(by_und, ["1", "2"].into_iter().map(String::from).collect());
        let by_amp: HashSet<String> = urls(&relevance(cards.clone(), "Dick & Doof"))
            .into_iter()
            .collect();
        assert_eq!(by_amp, by_und);
        let short: HashSet<String> = urls(&relevance(cards, "Dick Doof")).into_iter().collect();
        assert_eq!(short, by_und);
    }

    #[test]
    fn merge_treats_both_spellings_as_the_same_title() {
        let series = vec![card("Dick und Doof", "s1", Kind::SERIES), card("Dick & Doof", "s2", Kind::SERIES)];
        assert_eq!(urls(&merge(&[series])), ["s1"]);
    }

    #[test]
    fn matches_uses_the_same_rules_as_search() {
        assert!(matches("Dick & Doof", "Dick und Doof"));
        assert!(matches("Dick und Doof", "dick & doof"));
        assert!(matches("Pokémon", "pokemon"));
        assert!(!matches("Dick & Doof", "Naruto"));
        assert!(matches("Dick & Doof", " & "));
    }

    #[test]
    fn one_search_combines_both_spellings_from_the_source() {
        let net = Net::with_transport(|url| {
            if url.contains("term=Dick%20und%20Doof") || url.contains("term=Dick+und+Doof") {
                Ok(r#"<a href="/anime/dick-und-doof"><img alt="Dick und Doof" src="https://x/1.jpg"></a>"#.into())
            } else if url.contains("term=Dick%20%26%20Doof") || url.contains("term=Dick+%26+Doof") {
                Ok(r#"<a href="/anime/dick-und-doof-special"><img alt="Dick und Doof Special" src="https://x/2.jpg"></a>"#.into())
            } else if url.contains("term=Dick%20and%20Doof") || url.contains("term=Dick+and+Doof") {
                Ok(r#"<a href="/anime/dick-and-doof-folgen"><img alt="Dick and Doof Folgen" src="https://x/3.jpg"></a>"#.into())
            } else {
                Ok(String::new())
            }
        });
        let found = one(&net, Kind::ANIME, "Dick und Doof").unwrap();
        assert_eq!(
            urls(&found),
            [
                "https://aniworld.to/anime/dick-und-doof",
                "https://aniworld.to/anime/dick-und-doof-special",
                "https://aniworld.to/anime/dick-and-doof-folgen"
            ]
        );
    }
}
