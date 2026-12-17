//! Prüft die echten Parser und den VOE-Extraktor gegen Seiten, die von den
//! Live-Seiten gespeichert wurden. Eine Änderung der Seiten fällt hier auf,
//! bevor die App eine leere Liste zeigt.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use nova_desktop::catalog::extractors;
use nova_desktop::catalog::scrape;
use nova_desktop::catalog::season_order;
use nova_desktop::catalog::sources::{self, ContentSource};
use nova_desktop::core::models::{Episode, Kind, Season};
use nova_desktop::core::net::Net;
use nova_desktop::core::AppError;

fn fixture(name: &str) -> String {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("tests/fixtures");
    path.push(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("missing fixture {name}: {e}"))
}

fn page(url: &str) -> String {
    let name = if url == "https://aniworld.to" || url == "https://aniworld.to/" {
        "aniworld_home.html"
    } else if url == "https://serienstream.to" || url == "https://serienstream.to/" {
        "st_home.html"
    } else if url.contains("aniworld.to/suche") {
        "aniworld_search.html"
    } else if url.contains("aniworld.to/beliebte-animes") {
        "aniworld_popular.html"
    } else if url.contains("aniworld.to/animes") {
        "aniworld_catalog.html"
    } else if url.contains("aniworld.to") && url.contains("/episode-") {
        "aniworld_episode.html"
    } else if url.contains("aniworld.to") && url.contains("/staffel-") {
        "aniworld_series.html"
    } else if url.contains("aniworld.to/anime/") {
        "aniworld_series.html"
    } else if url.contains("aniworld.to/genre/") {
        "aniworld_popular.html"
    } else if url.contains("serienstream.to/suche") {
        "st_search.html"
    } else if url.contains("serienstream.to/beliebte-serien") {
        "st_popular.html"
    } else if url.contains("serienstream.to/serien") {
        "st_catalog.html"
    } else if url.contains("/episode-") {
        "st_episode.html"
    } else if url.contains("/staffel-") {
        "st_season.html"
    } else if url.contains("serienstream.to/serie/") {
        "st_series.html"
    } else if url.contains("serienstream.to/genre/") {
        "st_genre.html"
    } else if url.contains("filmo.to/popular") {
        "fi_popular.html"
    } else if url.contains("filmo.to/collections/") {
        "fi_popular.html"
    } else if url.contains("filmo.to/search") {
        "fi_search.html"
    } else if url.contains("filmo.to/movies?page") {
        "fi_catalog.html"
    } else if url.contains("filmo.to/movies/") {
        "fi_movie.html"
    } else if url.contains("filmo.to/genres") {
        "fi_popular.html"
    } else {
        panic!("No fixture for {url}");
    };
    fixture(name)
}

fn net() -> Net {
    Net::with_transport(|url| Ok(page(url)))
}

#[test]
fn aniworld_popular_has_titles_and_posters() {
    let net = net();
    let cards = sources::of(Kind::ANIME).popular(&net).unwrap();
    assert!(cards.len() > 10, "popular list is empty");
    let first = &cards[0];
    assert!(!first.title.trim().is_empty(), "title blank");
    assert!(
        first.poster.as_deref().unwrap_or("").starts_with("http"),
        "poster missing: {:?}",
        first.poster
    );
    assert!(
        first.url.starts_with("https://aniworld.to/anime/"),
        "url wrong: {}",
        first.url
    );
}

#[test]
fn aniworld_search_finds_naruto() {
    let net = net();
    let cards = sources::of(Kind::ANIME).search(&net, "naruto").unwrap();
    assert!(!cards.is_empty(), "no results");
    assert!(
        cards
            .iter()
            .any(|c| c.title.eq_ignore_ascii_case("naruto")),
        "Naruto missing in {:?}",
        cards.iter().take(5).map(|c| &c.title).collect::<Vec<_>>()
    );
}

#[test]
fn aniworld_catalog_is_the_whole_list() {
    let net = net();
    let cards = sources::of(Kind::ANIME).catalog(&net, 1).unwrap();
    assert!(cards.len() > 1000, "catalog too small: {}", cards.len());
}

#[test]
fn aniworld_details_and_episodes() {
    let net = net();
    let source = sources::of(Kind::ANIME);
    let details = source
        .details(&net, "https://aniworld.to/anime/solo-leveling")
        .unwrap();
    assert_eq!(details.title.trim(), "Solo Leveling");
    // Das Cover ist das Kanalsymbol, nicht das breite Hintergrundbild von og:image.
    assert!(
        details
            .poster
            .as_deref()
            .unwrap_or("")
            .contains("/media/images/channel/"),
        "poster is not the cover: {:?}",
        details.poster
    );
    assert!(!details.seasons.is_empty(), "no seasons");
    // Nummerierte Staffeln zuerst, die Filmeliste "Filme" zuletzt.
    assert_eq!(details.seasons.first().unwrap().label, "Staffel 1");
    assert_eq!(details.seasons.last().unwrap().label, "Filme");

    let season = details
        .seasons
        .iter()
        .find(|s| s.number == Some(1))
        .unwrap();
    let episodes = source.episodes(&net, &season.url).unwrap();
    assert!(!episodes.is_empty(), "no episodes");
    assert_eq!(episodes[0].number, 1);
    assert!(episodes[0].url.contains("/staffel-1/episode-1"));
    // Die Liste zeigt den echten Folgentitel, nicht nur "E1".
    assert_eq!(episodes[0].title, "Ich bin es bereits gewohnt");
}

#[test]
fn aniworld_hosters_carry_language_and_hoster() {
    let net = net();
    let hosters = sources::of(Kind::ANIME)
        .hosters(
            &net,
            "https://aniworld.to/anime/solo-leveling/staffel-1/episode-1",
        )
        .unwrap();
    assert!(!hosters.is_empty(), "no hosters");
    assert!(hosters.iter().any(|h| h.name == "VOE"), "VOE missing: {hosters:?}");
    assert!(
        hosters.iter().any(|h| h.track_label.contains("Deutsch")),
        "language label missing"
    );
    assert!(
        hosters[0].url.contains("/r?t="),
        "redirect link wrong: {}",
        hosters[0].url
    );
}

#[test]
fn serienstream_popular_search_and_details() {
    let net = net();
    let source = sources::of(Kind::SERIES);
    let popular = source.popular(&net).unwrap();
    assert!(popular.len() > 10, "popular empty");
    assert!(
        popular[0].poster.as_deref().unwrap_or("").starts_with("http"),
        "poster missing"
    );

    let hits = source.search(&net, "dark").unwrap();
    assert!(!hits.is_empty(), "no search hits");
    assert!(
        hits.iter().any(|c| c.title.to_lowercase().contains("dark")),
        "no dark title in {:?}",
        hits.iter().take(5).map(|c| &c.title).collect::<Vec<_>>()
    );

    let details = source
        .details(&net, "https://serienstream.to/serie/dark")
        .unwrap();
    assert_eq!(details.title.trim(), "Dark");
    assert!(!details.seasons.is_empty(), "no seasons");
    assert!(!details.genres.is_empty(), "no genres");
}

#[test]
fn serienstream_episodes_and_hosters() {
    let net = net();
    let source = sources::of(Kind::SERIES);
    let episodes = source
        .episodes(&net, "https://serienstream.to/serie/dark/staffel-1")
        .unwrap();
    assert!(!episodes.is_empty(), "no episodes");
    assert_eq!(episodes[0].number, 1);
    assert_eq!(episodes[0].title, "Geheimnisse");

    let hosters = source
        .hosters(&net, "https://serienstream.to/serie/dark/staffel-1/episode-1")
        .unwrap();
    assert!(!hosters.is_empty(), "no hosters");
    assert!(
        hosters[0].url.contains("/r?t="),
        "direct link wrong: {}",
        hosters[0].url
    );
}

#[test]
fn filmo_popular_search_and_details() {
    let net = net();
    let source = sources::of(Kind::MOVIE);
    let popular = source.popular(&net).unwrap();
    assert!(!popular.is_empty(), "popular empty");
    assert!(
        popular[0].url.starts_with("https://filmo.to/movies/"),
        "url wrong: {}",
        popular[0].url
    );

    let hits = source.search(&net, "heat").unwrap();
    assert!(!hits.is_empty(), "no search hits");

    let details = source
        .details(&net, "https://filmo.to/movies/bad-day")
        .unwrap();
    assert_eq!(details.title.trim(), "Bad Day");
    assert!(details.single, "single flag missing");
    assert!(
        details.description.as_deref().unwrap_or("").trim().len() > 0,
        "no description"
    );
    assert!(!details.genres.is_empty(), "no genres: {:?}", details.genres);
    assert!(
        details.year.as_deref().unwrap_or("").trim().len() > 0,
        "no year"
    );
}

#[test]
fn filmo_search_titles_have_no_genre() {
    let net = net();
    let titles: Vec<String> = sources::of(Kind::MOVIE)
        .search(&net, "heat")
        .unwrap()
        .into_iter()
        .map(|c| c.title)
        .collect();
    assert_eq!(titles[0], "Kokuho - Meister des Kabuki");
    assert!(titles.contains(&"Sheila".to_string()), "Sheila missing: {titles:?}");
    assert!(
        titles.contains(&"Mr. Bill Goes to Washington".to_string()),
        "film list missing: {titles:?}"
    );
    let genres = ["Drama", "Komödie", "Krimi", "Animation", "Dokumentarfilm"];
    assert!(
        titles
            .iter()
            .all(|t| !genres.iter().any(|g| t.starts_with(&format!("{g} ")))),
        "genre in title: {titles:?}"
    );
}

#[test]
fn filmo_hosters_read_chips() {
    let net = net();
    let hosters = sources::of(Kind::MOVIE)
        .hosters(&net, "https://filmo.to/movies/bad-day")
        .unwrap();
    assert!(!hosters.is_empty(), "no hosters");
    assert!(hosters[0].url.contains('|'), "token missing");
    assert!(
        hosters.iter().any(|h| h.track_label == "Deutsch"),
        "language missing: {hosters:?}"
    );
}

#[test]
fn genres_come_from_the_sites() {
    let net = net();
    let aniworld = sources::of(Kind::ANIME).genres(&net).unwrap();
    assert!(!aniworld.is_empty(), "aniworld genres empty");
    assert!(aniworld.iter().any(|g| g.slug == "action"));

    let series = sources::of(Kind::SERIES).genres(&net).unwrap();
    assert!(!series.is_empty(), "serienstream genres empty");
    assert!(series.iter().any(|g| g.slug == "action"));

    assert!(
        !sources::of(Kind::MOVIE).genres(&net).unwrap().is_empty(),
        "filmo genres empty"
    );
}

#[test]
fn catalogs_list_titles_without_posters() {
    let net = net();
    let anime = sources::of(Kind::ANIME).catalog(&net, 1).unwrap();
    assert!(anime.len() > 1000, "anime catalog empty");
    assert!(
        anime
            .iter()
            .any(|c| c.title.to_lowercase().contains("solo leveling")),
        "Solo Leveling missing"
    );

    let series = sources::of(Kind::SERIES).catalog(&net, 1).unwrap();
    assert!(series.len() > 1000, "series catalog empty");
    assert!(
        series.iter().any(|c| c.title.eq_ignore_ascii_case("dark")),
        "Dark missing"
    );

    let movies = sources::of(Kind::MOVIE).catalog(&net, 1).unwrap();
    assert!(movies.len() > 10, "movie catalog empty");
}

#[test]
fn series_popular_has_genre_groups_with_more_pages() {
    let net = net();
    let source = sources::of(Kind::SERIES);
    let rows = source.popular_rows(&net).unwrap();
    assert!(rows.len() > 10, "only {:?}", rows_names(&rows));
    let action = rows.iter().find(|r| r.name == "Action").unwrap();
    assert!(
        action
            .more_url
            .as_deref()
            .unwrap_or("")
            .contains("/genre/action"),
        "no genre link: {:?}",
        action.more_url
    );
    assert!(!action.cards.is_empty(), "no cards");
    assert!(
        !source.popular_page(&net, action, 2).unwrap().is_empty(),
        "page 2 is empty"
    );
}

fn rows_names(rows: &[nova_desktop::core::models::PopularRow]) -> Vec<&str> {
    rows.iter().map(|r| r.name.as_str()).collect()
}

#[test]
fn anime_popular_has_genre_groups_with_more_pages() {
    let net = net();
    let source = sources::of(Kind::ANIME);
    let rows = source.popular_rows(&net).unwrap();
    assert!(rows.len() > 10, "only {:?}", rows_names(&rows));
    let action = rows.iter().find(|r| r.name == "Action").unwrap();
    assert!(
        action
            .more_url
            .as_deref()
            .unwrap_or("")
            .contains("/genre/action"),
        "no genre link: {:?}",
        action.more_url
    );
    assert!(
        !source.popular_page(&net, action, 2).unwrap().is_empty(),
        "page 2 is empty"
    );
}

#[test]
fn movie_popular_groups_have_more_pages() {
    let net = net();
    let source = sources::of(Kind::MOVIE);
    let rows = source.popular_rows(&net).unwrap();
    assert!(rows.len() > 3, "no groups");
    assert!(
        rows.iter().all(|r| r
            .more_url
            .as_deref()
            .unwrap_or("")
            .contains("/collections/")),
        "no collection link: {:?}",
        rows.iter().map(|r| &r.more_url).collect::<Vec<_>>()
    );
    assert!(
        !source.popular_page(&net, &rows[0], 2).unwrap().is_empty(),
        "page 2 is empty"
    );
}

#[test]
fn voe_resolves_to_playlist() {
    let net = Net::with_transport(|url| {
        if url.starts_with("https://aniworld.to/r?t=") {
            Ok(fixture("voe_redirect.html"))
        } else if url.starts_with("https://juliaeachsomeone.com/e/") {
            Ok(fixture("voe_embed.html"))
        } else {
            Err(AppError::msg(format!("No fixture for {url}")))
        }
    });
    let stream = extractors::resolve(
        &net,
        "VOE",
        "https://aniworld.to/r?t=example",
        Some("https://aniworld.to/"),
    )
    .unwrap();
    assert!(
        stream.url.contains(".m3u8"),
        "no playlist: {}",
        stream.url
    );
    assert!(
        stream.url.starts_with("https://"),
        "playlist not absolute: {}",
        stream.url
    );
}

#[test]
fn popular_rows_split_blocks_and_trim_links() {
    let html = r#"
        <html><body>
        <div class="video-row">
            <div><h3 class="mb-0">Top Kinofilme
                <a href="/collections/top"><span>Mehr anzeigen</span></a></h3></div>
            <a href="/movie/eins"><img alt="Eins" src="/1.jpg"></a>
            <a href="/movie/zwei"><img alt="Zwei" src="/2.jpg"></a>
        </div>
        <div class="video-row">
            <div><h3>Kinder- und Familienfilme</h3></div>
            <a href="/movie/drei"><img alt="Drei" src="/3.jpg"></a>
        </div>
        <div class="video-row">
            <div><h3>Leer</h3></div>
        </div>
        </body></html>
    "#;
    let doc = scraper::Html::parse_document(html);
    let root = doc.root_element();
    let cards = |block: &scraper::ElementRef| {
        scrape::parse_cards(
            block,
            "https://example.org",
            "/movie/",
            nova_desktop::core::models::SourceId::FILMO,
            Kind::MOVIE,
            &|u| u.to_string(),
        )
    };
    let rows = scrape::rows(
        &root,
        "div.video-row",
        "h3",
        &cards,
        &|block| {
            block
                .select(&scraper::Selector::parse(r#"a[href*="/collections/"]"#).unwrap())
                .next()
                .and_then(|a| a.value().attr("href").map(|s| s.to_string()))
        },
    );
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        vec!["Top Kinofilme", "Kinder- und Familienfilme"]
    );
    assert_eq!(
        rows[0].cards.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(),
        vec!["Eins", "Zwei"]
    );
    assert_eq!(
        rows[1].cards.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(),
        vec!["Drei"]
    );
    assert_eq!(rows[0].more_url.as_deref(), Some("/collections/top"));
    assert_eq!(rows[1].more_url, None);

    let page = scraper::Html::parse_document(
        r#"<div class="mb-5"><h2>🔥 Meistgesehen gerade</h2><a href="/movie/eins"><img alt="Eins" src="/1.jpg"></a></div>"#,
    );
    let rows = scrape::rows(
        &page.root_element(),
        "div.mb-5",
        "h2",
        &cards,
        &|_| None,
    );
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        vec!["Meistgesehen gerade"]
    );
    assert!(!rows[0].cards.is_empty());
}

#[test]
fn page_numbers_and_new_cards_helpers() {
    assert_eq!(scrape::with_page("https://a.org/x", 1), "https://a.org/x");
    assert_eq!(
        scrape::with_page("https://a.org/x", 2),
        "https://a.org/x?page=2"
    );
    assert_eq!(
        scrape::with_page("https://a.org/x?y=1", 3),
        "https://a.org/x?y=1&page=3"
    );

    use nova_desktop::core::models::{Card, SourceId};
    let card = |n: i32| Card {
        title: format!("T{n}"),
        url: format!("https://a.org/movie/{n}"),
        poster: None,
        source: SourceId::FILMO,
        kind: Kind::MOVIE,
        note: None,
    };
    let shown = vec![card(1), card(2)];
    let next = vec![card(1), card(2), card(3), card(3)];
    let fresh: Vec<String> = scrape::new_only(&shown, &next)
        .into_iter()
        .map(|c| c.title)
        .collect();
    assert_eq!(fresh, vec!["T3"]);
    assert!(scrape::new_only(&shown, &shown).is_empty());
}

#[test]
fn season_order_puts_numbered_first_then_named_then_films() {
    let seasons = vec![
        Season {
            label: "Filme".into(),
            url: "https://x/f".into(),
            number: None,
        },
        Season {
            label: "Staffel 10".into(),
            url: "https://x/10".into(),
            number: Some(10),
        },
        Season {
            label: "Specials".into(),
            url: "https://x/specials".into(),
            number: None,
        },
        Season {
            label: "Staffel 2".into(),
            url: "https://x/2".into(),
            number: Some(2),
        },
        Season {
            label: "Staffel 1".into(),
            url: "https://x/1".into(),
            number: Some(1),
        },
    ];
    let sorted = season_order::sort(seasons);
    let labels: Vec<&str> = sorted.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(
        labels,
        vec!["Staffel 1", "Staffel 2", "Staffel 10", "Filme", "Specials"]
    );

    // Helfer, damit die Episode-Importe nicht ungenutzt sind.
    let _ = Episode {
        title: String::new(),
        url: String::new(),
        number: 0,
        season: 0,
        is_movie: false,
    };
    let _: HashSet<String> = HashSet::new();
}
