//! Namen und Regeln für die Profile. Das erste Profil behält den alten Namen.

use std::collections::HashSet;

pub const DEFAULT: &str = "standard";
pub const MAX: usize = 6;
pub const MAX_NAME: usize = 20;

pub fn label(id: &str) -> String {
    if id == DEFAULT {
        "Standard".to_string()
    } else {
        id.to_string()
    }
}

/// Liest die gespeicherte Liste. Das Standardprofil ist immer da und steht vorn.
pub fn decode(stored: Option<&[String]>) -> Vec<String> {
    let mut clean: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in stored.unwrap_or(&[]) {
        let name = raw.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            continue;
        }
        if seen.insert(name.to_string()) {
            clean.push(name.to_string());
        }
    }
    let mut out = vec![DEFAULT.to_string()];
    out.extend(clean.into_iter().filter(|name| name != DEFAULT));
    out
}

/// Ein neuer Profilname, oder None, wenn er leer, zu lang oder schon vergeben ist.
pub fn new_name(list: &[String], raw: &str) -> Option<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return None;
    }
    if list.len() >= MAX {
        return None;
    }
    let lower = name.to_lowercase();
    if list.iter().any(|it| label(it).to_lowercase() == lower) {
        return None;
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_is_always_present() {
        assert_eq!(decode(None), vec!["standard"]);
        assert_eq!(label("standard"), "Standard");
        assert_eq!(label("Kinder"), "Kinder");
        assert_eq!(decode(Some(&["standard".into(), "Kinder".into()])), vec!["standard", "Kinder"]);
    }

    #[test]
    fn decode_keeps_default_first_and_drops_duplicates() {
        let raw = vec!["Kinder".into(), "standard".into(), "Kinder".into(), " ".into()];
        assert_eq!(decode(Some(&raw)), vec!["standard", "Kinder"]);
        assert_eq!(decode(Some(&["x".repeat(21)])), vec!["standard"]);
    }

    #[test]
    fn new_name_is_clean_and_unique() {
        let list = vec!["standard".to_string(), "Kinder".to_string()];
        assert_eq!(new_name(&list, "  Anna  "), Some("Anna".into()));
        assert_eq!(new_name(&list, "Grosse   Familie"), Some("Grosse Familie".into()));
        assert_eq!(new_name(&list, "   "), None);
        assert_eq!(new_name(&list, "kinder"), None);
        assert_eq!(new_name(&list, "Standard"), None);
        assert_eq!(new_name(&list, &"x".repeat(MAX_NAME + 1)), None);
    }

    #[test]
    fn list_is_limited() {
        let mut list = vec!["standard".to_string()];
        for n in 2..=MAX {
            let name = new_name(&list, &format!("Profil {n}"));
            assert_eq!(name, Some(format!("Profil {n}")));
            list.push(name.unwrap());
        }
        assert_eq!(new_name(&list, "Noch eins"), None);
    }
}
