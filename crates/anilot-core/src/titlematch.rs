//! Сопоставление названий Anixart ↔ Shikimori (порт `NormalizeForMatch`,
//! `ScoreRelease` и выбора кандидата AniSkip из оригинала).

use crate::anixart::Release;

/// Нижний регистр, только буквы и цифры.
pub fn normalize(title: &str) -> String {
    title.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Нормализованные названия релиза: оригинальное, русское, альтернативные (разделители `;/|`).
pub fn release_titles(release: &Release) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    if !release.title_original.is_empty() {
        raw.push(release.title_original.clone());
    }
    if !release.title_ru.is_empty() {
        raw.push(release.title_ru.clone());
    }
    if !release.title_alt.is_empty() {
        raw.push(release.title_alt.clone());
        for part in release.title_alt.split([';', '/', '|']) {
            if !part.trim().is_empty() {
                raw.push(part.to_string());
            }
        }
    }
    raw.iter().map(|t| normalize(t)).filter(|t| !t.is_empty()).collect()
}

/// Оценка соответствия релиза Anixart записи Shikimori. Порог принятия — 90.
pub fn score_release(release: &Release, wanted: &[String], year: i32, episodes: i32) -> i32 {
    let mut exact = false;
    let mut contains = false;
    for candidate in release_titles(release) {
        for want in wanted {
            if &candidate == want {
                exact = true;
            } else if candidate.chars().count() >= 6
                && want.chars().count() >= 6
                && (candidate.contains(want.as_str()) || want.contains(candidate.as_str()))
            {
                contains = true;
            }
        }
    }
    let mut score = if exact { 100 } else if contains { 40 } else { 0 };
    if score == 0 {
        return 0;
    }
    let release_year: i32 = release.year.trim().parse().unwrap_or(0);
    if year > 0 && release_year > 0 {
        score += if year == release_year { 30 } else { -60 };
    }
    if episodes > 0 && release.episodes_total > 0 {
        score += if release.episodes_total == episodes { 20 } else { -10 };
    }
    score
}

pub const ACCEPT_SCORE: i32 = 90;

/// Кандидат из поиска Shikimori.
#[derive(Clone, Debug)]
pub struct ShikiCandidate {
    pub id: i64,
    pub names: Vec<String>,
    pub year: i32,
    pub episodes: i32,
}

/// Выбор аниме Shikimori для запроса. Неоднозначный результат → `None`
/// («приложение не должно выбирать случайное совпадение»).
pub fn choose_shikimori_candidate(
    candidates: &[ShikiCandidate],
    query: &str,
    year: i32,
    episodes_total: i32,
) -> Option<i64> {
    let wanted = normalize(query);
    if wanted.is_empty() {
        return None;
    }
    let mut matched: Vec<&ShikiCandidate> = candidates
        .iter()
        .filter(|c| c.names.iter().any(|n| normalize(n) == wanted))
        .collect();
    if matched.is_empty() {
        return None;
    }
    if matched.len() > 1 && year > 0 {
        let by_year: Vec<&ShikiCandidate> =
            matched.iter().copied().filter(|c| c.year == year).collect();
        if !by_year.is_empty() {
            matched = by_year;
        }
    }
    if matched.len() > 1 && episodes_total > 0 {
        let by_eps: Vec<&ShikiCandidate> =
            matched.iter().copied().filter(|c| c.episodes == episodes_total).collect();
        if !by_eps.is_empty() {
            matched = by_eps;
        }
    }
    if matched.len() == 1 {
        Some(matched[0].id)
    } else {
        None
    }
}

/// Первое число из названия серии: «5 серия» → 5.
pub fn episode_number(name: &str) -> i32 {
    let digits: String = name.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(orig: &str, ru: &str, year: &str, eps: i32) -> Release {
        Release {
            title_original: orig.into(),
            title_ru: ru.into(),
            year: year.into(),
            episodes_total: eps,
            ..Default::default()
        }
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize("Sōsō no Frieren!"), "sōsōnofrieren");
        assert_eq!(normalize("Ван-Пис 2"), "ванпис2");
    }

    #[test]
    fn exact_match_with_year_and_episodes_is_accepted() {
        let r = rel("Sousou no Frieren", "Провожающая в последний путь Фрирен", "2023", 28);
        let wanted = vec![normalize("Sousou no Frieren")];
        assert!(score_release(&r, &wanted, 2023, 28) >= ACCEPT_SCORE + 50);
    }

    #[test]
    fn wrong_year_rejects_contains_match() {
        let r = rel("Naruto Shippuden", "", "2007", 500);
        let wanted = vec![normalize("Naruto Shippuden Movie")];
        assert!(score_release(&r, &wanted, 2017, 1) < ACCEPT_SCORE);
    }

    #[test]
    fn ambiguous_candidates_yield_none() {
        let a = ShikiCandidate { id: 1, names: vec!["Death Note".into()], year: 2006, episodes: 37 };
        let b = ShikiCandidate { id: 2, names: vec!["Death Note".into()], year: 2006, episodes: 37 };
        assert_eq!(choose_shikimori_candidate(&[a.clone(), b], "Death Note", 2006, 37), None);
        assert_eq!(choose_shikimori_candidate(&[a], "Death Note", 2006, 37), Some(1));
    }

    #[test]
    fn year_breaks_ties() {
        let a = ShikiCandidate { id: 1, names: vec!["Fate/Zero".into()], year: 2011, episodes: 13 };
        let b = ShikiCandidate { id: 2, names: vec!["Fate/Zero".into()], year: 2012, episodes: 13 };
        assert_eq!(choose_shikimori_candidate(&[a, b], "fate zero", 2012, 13), Some(2));
    }

    #[test]
    fn episode_numbers() {
        assert_eq!(episode_number("5 серия"), 5);
        assert_eq!(episode_number("Серия 12 (финал)"), 12);
        assert_eq!(episode_number("OVA"), 0);
    }
}
