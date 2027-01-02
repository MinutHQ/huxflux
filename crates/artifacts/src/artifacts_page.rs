//! Finds what will be missing when a page is shown, so that its agent can put it right at once.

/// More would only repeat the first ones.
const MOST: usize = 5;

/// `has` knows the files of the artifact.
pub(crate) fn problems(html: &str, entry: &str, has: impl Fn(&str) -> bool) -> Vec<String> {
    let mut problems = Vec::new();
    for address in loaded(html) {
        let problem = if address.starts_with("data:") || address.starts_with("blob:") || address.is_empty() {
            None
        } else if address.starts_with("//") || address.contains("://") {
            Some(format!("{address} won't load, because pages have no network. Add it as a file."))
        } else if address.starts_with('/') {
            Some(format!("{address} won't load. Use an address relative to the page."))
        } else {
            let path = address.split(['?', '#']).next().unwrap_or_default();
            let is_known = path.contains('%') || resolved(entry, path).is_some_and(|path| has(&path));
            (!is_known).then(|| format!("{address} isn't among the files."))
        };
        if let Some(problem) = problem.filter(|problem| !problems.contains(problem)) {
            problems.push(problem);
        }
    }
    problems.truncate(MOST);
    problems
}

fn resolved(entry: &str, path: &str) -> Option<String> {
    let mut parts: Vec<_> = entry.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// What the page's tags load. Addresses that scripts put together aren't found.
fn loaded(html: &str) -> impl Iterator<Item = &str> {
    html.split('<').skip(1).filter_map(|rest| {
        let tag = rest.split('>').next().unwrap_or_default();
        let name = tag.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
        match name.as_str() {
            "script" | "img" | "source" | "video" | "audio" | "track" | "embed" => value(tag, "src"),
            "link" => value(tag, "href"),
            _ => None,
        }
    })
}

fn value<'a>(tag: &'a str, attribute: &str) -> Option<&'a str> {
    let at = tag.match_indices(attribute).find(|(at, _)| {
        let before = tag.get(..*at).unwrap_or_default();
        let after = tag.get(at + attribute.len()..).unwrap_or_default();
        before.ends_with(char::is_whitespace) && after.trim_start().starts_with('=')
    });
    let rest = tag.get(at?.0 + attribute.len()..)?.trim_start().strip_prefix('=')?.trim_start();
    let quoted = ['"', '\''].into_iter().find_map(|quote| rest.strip_prefix(quote)?.split(quote).next());
    Some(quoted.or_else(|| rest.split_whitespace().next())?.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(html: &str) -> Vec<String> {
        problems(html, "pages/index.html", |path| matches!(path, "pages/app.js" | "logo.png"))
    }

    #[test]
    fn an_agent_hears_what_will_be_missing() {
        assert_eq!(found("<script src='app.js?v=1'></script><img src=\"../logo.png\">"), [""; 0]);
        assert_eq!(found("<a href='https://example.com'>x</a><img src='data:image/png;base64,AA'>"), [""; 0]);
        assert_eq!(found("<IMG alt='a' src = other.png >"), ["other.png isn't among the files."]);
        assert_eq!(found("<img data-src='x.png' src='../../logo.png'>").len(), 1);
        assert!(found("<script src='https://cdn.example/a.js'>")[0].contains("no network"));
        assert!(found("<link rel=stylesheet href='//cdn.example/a.css'>")[0].contains("no network"));
        assert!(found("<script src='/app.js'>")[0].contains("relative"));
    }

    #[test]
    fn broken_pages_do_no_harm_and_the_list_stays_short() {
        for broken in ["<", "<img src", "<img src=", "<img src='", "<img \u{e9}src='a", "<<<>>", ""] {
            assert!(found(broken).len() <= 1, "{broken}");
        }
        let many = (0..100).map(|number| format!("<img src='{number}.png'>")).collect::<Vec<_>>().concat();
        assert_eq!(found(&many).len(), MOST);
        assert_eq!(found(&"<img src='a.png'>".repeat(9)).len(), 1);
    }
}
