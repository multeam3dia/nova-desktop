//! Gemeinsame Lese-Helfer. Alle drei Seiten bauen ihre Listen gleich auf.

use std::collections::{HashMap, HashSet};

use regex::Regex;
use scraper::{ElementRef, Html, Node, Selector};

use crate::core::models::{Card, Episode, Genre, Kind, PopularRow, SourceId};

pub fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|_| panic!("bad selector: {css}"))
}

pub fn attr(el: &ElementRef, name: &str) -> String {
    el.value().attr(name).unwrap_or("").to_string()
}

pub fn el_text(el: &ElementRef) -> String {
    normalize_ws(&el.text().collect::<String>())
}

/// Text eines Elements, ohne die Textstücke von Kind-Elementen mit diesen
/// Klassen oder Namen (z. B. Genre-Abzeichen in einem Poster-Link).
fn text_excluding(
    el: &ElementRef,
    skip_tags: &[&str],
    skip_classes: &[&str],
    out: &mut String,
) {
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                out.push_str(t);
                out.push(' ');
            }
            Node::Element(_) => {
                if let Some(child_el) = ElementRef::wrap(child) {
                    if skip_tags.contains(&child_el.value().name()) {
                        continue;
                    }
                    let classes = child_el.value().attr("class").unwrap_or("");
                    if !skip_classes.is_empty()
                        && classes
                            .split_whitespace()
                            .any(|c| skip_classes.contains(&c))
                    {
                        continue;
                    }
                    text_excluding(&child_el, skip_tags, skip_classes, out);
                }
            }
            _ => {}
        }
    }
}

fn text_without(el: &ElementRef, skip_tags: &[&str], skip_classes: &[&str]) -> String {
    let mut out = String::new();
    text_excluding(el, skip_tags, skip_classes, &mut out);
    normalize_ws(&out)
}

pub fn poster(img: &ElementRef) -> Option<String> {
    for name in ["data-src", "data-original", "src"] {
        let value = attr(img, name);
        if !value.trim().is_empty() && !value.starts_with("data:") {
            return Some(value);
        }
    }
    None
}

/// Liest jede Poster-Karte, deren Link mit `prefix` beginnt. `trim` kürzt den
/// Link auf die Titelseite, damit eine Staffel keinen zweiten Eintrag erzeugt.
pub fn parse_cards(
    root: &ElementRef,
    base: &str,
    prefix: &str,
    source: SourceId,
    kind: Kind,
    trim: &dyn Fn(&str) -> String,
) -> Vec<Card> {
    let link_sel = selector("a[href]");
    let img_sel = selector("img");
    let title_sel = selector(
        ".popular-spotlight-card__title, .movie-poster-grid-card__title, .v2-poster__title, .show-title, h6, h3",
    );
    let note_sel = selector(".v2-poster__sub, .show-genre");
    let mut out: Vec<Card> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for a in root.select(&link_sel) {
        let href = attr(&a, "href");
        if !href.contains(prefix) {
            continue;
        }
        let Some(abs) = crate::core::net::Net::absolute(base, Some(&href)) else {
            continue;
        };
        let url = trim(&abs);
        if seen.contains(&url) {
            continue;
        }
        let Some(img) = a.select(&img_sel).next() else {
            continue;
        };
        let mut title = attr(&img, "alt").trim().to_string();
        if title.is_empty() {
            title = attr(&a, "title").trim().to_string();
        }
        if title.is_empty() {
            title = a
                .select(&title_sel)
                .next()
                .map(|e| el_text(&e))
                .unwrap_or_default();
        }
        if title.is_empty() {
            // Erst die Genre-Abzeichen entfernen, damit der Rest nur der Titel ist.
            title = text_without(
                &a,
                &[],
                &["swiper-card-badge", "label-container"],
            );
        }
        if title.is_empty() {
            continue;
        }
        let poster_url = poster(&img)
            .and_then(|p| crate::core::net::Net::absolute(base, Some(&p)));
        let note = a
            .select(&note_sel)
            .next()
            .map(|e| el_text(&e))
            .filter(|s| !s.is_empty());
        seen.insert(url.clone());
        out.push(Card {
            title,
            url,
            poster: poster_url,
            source,
            kind,
            note,
        });
    }
    out
}

/// Liest den einfachen A–Z-Index, den eine der Seiten ohne Poster ausliefert.
pub fn text_list(
    doc: &Html,
    base: &str,
    prefix: &str,
    item_selector: &str,
    source: SourceId,
    kind: Kind,
) -> Vec<Card> {
    let sel = selector(&format!("{item_selector} a[href]"));
    let mut out: Vec<Card> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for a in doc.select(&sel) {
        let href = attr(&a, "href");
        if !href.contains(prefix) {
            continue;
        }
        let Some(url) = crate::core::net::Net::absolute(base, Some(&href)) else {
            continue;
        };
        let mut title = el_text(&a);
        if title.is_empty() {
            title = attr(&a, "title").trim().to_string();
        }
        if title.is_empty() {
            continue;
        }
        if seen.insert(url.clone()) {
            out.push(Card {
                title,
                url,
                poster: None,
                source,
                kind,
                note: None,
            });
        }
    }
    out
}

/// Der echte Folgentitel einer Zeile der Folgentabelle. Die Seiten halten den
/// deutschen Titel in der ersten Zeile und den englischen darunter.
pub fn episode_title(row: &ElementRef) -> Option<String> {
    let cell = row.select(&selector(".episode-title-cell")).next()?;
    if let Some(de) = cell.select(&selector(".episode-title-ger")).next() {
        let title_attr = attr(&de, "title").trim().to_string();
        if !title_attr.is_empty() {
            return Some(title_attr);
        }
        let text = el_text(&de);
        if !text.is_empty() {
            return Some(text);
        }
    }
    if let Some(en) = cell.select(&selector(".episode-title-eng")).next() {
        let title_attr = attr(&en, "title").trim().to_string();
        if !title_attr.is_empty() {
            return Some(title_attr);
        }
        let text = el_text(&en);
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

/// Der Folgenlink in einer Tabellenzeile, aus dem Klick der Zeile gelesen.
pub fn episode_href(row: &ElementRef) -> Option<String> {
    let onclick = attr(row, "onclick");
    let re = Regex::new(r"'([^']*/episode-\d+)'").ok()?;
    if let Some(caps) = re.captures(&onclick) {
        return caps.get(1).map(|m| m.as_str().to_string());
    }
    let link = row
        .select(&selector("a[href*=\"/episode-\"]"))
        .next()?;
    let href = attr(&link, "href");
    if href.is_empty() {
        None
    } else {
        Some(href)
    }
}

/// Teilt eine Seite in ihre benannten Blöcke. Jeder Block hat eine Überschrift
/// und eigene Karten, z. B. "Top Kinofilme" oder "Neue Staffeln diese Woche".
pub fn rows(
    root: &ElementRef,
    block_selector: &str,
    heading_selector: &str,
    cards: &dyn Fn(&ElementRef) -> Vec<Card>,
    more_url: &dyn Fn(&ElementRef) -> Option<String>,
) -> Vec<PopularRow> {
    let block_sel = selector(block_selector);
    let heading_sel = selector(heading_selector);
    let lead_re = Regex::new(r"^[^\p{L}\p{N}]+").unwrap();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<PopularRow> = Vec::new();
    for block in root.select(&block_sel) {
        let Some(heading) = block.select(&heading_sel).next() else {
            continue;
        };
        // Die Überschrift enthält einen "Mehr anzeigen"-Link und ein Symbol. Beide gehen.
        let raw = text_without(&heading, &["a", "svg", "span"], &[]);
        let name = lead_re.replace(&raw, "").trim().to_string();
        if name.is_empty() {
            continue;
        }
        let list = cards(&block);
        if list.is_empty() {
            continue;
        }
        let more = more_url(&block);
        if let Some(&i) = index.get(&name) {
            let existing = &mut out[i];
            let mut cards_now = existing.cards.clone();
            let known: HashSet<String> = cards_now.iter().map(|c| c.url.clone()).collect();
            for card in list {
                if !known.contains(&card.url) {
                    cards_now.push(card);
                }
            }
            existing.cards = cards_now;
            if existing.more_url.is_none() {
                existing.more_url = more;
            }
        } else {
            index.insert(name.clone(), out.len());
            out.push(PopularRow {
                name,
                cards: list,
                more_url: more,
            });
        }
    }
    out
}

/// Die Karten von `next`, die `shown` noch nicht enthält.
pub fn new_only(shown: &[Card], next: &[Card]) -> Vec<Card> {
    let seen: HashSet<&str> = shown.iter().map(|c| c.url.as_str()).collect();
    let mut out_seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for card in next {
        if seen.contains(card.url.as_str()) {
            continue;
        }
        if out_seen.insert(card.url.clone()) {
            out.push(card.clone());
        }
    }
    out
}

/// Hängt die Seitennummer an einen Listenlink, z. B. "/genre/action?page=2".
pub fn with_page(url: &str, page: u32) -> String {
    if page <= 1 {
        return url.to_string();
    }
    let join = if url.contains('?') { "&" } else { "?" };
    format!("{url}{join}page={page}")
}

pub fn genres(doc: &Html, _base: &str, pattern: &str) -> Vec<Genre> {
    let sel = selector(&format!("a[href*=\"{pattern}\"]"));
    let mut out: Vec<Genre> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for a in doc.select(&sel) {
        let href = attr(&a, "href");
        let slug = href
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split('?')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let text = el_text(&a);
        let name = if text.is_empty() { slug.clone() } else { text };
        if slug.is_empty() || name.is_empty() {
            continue;
        }
        let lower = name.to_lowercase();
        if ["mehr", "alle", "mehr anzeigen"].contains(&lower.as_str()) {
            continue;
        }
        if seen.insert(slug.clone()) {
            out.push(Genre {
                name: capitalize_first(&name),
                slug,
            });
        }
    }
    out
}

fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Bequemer Zugriff auf ein Element als Text.
pub fn text_of(element: &ElementRef) -> String {
    el_text(element)
}

/// Parst eine Zahl aus einem Regex-Treffer.
pub fn re_int(text: &str, pattern: &str, group: usize) -> Option<i32> {
    Regex::new(pattern)
        .ok()?
        .captures(text)?
        .get(group)?
        .as_str()
        .parse()
        .ok()
}

/// Der nächste Geschwister-Knoten eines dt-Elements (für Definitionslisten).
pub fn next_element_sibling<'a>(el: &ElementRef<'a>) -> Option<ElementRef<'a>> {
    el.next_siblings().find_map(ElementRef::wrap)
}

#[allow(dead_code)]
fn _episode_placeholder(_: Episode) {}
