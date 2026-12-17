//! Die letzten paar Suchbegriffe. Neueste zuerst, keine Doppelten.

pub const MAX: usize = 5;

pub fn add(existing: Vec<String>, text: &str) -> Vec<String> {
    let clean = text.trim();
    if clean.is_empty() {
        return existing;
    }
    let lower = clean.to_lowercase();
    let mut out = vec![clean.to_string()];
    out.extend(
        existing
            .into_iter()
            .filter(|it| it.to_lowercase() != lower),
    );
    out.truncate(MAX);
    out
}

/// Reinigt die gespeicherte Liste (trimmen, leere raus, höchstens fünf).
pub fn decode(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(MAX)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_comes_first() {
        let list = add(vec!["One Piece".into()], "Naruto");
        assert_eq!(list, vec!["Naruto", "One Piece"]);
    }

    #[test]
    fn same_term_moves_to_top() {
        let list = add(vec!["Naruto".into(), "One Piece".into()], "naruto");
        assert_eq!(list, vec!["naruto", "One Piece"]);
    }

    #[test]
    fn keeps_only_five() {
        let mut list = Vec::new();
        for i in 1..=8 {
            list = add(list, &format!("Suche {i}"));
        }
        assert_eq!(list.len(), MAX);
        assert_eq!(list.first().map(String::as_str), Some("Suche 8"));
        assert_eq!(list.last().map(String::as_str), Some("Suche 4"));
    }

    #[test]
    fn ignores_blank_input() {
        let list = vec!["Naruto".to_string()];
        assert_eq!(add(list.clone(), "   "), list);
        assert_eq!(add(list, "  Naruto  "), vec!["Naruto"]);
    }
}
