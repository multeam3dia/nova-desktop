//! Macht aus einem Hoster-Einbettungslink einen direkten HLS- oder MP4-Link.
//!
//! Fast jede Seite ist reines HTML mit einem kleinen Verschlüsselungsschritt.
//! Deshalb läuft das Dekodieren hier und nicht in einem Browser.

use std::collections::BTreeMap;

use base64::Engine;
use regex::Regex;
use serde_json::Value;

use crate::core::errors::{AppError, AppResult};
use crate::core::models::Stream;
use crate::core::net::Net;

const JUNK: [&str; 7] = ["@$", "^^", "~@", "%?", "*~", "!!", "#&"];

fn m3u8_regex() -> Regex {
    Regex::new(r#"https?://[^\s'"<>\\]+?\.m3u8[^'"<>\\\s]*"#).unwrap()
}

fn mp4_regex() -> Regex {
    Regex::new(r#"https?://[^\s'"<>\\]+?\.mp4[^'"<>\\\s]*"#).unwrap()
}

fn js_redirect_regex() -> Regex {
    Regex::new(
        r#"(?:window\.)?location(?:\.href)?\s*=\s*['"]([^'"]+)['"]|location\.replace\(\s*['"]([^'"]+)['"]\s*\)"#,
    )
    .unwrap()
}

/// Löst einen Hoster-Link auf und liefert den direkten Stream.
pub fn resolve(
    net: &Net,
    hoster: &str,
    embed_url: &str,
    referer: Option<&str>,
) -> AppResult<Stream> {
    let name = hoster.to_lowercase();
    let mut url = embed_url.to_string();
    let mut html = net.text(&url, referer)?;

    // Manche Hoster antworten mit einer kleinen Seite, die nur auf ihre echte
    // Einbett-Domain weiterleitet. Diese Sprünge vor dem Player-Code folgen.
    let mut hops = 0;
    while hops < 4 {
        let Some(next) = js_redirect(&html) else {
            break;
        };
        let Some(abs) = Net::absolute(&url, Some(&next)) else {
            break;
        };
        let previous = url;
        url = abs;
        html = net.text(&url, Some(&previous))?;
        hops += 1;
    }

    let source = if name.contains("voe") {
        decode_voe(&html)
    } else {
        None
    }
    .or_else(|| generic(&html));

    let Some(source) = source else {
        return Err(AppError::msg("Kein Stream gefunden."));
    };

    let playback_referer = if name.contains("voe") {
        None
    } else {
        Some(url)
    };
    Ok(Stream {
        url: source,
        referer: playback_referer,
        headers: BTreeMap::new(),
    })
}

fn js_redirect(html: &str) -> Option<String> {
    if html.chars().count() > 6000 {
        return None;
    }
    let caps = js_redirect_regex().captures(html)?;
    let candidate = caps
        .get(1)
        .or_else(|| caps.get(2))
        .map(|m| m.as_str().trim())
        .unwrap_or("");
    if candidate.is_empty() {
        None
    } else {
        Some(candidate.to_string())
    }
}

fn primitive_content(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// VOE versteckt die Playlist in einer ROT13- und Base64-Kette in einem JSON-Block.
fn decode_voe(html: &str) -> Option<String> {
    let script_re =
        Regex::new(r#"(?s)<script[^>]*type=["']application/json["'][^>]*>(.*?)</script>"#).unwrap();
    let blocks: Vec<&str> = script_re
        .captures_iter(html)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str())
        .collect();

    for block in blocks {
        let trimmed = block.trim();
        if !trimmed.starts_with('[') && !trimmed.starts_with('"') {
            continue;
        }
        let values: Vec<String> = match serde_json::from_str::<Value>(trimmed) {
            Ok(Value::Array(items)) => items.iter().filter_map(primitive_content).collect(),
            Ok(v @ Value::String(_)) => primitive_content(&v).into_iter().collect(),
            _ => Vec::new(),
        };
        for value in values {
            let Some(json) = voe_decode(&value) else {
                continue;
            };
            if let Some(source) = json.get("source").and_then(primitive_content) {
                if !source.trim().is_empty() {
                    return Some(source);
                }
            }
        }
    }

    if let Some(caps) = Regex::new(r#"var\s+a168c\s*=\s*'([^']+)'"#)
        .ok()
        .and_then(|re| re.captures(html))
    {
        if let Some(m) = caps.get(1) {
            if let Some(json) = voe_decode(m.as_str()) {
                if let Some(source) = json.get("source").and_then(primitive_content) {
                    if !source.trim().is_empty() {
                        return Some(source);
                    }
                }
            }
        }
    }

    if let Some(caps) = Regex::new(r#"['"]hls['"]\s*:\s*['"]([^'"]+)['"]"#)
        .ok()
        .and_then(|re| re.captures(html))
    {
        if let Some(m) = caps.get(1) {
            return Some(m.as_str().replace("\\/", "/"));
        }
    }
    None
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let engine = base64::engine::general_purpose::STANDARD;
    engine
        .decode(s)
        .or_else(|_| {
            base64::engine::general_purpose::STANDARD_NO_PAD.decode(s)
        })
        .ok()
}

fn voe_decode(encoded: &str) -> Option<serde_json::Map<String, Value>> {
    let step1 = rot13(encoded);
    let mut step2 = step1;
    for j in JUNK {
        step2 = step2.replace(j, "_");
    }
    step2 = step2.replace('_', "");
    let step3 = String::from_utf8_lossy(&b64_decode(&step2)?).to_string();
    let step4: String = step3
        .chars()
        .map(|c| {
            let code = (c as i64 - 3).rem_euclid(65536) as u32;
            char::from_u32(code).unwrap_or(c)
        })
        .collect();
    let reversed: String = step4.chars().rev().collect();
    let step5 = String::from_utf8_lossy(&b64_decode(&reversed)?).to_string();
    match serde_json::from_str::<Value>(&step5) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => char::from_u32((c as u32 - 'a' as u32 + 13) % 26 + 'a' as u32)
                .unwrap_or(c),
            'A'..='Z' => char::from_u32((c as u32 - 'A' as u32 + 13) % 26 + 'A' as u32)
                .unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// Filemoon und Verwandte packen ihren Player-Code mit einem kleinen Entpacker.
fn generic(raw_html: &str) -> Option<String> {
    let html = unpack_if_packed(raw_html).unwrap_or_else(|| raw_html.to_string());
    let cleaned = html
        .replace("\\/", "/")
        .replace("\\u0026", "&")
        .replace("&amp;", "&");

    if let Some(m) = m3u8_regex().find(&cleaned) {
        return Some(m.as_str().to_string());
    }
    if let Some(caps) = Regex::new(
        r#"["'](?:hls|file|source|src)["']\s*:\s*["']([^"']+\.m3u8[^"']*)["']"#,
    )
    .ok()
    .and_then(|re| re.captures(&cleaned))
    {
        if let Some(m) = caps.get(1) {
            return Some(m.as_str().to_string());
        }
    }
    if let Some(m) = mp4_regex().find(&cleaned) {
        return Some(m.as_str().to_string());
    }
    None
}

fn unpack_if_packed(html: &str) -> Option<String> {
    let re = Regex::new(
        r#"(?s)eval\(function\(p,a,c,k,e,[dr]\)\{.*?\}\s*\(\s*'(.*?)',\s*(\d+),\s*(\d+),\s*'(.*?)'\.split\('\|'\)"#,
    )
    .ok()?;
    let caps = re.captures(html)?;
    let payload = caps.get(1)?.as_str();
    let base: u32 = caps.get(2)?.as_str().parse().ok()?;
    let words: Vec<&str> = caps.get(4)?.as_str().split('|').collect();

    let mut out = payload.to_string();
    for i in (0..words.len()).rev() {
        if words[i].is_empty() {
            continue;
        }
        let token = regex::escape(&encode(i as u32, base));
        let token_re = Regex::new(&format!(r"\b{token}\b")).ok()?;
        out = token_re
            .replace_all(&out, regex::NoExpand(words[i]))
            .to_string();
    }
    Some(out)
}

fn encode(mut index: u32, base: u32) -> String {
    if base < 2 || base > 62 {
        return index.to_string();
    }
    let digits: Vec<char> = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
        .chars()
        .collect();
    let mut out = String::new();
    loop {
        out.push(digits[(index % base) as usize]);
        index /= base;
        if index == 0 {
            break;
        }
    }
    out.chars().rev().collect()
}
