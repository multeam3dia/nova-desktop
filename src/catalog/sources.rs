//! Die drei Kataloge. Die App zeigt Filme, Serien und Anime und nennt nie die
//! Seite dahinter.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use unicode_normalization::UnicodeNormalization;

use crate::catalog::{extractors, scrape, season_order};
use crate::core::errors::{AppError, AppResult};
use crate::core::models::{
    Card, Details, Episode, Genre, Hoster, Kind, PopularRow, Season, SourceId, Stream,
};
use crate::core::net::Net;

pub trait ContentSource: Sync {
    fn id(&self) -> SourceId;
    fn kind(&self) -> Kind;
    fn base(&self) -> &'static str;

    fn popular(&self, net: &Net) -> AppResult<Vec<Card>>;

    /// Die benannten Gruppen der Beliebt-Seite in Seitenreihenfolge.
    fn popular_rows(&self, _net: &Net) -> AppResult<Vec<PopularRow>> {
        Ok(Vec::new())
    }

    /// Eine weitere Seite einer Beliebt-Gruppe, Seite 2 und aufwärts.
    fn popular_page(&self, _net: &Net, _row: &PopularRow, _page: u32) -> AppResult<Vec<Card>> {
        Ok(Vec::new())
    }

    /// Die ganze Liste oder eine Seite davon. Seite 1 ist der Anfang.
    fn catalog(&self, net: &Net, page: u32) -> AppResult<Vec<Card>>;

    /// Ein Buchstabe des A–Z-Index, Seite für Seite. Posterkarten, anders als `catalog`.
    fn by_letter(&self, _net: &Net, _letter: &str, _page: u32) -> AppResult<Vec<Card>> {
        Ok(Vec::new())
    }

    fn genres(&self, net: &Net) -> AppResult<Vec<Genre>>;
    fn by_genre(&self, net: &Net, slug: &str, page: u32) -> AppResult<Vec<Card>>;
    fn search(&self, net: &Net, query: &str) -> AppResult<Vec<Card>>;
    fn details(&self, net: &Net, url: &str) -> AppResult<Details>;
    fn episodes(&self, net: &Net, season_url: &str) -> AppResult<Vec<Episode>>;

    /// Tonspuren und Hoster-Links einer Folgen- oder Filmseite.
    fn hosters(&self, net: &Net, page_url: &str) -> AppResult<Vec<Hoster>>;

    /// Macht aus einem Hoster-Eintrag einen direkten Stream.
    fn resolve(&self, net: &Net, hoster: &Hoster, page_url: &str) -> AppResult<Stream>;
}

/// Die A–Z-Leiste: "0-9" zuerst (angezeigt als "#"), dann A bis Z.
pub struct Letters;

impl Letters {
    pub fn all() -> Vec<String> {
        let mut out = vec!["0-9".to_string()];
        out.extend(('A'..='Z').map(|c| c.to_string()));
        out
    }

    pub fn label(letter: &str) -> String {
        if letter == "0-9" {
            "#".to_string()
        } else {
            letter.to_string()
        }
    }
}

static ANIWORLD: AniworldSource = AniworldSource;
static SERIENSTREAM: SerienstreamSource = SerienstreamSource;
static FILMO: LazyLock<FilmoSource> = LazyLock::new(FilmoSource::new);

pub fn of(kind: Kind) -> &'static dyn ContentSource {
    match kind {
        Kind::ANIME => &ANIWORLD,
        Kind::SERIES => &SERIENSTREAM,
        Kind::MOVIE => &*FILMO,
    }
}

pub fn by_id(id: SourceId) -> &'static dyn ContentSource {
    match id {
        SourceId::ANIWORLD => &ANIWORLD,
        SourceId::SERIENSTREAM => &SERIENSTREAM,
        SourceId::FILMO => &*FILMO,
    }
}

// ---------------------------------------------------------------------------
// Gemeinsame Lese-Helfer
// ---------------------------------------------------------------------------

fn sel(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|_| panic!("bad selector: {css}"))
}

fn first<'a>(root: &ElementRef<'a>, css: &str) -> Option<ElementRef<'a>> {
    root.select(&sel(css)).next()
}

/// Gibt es im Dokument ein Element, das auf den Selektor passt?
fn has(root: &ElementRef, css: &str) -> bool {
    root.select(&sel(css)).next().is_some()
}

fn attr_of(el: &ElementRef, name: &str) -> String {
    el.value().attr(name).unwrap_or("").to_string()
}

fn text_of(el: &ElementRef) -> String {
    scrape::normalize_ws(&el.text().collect::<String>())
}

fn meta_content(doc: &Html, css: &str) -> Option<String> {
    doc.select(&sel(css))
        .next()
        .map(|m| attr_of(&m, "content"))
}

fn meta_attr(doc: &Html, css: &str, attr: &str) -> Option<String> {
    doc.select(&sel(css)).next().map(|m| attr_of(&m, attr))
}

fn first_text(doc: &Html, css: &str) -> Option<String> {
    doc.select(&sel(css)).next().map(|e| text_of(&e))
}

fn first_text_in(root: &ElementRef, css: &str) -> Option<String> {
    first(root, css).map(|e| text_of(&e))
}

fn html_of(doc: &Html) -> String {
    doc.root_element().html()
}

fn year_from_html(html: &str) -> Option<String> {
    Regex::new(r"/jahr/(\d{4})")
        .ok()?
        .captures(html)?
        .get(1)
        .map(|m| m.as_str().to_string())
}

fn season_number_from_url(url: &str) -> Option<i32> {
    Regex::new(r"/staffel-(\d+)")
        .ok()?
        .captures(url)?
        .get(1)?
        .as_str()
        .parse()
        .ok()
}

fn distinct_texts(iter: impl Iterator<Item = String>, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for t in iter {
        let t = t.trim().to_string();
        if t.is_empty() || out.contains(&t) {
            continue;
        }
        out.push(t);
        if limit > 0 && out.len() >= limit {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Aniworld: Anime und Anime-Filme
// ---------------------------------------------------------------------------

pub struct AniworldSource;

impl AniworldSource {
    const BASE: &'static str = "https://aniworld.to";

    fn trim(url: &str) -> String {
        let path = url.split_once(Self::BASE).map(|(_, r)| r).unwrap_or(url);
        let slug = path
            .split_once("/anime/")
            .map(|(_, r)| r)
            .unwrap_or(path)
            .trim_matches('/')
            .split('/')
            .next()
            .unwrap_or("");
        format!("{}/anime/{}", Self::BASE, slug)
    }

    fn cards(&self, root: &ElementRef) -> Vec<Card> {
        scrape::parse_cards(
            root,
            Self::BASE,
            "/anime/",
            SourceId::ANIWORLD,
            Kind::ANIME,
            &Self::trim,
        )
    }

    fn fallback_genres() -> Vec<Genre> {
        vec![
            ("Action", "action"),
            ("Abenteuer", "abenteuer"),
            ("Komödie", "komodie"),
            ("Drama", "drama"),
            ("Fantasy", "fantasy"),
            ("Romanze", "romanze"),
            ("Mystery", "mystery"),
            ("Sci-Fi", "scifi"),
            ("Horror", "horror"),
            ("Sport", "sport"),
            ("Thriller", "thriller"),
        ]
        .into_iter()
        .map(|(n, s)| Genre {
            name: n.into(),
            slug: s.into(),
        })
        .collect()
    }
}

impl ContentSource for AniworldSource {
    fn id(&self) -> SourceId {
        SourceId::ANIWORLD
    }
    fn kind(&self) -> Kind {
        Kind::ANIME
    }
    fn base(&self) -> &'static str {
        Self::BASE
    }

    fn popular(&self, net: &Net) -> AppResult<Vec<Card>> {
        let doc = net.doc(&format!("{}/beliebte-animes", Self::BASE), None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn popular_rows(&self, net: &Net) -> AppResult<Vec<PopularRow>> {
        let doc = net.doc(&format!("{}/beliebte-animes", Self::BASE), None)?;
        Ok(scrape::rows(
            &doc.root_element(),
            "div.mb-5, section.popular-genre-block",
            "h2, h3",
            &|block| self.cards(block),
            &|block| {
                first(block, r#"a[href*="/genre/"]"#)
                    .and_then(|a| Net::absolute(Self::BASE, Some(&attr_of(&a, "href"))))
            },
        ))
    }

    fn popular_page(&self, net: &Net, row: &PopularRow, page: u32) -> AppResult<Vec<Card>> {
        let Some(url) = row.more_url.as_deref() else {
            return Ok(Vec::new());
        };
        let doc = net.doc(&scrape::with_page(url, page), None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn catalog(&self, net: &Net, page: u32) -> AppResult<Vec<Card>> {
        if page > 1 {
            return Ok(Vec::new());
        }
        let doc = net.doc(&format!("{}/animes", Self::BASE), None)?;
        let with_poster = self.cards(&doc.root_element());
        if !with_poster.is_empty() {
            return Ok(with_poster);
        }
        // "Alle Anime" ist ein einfacher Index: Titel und Link, keine Poster.
        Ok(scrape::text_list(
            &doc,
            Self::BASE,
            "/anime/",
            "li.series-item",
            SourceId::ANIWORLD,
            Kind::ANIME,
        ))
    }

    fn by_letter(&self, net: &Net, letter: &str, page: u32) -> AppResult<Vec<Card>> {
        let p = page.max(1);
        let url = if p == 1 {
            format!("{}/katalog/{}", Self::BASE, letter)
        } else {
            format!("{}/katalog/{}?page={}", Self::BASE, letter, p)
        };
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn genres(&self, net: &Net) -> AppResult<Vec<Genre>> {
        let doc = net.doc(Self::BASE, None)?;
        let list = scrape::genres(&doc, Self::BASE, "/genre/");
        Ok(if list.is_empty() {
            Self::fallback_genres()
        } else {
            list
        })
    }

    fn by_genre(&self, net: &Net, slug: &str, page: u32) -> AppResult<Vec<Card>> {
        let url = if page <= 1 {
            format!("{}/genre/{}", Self::BASE, slug)
        } else {
            format!("{}/genre/{}?page={}", Self::BASE, slug, page)
        };
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn search(&self, net: &Net, query: &str) -> AppResult<Vec<Card>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let url = format!(
            "{}/suche?term={}",
            Self::BASE,
            urlencoding::encode(query.trim())
        );
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn details(&self, net: &Net, url: &str) -> AppResult<Details> {
        let doc = net.doc(url, None)?;
        let root = doc.root_element();
        let title = first(&root, "h1").map(|e| text_of(&e)).unwrap_or_default();
        let description = meta_content(&doc, r#"meta[name="description"]"#)
            .or_else(|| meta_content(&doc, r#"meta[property="og:description"]"#));

        // Das echte Cover ist das Kanalsymbol oben auf der Seite. og:image ist
        // nur ein breites Hintergrundbild oder das Seitenlogo, kommt also danach.
        let poster = first(
            &root,
            r#"img[data-src*="/media/images/channel/"], img[src*="/media/images/channel/"]"#,
        )
        .and_then(|img| scrape::poster(&img))
        .or_else(|| {
            meta_content(&doc, r#"meta[property="og:image"]"#)
                .filter(|s| {
                    !s.trim().is_empty() && !s.contains("og-default") && !s.contains("/assets/logos/")
                })
                .or_else(|| meta_content(&doc, r#"meta[itemprop="image"]"#))
        });

        let html = html_of(&doc);
        let year = year_from_html(&html);
        let genres = distinct_texts(
            root.select(&sel(r#"a[href*="/genre/"]"#))
                .map(|a| text_of(&a)),
            6,
        );

        let trimmed = Self::trim(url);
        let slug = trimmed
            .split_once("/anime/")
            .map(|(_, r)| r)
            .unwrap_or("")
            .to_string();
        let mut seasons: Vec<Season> = Vec::new();
        let season_re = Regex::new(r"/staffel-(\d+)").unwrap();
        for a in root.select(&sel(r#"a[href*="/staffel-"]"#)) {
            let Some(abs) = Net::absolute(Self::BASE, Some(&attr_of(&a, "href"))) else {
                continue;
            };
            let Some(num) = season_re
                .captures(&abs)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<u32>().ok())
            else {
                continue;
            };
            if !abs.contains(&trimmed) {
                continue;
            }
            let key = format!("{}/anime/{}/staffel-{}", Self::BASE, slug, num);
            if seasons.iter().any(|s| s.url == key) {
                continue;
            }
            // Staffel 0 sind die Filme einer Serie, deshalb bekommt sie diesen Namen.
            let label = if num == 0 {
                "Filme".to_string()
            } else {
                format!("Staffel {num}")
            };
            let number = if num == 0 { None } else { Some(num) };
            seasons.push(Season {
                label,
                url: key,
                number,
            });
        }
        let movie_page = format!("{}/anime/{}/filme", Self::BASE, slug);
        if has(&root, r#"a[href*="/filme"]"#) && !seasons.iter().any(|s| s.url == movie_page) {
            seasons.push(Season {
                label: "Filme".into(),
                url: movie_page,
                number: None,
            });
        }

        let fallback_title = trimmed.rsplit('/').next().unwrap_or("").to_string();
        Ok(Details {
            title: if title.is_empty() { fallback_title } else { title },
            url: trimmed,
            source: SourceId::ANIWORLD,
            kind: Kind::ANIME,
            poster: poster.and_then(|p| Net::absolute(Self::BASE, Some(&p))),
            backdrop: None,
            description: description.map(|d| crate::core::net::unescape_html(&d)),
            year,
            genres,
            rating: meta_attr(&doc, r#"meta[itemprop="ratingValue"]"#, "content"),
            extra: None,
            seasons: season_order::sort(seasons),
            single: false,
        })
    }

    fn episodes(&self, net: &Net, season_url: &str) -> AppResult<Vec<Episode>> {
        let doc = net.doc(season_url, None)?;
        let root = doc.root_element();
        let mut out: Vec<Episode> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let movie_season = season_url.ends_with("/filme");
        let expected_season = season_number_from_url(season_url);
        let ep_re = Regex::new(r"/staffel-(\d+)/episode-(\d+)").unwrap();
        let film_re = Regex::new(r"/filme/film-(\d+)").unwrap();

        if !movie_season {
            // Die Folgentabelle hält den echten Titel jeder Folge.
            for row in root.select(&sel("tr.episode-row")) {
                let Some(abs) = scrape::episode_href(&row)
                    .and_then(|h| Net::absolute(Self::BASE, Some(&h)))
                else {
                    continue;
                };
                let Some(caps) = ep_re.captures(&abs) else {
                    continue;
                };
                let (Some(s), Some(n)) = (
                    caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok()),
                    caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok()),
                ) else {
                    continue;
                };
                if expected_season.is_some_and(|expected| s != expected) {
                    continue;
                }
                let title = scrape::episode_title(&row).unwrap_or_else(|| format!("Episode {n}"));
                if seen.insert(abs.clone()) {
                    out.push(Episode {
                        title,
                        url: abs,
                        number: n,
                        season: s,
                        is_movie: false,
                    });
                }
            }
        }

        for a in root.select(&sel("a[href]")) {
            let Some(abs) = Net::absolute(Self::BASE, Some(&attr_of(&a, "href"))) else {
                continue;
            };
            if movie_season {
                let Some(caps) = film_re.captures(&abs) else {
                    continue;
                };
                let Some(n) = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok()) else {
                    continue;
                };
                if seen.insert(abs.clone()) {
                    out.push(Episode {
                        title: format!("Film {n}"),
                        url: abs,
                        number: n,
                        season: 0,
                        is_movie: true,
                    });
                }
            } else {
                let Some(caps) = ep_re.captures(&abs) else {
                    continue;
                };
                let (Some(s), Some(n)) = (
                    caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok()),
                    caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok()),
                ) else {
                    continue;
                };
                if expected_season.is_some_and(|expected| s != expected) {
                    continue;
                }
                // Alte Seiten haben keine Tabelle, deshalb ist ein einfacher Link der Ersatz.
                if seen.insert(abs.clone()) {
                    out.push(Episode {
                        title: format!("Episode {n}"),
                        url: abs,
                        number: n,
                        season: s,
                        is_movie: false,
                    });
                }
            }
        }
        out.sort_by_key(|e| e.number);
        Ok(out)
    }

    fn hosters(&self, net: &Net, page_url: &str) -> AppResult<Vec<Hoster>> {
        let doc = net.doc(page_url, None)?;
        Ok(read_play_buttons(&doc, Self::BASE))
    }

    fn resolve(&self, net: &Net, hoster: &Hoster, page_url: &str) -> AppResult<Stream> {
        extractors::resolve(net, &hoster.name, &hoster.url, Some(page_url))
    }
}

/// Liest die `button[data-play-url]`-Knöpfe der Aniworld- und Serienstream-Seiten.
fn read_play_buttons(doc: &Html, base: &str) -> Vec<Hoster> {
    let mut out: Vec<Hoster> = Vec::new();
    for btn in doc.select(&sel("button[data-play-url]")) {
        let name = attr_of(&btn, "data-provider-name").trim().to_string();
        if name.is_empty() {
            continue;
        }
        let raw = attr_of(&btn, "data-play-url").trim().to_string();
        let Some(abs) = Net::absolute(base, Some(&raw)) else {
            continue;
        };
        let mut label = attr_of(&btn, "data-language-label").trim().to_string();
        if label.is_empty() {
            label = "Deutsch".to_string();
        }
        if out
            .iter()
            .any(|h| h.track_label == label && h.name == name)
        {
            continue;
        }
        out.push(Hoster {
            name,
            track_label: label,
            url: abs,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Serienstream: Serien
// ---------------------------------------------------------------------------

pub struct SerienstreamSource;

impl SerienstreamSource {
    const BASE: &'static str = "https://serienstream.to";

    fn trim(url: &str) -> String {
        let path = url.split_once(Self::BASE).map(|(_, r)| r).unwrap_or(url);
        let slug = path
            .split_once("/serie/")
            .map(|(_, r)| r)
            .unwrap_or(path)
            .trim_matches('/')
            .split('/')
            .next()
            .unwrap_or("");
        format!("{}/serie/{}", Self::BASE, slug)
    }

    fn cards(&self, root: &ElementRef) -> Vec<Card> {
        scrape::parse_cards(
            root,
            Self::BASE,
            "/serie/",
            SourceId::SERIENSTREAM,
            Kind::SERIES,
            &Self::trim,
        )
    }

    fn fallback_genres() -> Vec<Genre> {
        vec![
            ("Action", "action"),
            ("Abenteuer", "abenteuer"),
            ("Comedy", "comedy"),
            ("Drama", "drama"),
            ("Fantasy", "fantasy"),
            ("Horror", "horror"),
            ("Krimi", "krimi"),
            ("Mystery", "mystery"),
            ("Science-Fiction", "science-fiction"),
            ("Thriller", "thriller"),
        ]
        .into_iter()
        .map(|(n, s)| Genre {
            name: n.into(),
            slug: s.into(),
        })
        .collect()
    }
}

impl ContentSource for SerienstreamSource {
    fn id(&self) -> SourceId {
        SourceId::SERIENSTREAM
    }
    fn kind(&self) -> Kind {
        Kind::SERIES
    }
    fn base(&self) -> &'static str {
        Self::BASE
    }

    fn popular(&self, net: &Net) -> AppResult<Vec<Card>> {
        let doc = net.doc(&format!("{}/beliebte-serien", Self::BASE), None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn popular_rows(&self, net: &Net) -> AppResult<Vec<PopularRow>> {
        let doc = net.doc(&format!("{}/beliebte-serien", Self::BASE), None)?;
        Ok(scrape::rows(
            &doc.root_element(),
            "div.mb-5",
            "h2, h3",
            &|block| self.cards(block),
            &|block| {
                first(block, r#"a[href*="/genre/"]"#)
                    .and_then(|a| Net::absolute(Self::BASE, Some(&attr_of(&a, "href"))))
            },
        ))
    }

    fn popular_page(&self, net: &Net, row: &PopularRow, page: u32) -> AppResult<Vec<Card>> {
        let Some(url) = row.more_url.as_deref() else {
            return Ok(Vec::new());
        };
        let doc = net.doc(&scrape::with_page(url, page), None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn catalog(&self, net: &Net, page: u32) -> AppResult<Vec<Card>> {
        if page > 1 {
            return Ok(Vec::new());
        }
        let doc = net.doc(&format!("{}/serien", Self::BASE), None)?;
        let with_poster = self.cards(&doc.root_element());
        if !with_poster.is_empty() {
            return Ok(with_poster);
        }
        Ok(scrape::text_list(
            &doc,
            Self::BASE,
            "/serie/",
            "li.series-item",
            SourceId::SERIENSTREAM,
            Kind::SERIES,
        ))
    }

    fn by_letter(&self, net: &Net, letter: &str, page: u32) -> AppResult<Vec<Card>> {
        let p = page.max(1);
        let url = if p == 1 {
            format!("{}/katalog/{}", Self::BASE, letter)
        } else {
            format!("{}/katalog/{}?page={}", Self::BASE, letter, p)
        };
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn genres(&self, net: &Net) -> AppResult<Vec<Genre>> {
        let doc = net.doc(Self::BASE, None)?;
        let list = scrape::genres(&doc, Self::BASE, "/genre/");
        Ok(if list.is_empty() {
            Self::fallback_genres()
        } else {
            list
        })
    }

    fn by_genre(&self, net: &Net, slug: &str, page: u32) -> AppResult<Vec<Card>> {
        let url = if page <= 1 {
            format!("{}/genre/{}", Self::BASE, slug)
        } else {
            format!("{}/genre/{}?page={}", Self::BASE, slug, page)
        };
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn search(&self, net: &Net, query: &str) -> AppResult<Vec<Card>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let url = format!(
            "{}/suche?term={}",
            Self::BASE,
            urlencoding::encode(query.trim())
        );
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn details(&self, net: &Net, url: &str) -> AppResult<Details> {
        let doc = net.doc(url, None)?;
        let root = doc.root_element();
        let title = first_text(&doc, "h1.h2, h1").unwrap_or_default();
        let description = first_text_in(&root, "span.description-text")
            .or_else(|| meta_content(&doc, r#"meta[name="description"]"#));
        let poster_raw = meta_attr(&doc, "img[data-src*=\"/media/images/channel/\"]", "data-src")
            .or_else(|| meta_content(&doc, r#"meta[property="og:image"]"#));

        let html = html_of(&doc);
        let year = year_from_html(&html);
        let fsk = Regex::new(r"FSK\s+(\d+|NA)")
            .unwrap()
            .captures(&root.text().collect::<String>())
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        let genres = root
            .select(&sel("li.series-group"))
            .find_map(|li| {
                let list: Vec<String> = li
                    .select(&sel("a"))
                    .map(|a| text_of(&a))
                    .filter(|t| !t.is_empty())
                    .collect();
                if list.is_empty() {
                    None
                } else {
                    Some(list)
                }
            })
            .unwrap_or_default();

        let trimmed = Self::trim(url);
        let slug = trimmed
            .split_once("/serie/")
            .map(|(_, r)| r)
            .unwrap_or("")
            .to_string();
        let mut seasons: Vec<Season> = Vec::new();
        let season_re = Regex::new(r"/staffel-(\d+)").unwrap();
        for a in root.select(&sel(r#"a[href*="/staffel-"]"#)) {
            let Some(abs) = Net::absolute(Self::BASE, Some(&attr_of(&a, "href"))) else {
                continue;
            };
            if !abs.contains(&format!("/serie/{}/", slug)) {
                continue;
            }
            let Some(num) = season_re
                .captures(&abs)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<u32>().ok())
            else {
                continue;
            };
            let key = format!("{}/serie/{}/staffel-{}", Self::BASE, slug, num);
            if seasons.iter().any(|s| s.url == key) {
                continue;
            }
            let label = if num == 0 {
                "Filme".to_string()
            } else {
                format!("Staffel {num}")
            };
            let number = if num == 0 { None } else { Some(num) };
            seasons.push(Season {
                label,
                url: key,
                number,
            });
        }

        let rating = fsk.and_then(|it| {
            if it == "NA" {
                None
            } else {
                Some(format!("FSK {it}"))
            }
        });

        Ok(Details {
            title: if title.is_empty() {
                slug.clone()
            } else {
                title
            },
            url: format!("{}/serie/{}", Self::BASE, slug),
            source: SourceId::SERIENSTREAM,
            kind: Kind::SERIES,
            poster: poster_raw.and_then(|p| Net::absolute(Self::BASE, Some(&p))),
            backdrop: None,
            description,
            year,
            genres,
            rating,
            extra: None,
            seasons: season_order::sort(seasons),
            single: false,
        })
    }

    fn episodes(&self, net: &Net, season_url: &str) -> AppResult<Vec<Episode>> {
        let doc = net.doc(season_url, None)?;
        let root = doc.root_element();
        let mut out: Vec<Episode> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let expected_season = season_number_from_url(season_url);
        let ep_re = Regex::new(r"/staffel-(\d+)/episode-(\d+)").unwrap();

        // Die Folgentabelle hält den echten Titel jeder Folge.
        for row in root.select(&sel("tr.episode-row")) {
            let Some(abs) = scrape::episode_href(&row)
                .and_then(|h| Net::absolute(Self::BASE, Some(&h)))
            else {
                continue;
            };
            let Some(caps) = ep_re.captures(&abs) else {
                continue;
            };
            let (Some(s), Some(n)) = (
                caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok()),
                caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok()),
            ) else {
                continue;
            };
            if expected_season.is_some_and(|expected| s != expected) {
                continue;
            }
            let title = scrape::episode_title(&row).unwrap_or_else(|| format!("Episode {n}"));
            if seen.insert(abs.clone()) {
                out.push(Episode {
                    title,
                    url: abs,
                    number: n,
                    season: s,
                    is_movie: false,
                });
            }
        }
        if out.is_empty() {
            // Alte Seiten haben keine Tabelle, nur einfache Links.
            for a in root.select(&sel(r#"a[href*="/episode-"]"#)) {
                let Some(abs) = Net::absolute(Self::BASE, Some(&attr_of(&a, "href"))) else {
                    continue;
                };
                let Some(caps) = ep_re.captures(&abs) else {
                    continue;
                };
                let (Some(s), Some(n)) = (
                    caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok()),
                    caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok()),
                ) else {
                    continue;
                };
                if expected_season.is_some_and(|expected| s != expected) {
                    continue;
                }
                let text = text_of(&a);
                let title = if text.is_empty() {
                    format!("Episode {n}")
                } else {
                    text
                };
                if seen.insert(abs.clone()) {
                    out.push(Episode {
                        title,
                        url: abs,
                        number: n,
                        season: s,
                        is_movie: false,
                    });
                }
            }
        }
        out.sort_by_key(|e| e.number);
        Ok(out)
    }

    fn hosters(&self, net: &Net, page_url: &str) -> AppResult<Vec<Hoster>> {
        let doc = net.doc(page_url, None)?;
        Ok(read_play_buttons(&doc, Self::BASE))
    }

    fn resolve(&self, net: &Net, hoster: &Hoster, page_url: &str) -> AppResult<Stream> {
        extractors::resolve(net, &hoster.name, &hoster.url, Some(page_url))
    }
}

// ---------------------------------------------------------------------------
// Filmo: Filme
// ---------------------------------------------------------------------------

pub struct FilmoSource {
    total_pages: Mutex<Option<u32>>,
    letter_starts: Mutex<HashMap<String, u32>>,
}

impl FilmoSource {
    const BASE: &'static str = "https://filmo.to";

    fn new() -> Self {
        FilmoSource {
            total_pages: Mutex::new(None),
            letter_starts: Mutex::new(HashMap::new()),
        }
    }

    fn trim(url: &str) -> String {
        let slug = url
            .split_once("/movies/")
            .map(|(_, r)| r)
            .unwrap_or("")
            .trim_matches('/')
            .split('/')
            .next()
            .unwrap_or("")
            .split('?')
            .next()
            .unwrap_or("");
        format!("{}/movies/{}", Self::BASE, slug)
    }

    fn cards(&self, root: &ElementRef) -> Vec<Card> {
        scrape::parse_cards(
            root,
            Self::BASE,
            "/movies/",
            SourceId::FILMO,
            Kind::MOVIE,
            &Self::trim,
        )
    }

    // Eine Überschrift der Seite nennt eigene Marken. Die App zeigt keinen Seitennamen.
    fn neutral(name: &str) -> String {
        let lower = name.to_lowercase();
        if lower.contains("filmo") || lower.contains("netflix") {
            "Neu bei uns".to_string()
        } else {
            name.to_string()
        }
    }

    fn letter_key(title: &str) -> char {
        let clean: String = title
            .trim()
            .nfd()
            .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
            .collect();
        let first = clean
            .chars()
            .next()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .unwrap_or(' ');
        if first.is_ascii_lowercase() {
            first
        } else {
            ' '
        }
    }

    fn matches_letter(title: &str, letter: &str) -> bool {
        if letter == "0-9" {
            Self::letter_key(title) == ' '
        } else {
            Self::letter_key(title) == letter.to_lowercase().chars().next().unwrap_or(' ')
        }
    }

    fn sorted_page(&self, net: &Net, page: u32) -> AppResult<Vec<Card>> {
        let doc = net.doc(
            &format!("{}/movies?sort=title_asc&page={}", Self::BASE, page),
            None,
        )?;
        Ok(self.cards(&doc.root_element()))
    }

    fn total_sorted_pages(&self, net: &Net) -> AppResult<u32> {
        if let Some(cached) = *self.total_pages.lock().unwrap() {
            return Ok(cached);
        }
        let doc = net.doc(&format!("{}/movies?sort=title_asc", Self::BASE), None)?;
        let page_re = Regex::new(r"[?&]page=(\d+)").unwrap();
        let max = doc
            .select(&sel(r#"a[href*="page="]"#))
            .filter_map(|a| {
                page_re
                    .captures(&attr_of(&a, "href"))
                    .and_then(|c| c.get(1))
                    .and_then(|m| m.as_str().parse::<u32>().ok())
            })
            .max()
            .unwrap_or(1);
        *self.total_pages.lock().unwrap() = Some(max);
        Ok(max)
    }

    fn letter_start(&self, net: &Net, letter: &str) -> AppResult<u32> {
        if letter == "0-9" {
            return Ok(1);
        }
        if let Some(&cached) = self.letter_starts.lock().unwrap().get(letter) {
            return Ok(cached);
        }
        let target = letter.to_lowercase().chars().next().unwrap_or(' ');
        let mut lo = 1u32;
        let mut hi = self.total_sorted_pages(net)?;
        while lo < hi {
            let mid = (lo + hi) / 2;
            let page = self.sorted_page(net, mid)?;
            let keys: Vec<char> = page.iter().map(|c| Self::letter_key(&c.title)).collect();
            // Die Liste ist sortiert. Ein kleiner Titel ganz am Ende würde den
            // letzten Schlüssel stören, deshalb zählt er dann als erster.
            let key = match (keys.first(), keys.last()) {
                (None, _) => ' ',
                (Some(first), Some(last)) if first > last => *first,
                (_, Some(last)) => *last,
                _ => ' ',
            };
            if key < target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        self.letter_starts
            .lock()
            .unwrap()
            .insert(letter.to_string(), lo);
        Ok(lo)
    }

    fn fallback_genres() -> Vec<Genre> {
        vec![
            ("Action", "action"),
            ("Abenteuer", "adventure"),
            ("Animation", "animation"),
            ("Komödie", "comedy"),
            ("Krimi", "crime"),
            ("Drama", "drama"),
            ("Fantasy", "fantasy"),
            ("Horror", "horror"),
            ("Mystery", "mystery"),
            ("Science Fiction", "science-fiction"),
            ("Thriller", "thriller"),
        ]
        .into_iter()
        .map(|(n, s)| Genre {
            name: n.into(),
            slug: s.into(),
        })
        .collect()
    }

    fn field(&self, doc: &Html, label: &str) -> Option<String> {
        let lower_label = label.to_lowercase();
        for dt in doc.select(&sel("dt")) {
            if !text_of(&dt).to_lowercase().contains(&lower_label) {
                continue;
            }
            let Some(dd) = scrape::next_element_sibling(&dt) else {
                continue;
            };
            let text = text_of(&dd);
            if !text.is_empty() {
                return Some(text);
            }
            return None;
        }
        None
    }

    fn field_links(&self, doc: &Html, label: &str) -> Vec<String> {
        let lower_label = label.to_lowercase();
        for dt in doc.select(&sel("dt")) {
            if !text_of(&dt).to_lowercase().contains(&lower_label) {
                continue;
            }
            let Some(dd) = scrape::next_element_sibling(&dt) else {
                continue;
            };
            let links: Vec<String> = dd
                .select(&sel("a"))
                .map(|a| text_of(&a))
                .filter(|t| !t.is_empty())
                .collect();
            if !links.is_empty() {
                return links;
            }
            return text_of(&dd)
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        Vec::new()
    }
}

impl ContentSource for FilmoSource {
    fn id(&self) -> SourceId {
        SourceId::FILMO
    }
    fn kind(&self) -> Kind {
        Kind::MOVIE
    }
    fn base(&self) -> &'static str {
        Self::BASE
    }

    fn popular(&self, net: &Net) -> AppResult<Vec<Card>> {
        let doc = net.doc(&format!("{}/popular", Self::BASE), None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn popular_rows(&self, net: &Net) -> AppResult<Vec<PopularRow>> {
        let doc = net.doc(&format!("{}/popular", Self::BASE), None)?;
        let rows = scrape::rows(
            &doc.root_element(),
            "div.video-row",
            "h3",
            &|block| self.cards(block),
            &|block| {
                first(block, r#"a[href*="/collections/"]"#)
                    .and_then(|a| Net::absolute(Self::BASE, Some(&attr_of(&a, "href"))))
            },
        );
        Ok(rows
            .into_iter()
            .map(|r| PopularRow {
                name: Self::neutral(&r.name),
                cards: r.cards,
                more_url: r.more_url,
            })
            .collect())
    }

    fn popular_page(&self, net: &Net, row: &PopularRow, page: u32) -> AppResult<Vec<Card>> {
        let Some(url) = row.more_url.as_deref() else {
            return Ok(Vec::new());
        };
        let doc = net.doc(&scrape::with_page(url, page), None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn catalog(&self, net: &Net, page: u32) -> AppResult<Vec<Card>> {
        let doc = net.doc(
            &format!("{}/movies?page={}", Self::BASE, page.max(1)),
            None,
        )?;
        Ok(self.cards(&doc.root_element()))
    }

    // Die Buchstabenseiten der Seite mischen Titel aller Buchstaben. Der nach
    // Titel sortierte Katalog ist sauber, deshalb wird die Buchstabenliste hier
    // daraus geschnitten.
    fn by_letter(&self, net: &Net, letter: &str, page: u32) -> AppResult<Vec<Card>> {
        let p = page.max(1);
        let start = self.letter_start(net, letter)?;
        let actual = start + p - 1;
        if actual > self.total_sorted_pages(net)? {
            return Ok(Vec::new());
        }
        let found: Vec<Card> = self
            .sorted_page(net, actual)?
            .into_iter()
            .filter(|c| Self::matches_letter(&c.title, letter))
            .collect();
        // Die erste Seite kann mit Titeln des Buchstabens davor beginnen. Ab der
        // zweiten Seite heißt ein leeres Ergebnis: Der Buchstabe ist fertig.
        if p > 1 && found.is_empty() {
            return Ok(Vec::new());
        }
        Ok(found)
    }

    fn genres(&self, net: &Net) -> AppResult<Vec<Genre>> {
        let doc = net.doc(&format!("{}/genres", Self::BASE), None)?;
        let list = scrape::genres(&doc, Self::BASE, "/genres/");
        Ok(if list.is_empty() {
            Self::fallback_genres()
        } else {
            list
        })
    }

    fn by_genre(&self, net: &Net, slug: &str, page: u32) -> AppResult<Vec<Card>> {
        let p = page.max(1);
        let url = if p == 1 {
            format!("{}/genres/{}", Self::BASE, slug)
        } else {
            format!("{}/genres/{}?page={}", Self::BASE, slug, p)
        };
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn search(&self, net: &Net, query: &str) -> AppResult<Vec<Card>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let url = format!(
            "{}/search?q={}",
            Self::BASE,
            urlencoding::encode(query.trim())
        );
        let doc = net.doc(&url, None)?;
        Ok(self.cards(&doc.root_element()))
    }

    fn details(&self, net: &Net, url: &str) -> AppResult<Details> {
        let doc = net.doc(url, None)?;
        let root = doc.root_element();
        let title = first_text(&doc, "h1").unwrap_or_default();
        let synopsis = first_text_in(&root, "p.movie-detail-synopsis")
            .or_else(|| meta_content(&doc, r#"meta[name="description"]"#));
        let poster = meta_content(&doc, r#"meta[property="og:image"]"#);
        let year = self.field(&doc, "Erscheinungsdatum").and_then(|it| {
            Regex::new(r"(19|20)\d{2}")
                .ok()
                .and_then(|re| re.find(&it))
                .map(|m| m.as_str().to_string())
        });
        let runtime = self.field(&doc, "Laufzeit").map(|s| s.trim().to_string());
        let genres = self.field_links(&doc, "Genres");
        let trimmed = Self::trim(url);
        let fallback_title = trimmed.rsplit('/').next().unwrap_or("").to_string();

        Ok(Details {
            title: if title.is_empty() {
                fallback_title
            } else {
                title
            },
            url: trimmed.clone(),
            source: SourceId::FILMO,
            kind: Kind::MOVIE,
            poster: poster.and_then(|p| Net::absolute(Self::BASE, Some(&p))),
            backdrop: None,
            description: synopsis,
            year,
            genres,
            rating: None,
            extra: runtime,
            seasons: vec![Season {
                label: "Film".into(),
                url: trimmed,
                number: Some(1),
            }],
            single: true,
        })
    }

    fn episodes(&self, net: &Net, season_url: &str) -> AppResult<Vec<Episode>> {
        let details = self.details(net, season_url)?;
        Ok(vec![Episode {
            title: details.title,
            url: details.url,
            number: 1,
            season: 0,
            is_movie: true,
        }])
    }

    fn hosters(&self, net: &Net, page_url: &str) -> AppResult<Vec<Hoster>> {
        let doc = net.doc(page_url, None)?;
        let csrf = meta_attr(&doc, r#"meta[name="csrf-token"]"#, "content").unwrap_or_default();
        let mut out: Vec<Hoster> = Vec::new();
        for row in doc.select(&sel("div.provider-row")) {
            let lang = first(&row, ".provider-row__lang")
                .map(|e| text_of(&e))
                .unwrap_or_default();
            let lang_lower = lang.to_lowercase();
            let label = if lang_lower.contains("deutsch") {
                "Deutsch".to_string()
            } else if lang_lower.contains("english") {
                "Englisch".to_string()
            } else if lang.trim().is_empty() {
                "Deutsch".to_string()
            } else {
                lang.trim().to_string()
            };
            for chip in row.select(&sel("[data-provider-chip]")) {
                let mut name = attr_of(&chip, "aria-label").trim().to_string();
                if name.is_empty() {
                    name = text_of(&chip);
                }
                let token = attr_of(&chip, "data-p").trim().to_string();
                if name.is_empty() || token.is_empty() {
                    continue;
                }
                if out
                    .iter()
                    .any(|h| h.track_label == label && h.name == name)
                {
                    continue;
                }
                out.push(Hoster {
                    name,
                    track_label: label.clone(),
                    url: format!("{token}|{csrf}"),
                });
            }
        }
        Ok(out)
    }

    fn resolve(&self, net: &Net, hoster: &Hoster, page_url: &str) -> AppResult<Stream> {
        let token = hoster.url.split('|').next().unwrap_or("");
        let csrf = hoster.url.split_once('|').map(|(_, r)| r).unwrap_or("");
        let body = serde_json::json!({ "p": token }).to_string();
        let json = net.post_json(
            &format!("{}/n", Self::BASE),
            &body,
            Some(page_url),
            Some(csrf),
        )?;
        let x = Regex::new(r#""x"\s*:\s*"([^"]+)""#)
            .ok()
            .and_then(|re| re.captures(&json))
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| AppError::msg("Kein Abspiel-Link auf dieser Seite."))?;
        let (target, _) = net.follow(&format!("{}/n/{}", Self::BASE, x), Some(page_url))?;
        if target.contains("filmo.to") {
            return Err(AppError::msg("Die Weiterleitung hat nicht geklappt."));
        }
        extractors::resolve(net, &hoster.name, &target, Some(page_url))
    }
}
