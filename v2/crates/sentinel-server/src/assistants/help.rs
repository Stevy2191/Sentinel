//! The Help articles that come with Sentinel, for assistants. They are put
//! into the program when it is built (`build.rs`), from `v2/help`.

include!(concat!(env!("OUT_DIR"), "/help_articles.rs"));

/// An article that fits a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Its name.
    pub slug: &'static str,
    /// Its title.
    pub title: &'static str,
    /// The line that fits best.
    pub line: String,
}

/// The title: the first line, without the `#`.
fn title(body: &'static str) -> &'static str {
    body.lines()
        .next()
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim()
}

/// An article's Markdown.
pub fn article(slug: &str) -> Option<&'static str> {
    ARTICLES.iter().find(|(s, _)| *s == slug).map(|(_, body)| *body)
}

/// The words of a search, without the small ones.
pub(super) fn words(text: &str) -> Vec<String> {
    let small = [
        "the", "and", "for", "how", "with", "from", "into", "what", "does", "can",
    ];
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1 && !small.contains(w))
        // "hosts" should find "host".
        .map(|w| {
            w.strip_suffix('s')
                .filter(|w| w.len() > 2)
                .unwrap_or(w)
                .to_owned()
        })
        .collect()
}

/// The articles that fit best.
pub fn search(text: &str, most: usize) -> Vec<Hit> {
    let words = words(text);
    let count = |line: &str| {
        let line = line.to_lowercase();
        words.iter().filter(|w| line.contains(w.as_str())).count()
    };
    let mut hits: Vec<(usize, Hit)> = ARTICLES
        .iter()
        .filter_map(|(slug, body)| {
            let title = title(body);
            let mut score = 20 * (count(title) + count(&slug.replace('-', " ")));
            let mut best = (0, "");
            for line in body.lines().skip(1) {
                let n = count(line);
                score += if line.starts_with('#') { 6 * n } else { n * n };
                if n > best.0 {
                    best = (n, line);
                }
            }
            // All the words somewhere is better than one of them often.
            let everywhere = words
                .iter()
                .filter(|w| body.to_lowercase().contains(w.as_str()))
                .count();
            (everywhere > 0 && score > 0).then(|| {
                (
                    score.min(200) + 100 * everywhere,
                    Hit {
                        slug,
                        title,
                        line: best.1.trim().to_owned(),
                    },
                )
            })
        })
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.slug.cmp(b.1.slug)));
    hits.truncate(most);
    hits.into_iter().map(|(_, h)| h).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn articles_are_found() {
        assert!(ARTICLES.len() > 90, "{}", ARTICLES.len());
        assert!(article("hosts").is_some_and(|a| a.starts_with("# ")));
        assert!(article("../CLAUDE").is_none());
        for (text, slug) in [
            ("website check keyword", "website-checks"),
            ("schedule downtime", "downtime"),
            ("wall jacks", "wall-jacks"),
            ("ping loss warning", "ping-and-port-checks"),
        ] {
            let hits = search(text, 5);
            assert!(hits.iter().any(|h| h.slug == slug), "{text}: {hits:?}");
        }
        assert!(search("the", 5).is_empty());
    }
}
