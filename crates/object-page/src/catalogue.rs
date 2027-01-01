//! Shared by the static page builder and filtered results in the browser.
use crate::link::plain;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

pub const PAGE_SIZE: usize = 24;

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn number(n: usize) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        format!("{},{:03}", number(n / 1000), n % 1000)
    }
}

/// The search index omits model URLs and viewer markup. Its order also
/// supplies the stable lookup key within this version of the site's assets.
#[derive(Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub place: String,
    pub location: String,
    pub link: String,
    pub picture: String,
    pub keywords: String,
}

#[derive(Serialize, Deserialize)]
pub struct Detail {
    pub model: String,
    pub facts: String,
}

impl Card {
    pub fn html(&self, index: usize, assets: &str) -> String {
        let id = escape(&self.id);
        let link = escape(&self.link);
        let anchor = id.replace('%', "%25");
        let (place, name, location, picture) =
            (escape(&self.place), escape(&self.name), escape(&self.location), escape(&self.picture));
        format!(
            r##"<article class="card" id="{id}" data-place="{place}" data-index="{index}"><a class="turn-model" href="#{anchor}" aria-label="Turn {name}"><img src="{assets}objects/{picture}.png" width="480" height="320" loading="lazy" alt=""></a><h3>{name}</h3><a class="location" href="../{place}/{link}">{location}</a></article>
"##
        )
    }
}

pub fn matches(cards: &[Card], words: &str, place: &str) -> Vec<usize> {
    let query = plain(words);
    cards
        .iter()
        .enumerate()
        .filter_map(|(i, card)| {
            if !place.is_empty() && card.place != place {
                return None;
            }
            if !query.is_empty() {
                let text = plain(&format!("{} {} {}", card.name, card.location, card.keywords));
                if !query.split_whitespace().all(|word| text.contains(word)) {
                    return None;
                }
            }
            Some(i)
        })
        .collect()
}

pub fn pages(total: usize) -> usize {
    total.div_ceil(PAGE_SIZE).max(1)
}

/// All HTML pages sit beside index.html so relative asset and map links
/// stay the same when the user searches, goes back or shares a page.
pub fn path(page: usize) -> String {
    if page == 1 {
        "./".into()
    } else {
        format!("{page}.html")
    }
}

pub struct Page {
    pub title: String,
    pub cards: String,
    pub count: String,
    pub pager: String,
}

pub fn render(cards: &[Card], results: &[usize], page: usize, assets: &str, query: &str) -> Page {
    let total = results.len();
    let last = pages(total);
    let page = page.clamp(1, last);
    let first = (page - 1) * PAGE_SIZE;
    let end = (first + PAGE_SIZE).min(total);
    let count = match total {
        0 => "Nothing found".to_owned(),
        1 => "1 object".to_owned(),
        _ if last == 1 => format!("{total} objects"),
        _ => format!("{}–{} of {} objects", number(first + 1), number(end), number(total)),
    };
    let cards = results[first..end].iter().map(|&i| cards[i].html(i, assets)).collect();
    let noun = if total == 1 { "object" } else { "objects" };
    let title = format!("{} {noun} in 3D – Page {page} – many.town", number(total));
    Page { title, cards, count, pager: pager(page, last, query) }
}

fn pager(page: usize, last: usize, query: &str) -> String {
    if last == 1 {
        return String::new();
    }
    let href = |n| format!("{}{}", path(n), escape(query));
    let step = |n, label, rel| {
        if n == 0 || n > last {
            format!(r#"<span aria-disabled="true">{label}</span>"#)
        } else {
            format!(r#"<a rel="{rel}" href="{}">{label}</a>"#, href(n))
        }
    };
    let mut html = step(page - 1, "← Previous", "prev");
    let _ = write!(html, r#"<span class="page-info">Page {page} of {last}</span><span class="numbers">"#);
    let mut previous = 0;
    for n in (1..=last).filter(|&n| n == 1 || n == last || n.abs_diff(page) <= 1) {
        if n > previous + 1 {
            html.push_str(r#"<span aria-hidden="true">…</span>"#);
        }
        if n == page {
            let _ = write!(html, r#"<span aria-current="page" aria-label="Page {n}">{n}</span>"#);
        } else {
            let _ = write!(html, r#"<a href="{}" aria-label="Page {n}">{n}</a>"#, href(n));
        }
        previous = n;
    }
    html.push_str("</span>");
    html + &step(page + 1, "Next →", "next")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue(n: usize) -> Vec<Card> {
        (0..n)
            .map(|i| Card {
                id: format!("city/landmark-{i}"),
                picture: format!("picture-{i}"),
                name: format!("Monument {i}"),
                place: "city".into(),
                location: "City, 1.00000, 2.00000".into(),
                link: "#1,2,3".into(),
                keywords: "tower".into(),
            })
            .collect()
    }

    #[test]
    fn each_page_only_contains_its_own_cards() {
        let cards = catalogue(1551);
        let all = matches(&cards, "", "");
        assert_eq!(pages(all.len()), 65);
        let first = render(&cards, &all, 1, "../assets/", "");
        assert_eq!(first.count, "1–24 of 1,551 objects");
        assert!(first.pager.contains(r#"rel="next" href="2.html""#));
        assert!(!first.pager.contains(r#"rel="prev""#));
        assert!(!first.cards.contains("picture-24.png"));
        assert!(first.cards.contains("../assets/objects/picture-23.png"));
        let mut seen = Vec::new();
        for n in 1..=65 {
            let page = render(&cards, &all, n, "", "");
            assert_eq!(page.cards.matches("<img ").count(), if n == 65 { 15 } else { 24 });
            for value in page.cards.split("data-index=\"").skip(1) {
                seen.push(value.split('"').next().unwrap().parse::<usize>().unwrap());
            }
        }
        assert_eq!(seen, all);
        let last = render(&cards, &all, usize::MAX, "", "");
        assert_eq!(last.count, "1,537–1,551 of 1,551 objects");
        assert!(last.pager.contains(r#"rel="prev" href="64.html""#));
        assert!(!last.pager.contains(r#"rel="next""#));
    }

    #[test]
    fn filter_before_paging_and_keep_global_detail_indices() {
        let mut cards = catalogue(100);
        for card in cards.iter_mut().skip(1).step_by(2) {
            card.location = "Zürich".into();
            card.place = "zurich".into();
        }
        let found = matches(&cards, "TOWER zurich", "zurich");
        assert_eq!(found.len(), 50);
        let second = render(&cards, &found, 2, "", "?q=tower+zurich&place=zurich");
        assert_eq!(second.count, "25–48 of 50 objects");
        assert!(second.title.contains("Page 2"));
        assert!(second.cards.contains(r#"data-index="49""#));
        assert!(second.pager.contains(r#"href="./?q=tower+zurich&amp;place=zurich""#));
        assert!(second.pager.contains(r#"href="3.html?q=tower+zurich&amp;place=zurich""#));
        assert!(matches(&cards, "zurich", "city").is_empty());
    }

    #[test]
    fn no_redundant_navigation_for_one_or_zero_pages() {
        let cards = catalogue(PAGE_SIZE);
        for n in [0, 1, PAGE_SIZE] {
            let all: Vec<_> = (0..n).collect();
            let page = render(&cards, &all, 0, "", "");
            assert!(page.pager.is_empty());
            assert_eq!(page.cards.matches("<article ").count(), n);
            assert_eq!(
                page.count,
                match n {
                    0 => "Nothing found",
                    1 => "1 object",
                    _ => "24 objects",
                }
            );
        }
    }
}
