//! What to call an agent. Every name says what is being done, and is known at once.

use crate::agents_naming::NameSource;

/// Shorter than a name may be, so that it fits in a list.
pub(crate) const LONGEST: usize = 60;
const LONGEST_LINE: usize = 40;

/// Words that say nothing about the work if there is only a ticket beside them.
const FILLERS: &[&str] = &[
    "a",
    "an",
    "and",
    "at",
    "can",
    "check",
    "could",
    "do",
    "fix",
    "go",
    "handle",
    "help",
    "hey",
    "hi",
    "implement",
    "issue",
    "it",
    "look",
    "me",
    "on",
    "out",
    "please",
    "pr",
    "pull",
    "request",
    "resolve",
    "review",
    "see",
    "solve",
    "start",
    "take",
    "task",
    "the",
    "this",
    "ticket",
    "up",
    "us",
    "we",
    "with",
    "work",
    "working",
    "you",
];

enum Word<'a> {
    Plain(&'a str),
    Ticket(String),
    /// The site of any other link.
    Site(&'a str),
}

/// The name for work that begins with this message.
pub(crate) fn name_of(text: &str, files: &[&str]) -> (String, NameSource) {
    // The text of a Markdown link is kept, and `read` drops the rest.
    let text = if text.contains("](") { text.replace('[', "") } else { text.to_owned() };
    let lines = text.lines().filter(|line| !line.trim_start().starts_with("```"));
    let lines: Vec<Vec<_>> = lines.map(|line| line.split_whitespace().map(read).collect()).collect();
    let ticket = lines.iter().flatten().find_map(|word| match word {
        Word::Ticket(name) => Some(name),
        _ => None,
    });
    let says_something = |word: &Word<'_>| match word {
        Word::Plain(word) if ticket.is_some() => !is_filler(word),
        Word::Plain(word) => !bare(word).is_empty(),
        Word::Ticket(_) | Word::Site(_) => false,
    };
    if let Some(line) = lines.iter().find(|line| line.iter().any(says_something)) {
        return (shown(line), NameSource::Message);
    }
    if let Some(ticket) = ticket {
        return (format!("Ticket {ticket}"), NameSource::Ticket);
    }
    let name = lines.iter().map(|line| shown(line)).find(|name| !name.is_empty()).or_else(|| match files {
        [] => None,
        [only] => Some(cut(only)),
        [first, others @ ..] => Some(format!("{} and {} more", cut(first), others.len())),
    });
    (name.unwrap_or_else(|| "Message without words".into()), NameSource::Message)
}

/// Without marks such as those of a heading or a list at its start.
fn shown(words: &[Word<'_>]) -> String {
    let words = words.iter().map(|word| match word {
        Word::Plain(word) | Word::Site(word) => word,
        Word::Ticket(name) => name.as_str(),
    });
    let line = words.collect::<Vec<_>>().join(" ");
    let line = line.replace("**", "").replace('`', "");
    let line: String = line.chars().filter(|c| !c.is_control()).collect();
    cut(line.trim_start_matches(['#', '>', '*', '-', ' ']).trim_end())
}

fn cut(line: &str) -> String {
    if line.chars().count() <= LONGEST {
        return line.to_owned();
    }
    let start: String = line.chars().take(LONGEST).collect();
    // Not every language has spaces.
    let whole = start.rsplit_once(' ').map(|(whole, _)| whole).filter(|whole| whole.len() * 2 > start.len());
    format!("{}…", whole.unwrap_or(&start).trim_end())
}

fn read(word: &str) -> Word<'_> {
    let Some((before, rest)) = word.split_once("://") else {
        let key = bare(word);
        return if is_key(key) { Word::Ticket(key.to_owned()) } else { Word::Plain(word) };
    };
    // Such as `[Fix login](https://…)`, whose words are better than the address.
    if let Some((label, _)) = before.split_once("](") {
        return Word::Plain(label);
    }
    let address =
        rest.split(['>', ')', ']', '"', '\'', '`']).next().unwrap_or(rest).trim_end_matches(['.', ',']);
    let mut parts = address.split(['/', '?', '&', '=', '#']);
    let site = parts.next().unwrap_or_default();
    let mut last = "";
    for part in parts {
        let is_number = !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
        if is_number && ["issues", "pull", "pulls", "merge_requests", "pull-requests"].contains(&last) {
            return Word::Ticket(format!("#{part}"));
        }
        if is_key(part) {
            return Word::Ticket(part.to_owned());
        }
        last = part;
    }
    Word::Site(site.trim_start_matches("www."))
}

/// As issue trackers write it, such as `ABC-123`.
fn is_key(word: &str) -> bool {
    word.split_once('-').is_some_and(|(team, number)| {
        (2..=10).contains(&team.len())
            && team.starts_with(|c: char| c.is_ascii_uppercase())
            && team.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && (1..=6).contains(&number.len())
            && number.chars().all(|c| c.is_ascii_digit())
    })
}

fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

fn is_filler(word: &str) -> bool {
    let word = bare(word).to_lowercase();
    word.is_empty() || FILLERS.contains(&word.as_str())
}

/// The end of a line's name. Letters of every language are kept. `otherwise` is for names without any.
pub(crate) fn line_name(prefix: &str, name: &str, otherwise: &str) -> String {
    let mut line = String::new();
    for word in name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
        let word = word.to_lowercase();
        let length = line.chars().count() + word.chars().count();
        if line.is_empty() {
            line = word.chars().take(LONGEST_LINE).collect();
        } else if length < LONGEST_LINE {
            line = format!("{line}-{word}");
        } else {
            break;
        }
    }
    format!("{prefix}{}", if line.is_empty() { otherwise } else { &line })
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::check_name;

    use super::*;

    fn named(text: &str) -> (String, NameSource) {
        name_of(text, &[])
    }

    #[test]
    fn a_message_gives_the_name_that_it_starts_with() {
        for (text, name) in [
            ("Fix the login page", "Fix the login page"),
            ("\n\n## **Fix** login\nIt is broken", "Fix login"),
            ("fix this", "fix this"),
            ("```rust\nfn main() {}\n```\nWhy does this fail?", "fn main() {}"),
            ("修复登录页面的问题", "修复登录页面的问题"),
            ("إصلاح صفحة تسجيل الدخول", "إصلاح صفحة تسجيل الدخول"),
            ("👍", "👍"),
            ("Summarise https://www.example.com/a/b?c=d.", "Summarise example.com"),
            ("https://example.com/a", "example.com"),
            ("[Fix login](https://example.com/a) now", "Fix login now"),
        ] {
            assert_eq!(named(text), (name.into(), NameSource::Message), "{text}");
        }
    }

    #[test]
    fn a_link_to_a_ticket_is_not_a_name() {
        for text in [
            "https://tracker.example/acme/issue/ABC-123/fix-the-login",
            "Working on https://acme.example/browse/ABC-123",
            "Can you please take a look at <https://acme.example/board?selectedIssue=ABC-123>?",
            "ABC-123",
            "fix ABC-123.",
            "Working on\nhttps://acme.example/browse/ABC-123",
        ] {
            assert_eq!(named(text), ("Ticket ABC-123".into(), NameSource::Ticket), "{text}");
        }
        let numbered = "Review https://code.example/acme/app/pull/45/files";
        assert_eq!(named(numbered), ("Ticket #45".into(), NameSource::Ticket));
        for (text, name) in [
            ("Make login faster, see https://acme.example/browse/ABC-123", "Make login faster, see ABC-123"),
            ("https://acme.example/browse/ABC-123\nMake login faster", "Make login faster"),
        ] {
            assert_eq!(named(text), (name.into(), NameSource::Message), "{text}");
        }
    }

    #[test]
    fn long_messages_are_cut_between_words_if_there_are_any() {
        let (name, _) = named(&"word ".repeat(50));
        assert!(name.ends_with("word…") && name.chars().count() <= LONGEST, "{name}");
        let (name, _) = named(&"字".repeat(200));
        assert_eq!(name.chars().count(), LONGEST + 1);
        assert!(check_name(&name).is_ok());
    }

    #[test]
    fn files_without_text_give_their_name() {
        assert_eq!(name_of("", &["error.png"]).0, "error.png");
        assert_eq!(name_of(" ", &["a.png", "b.png", "c.png"]).0, "a.png and 2 more");
        assert_eq!(name_of("Fix this layout", &["a.png"]).0, "Fix this layout");
        assert!(check_name(&name_of("\u{200b}", &[]).0).is_ok(), "never empty");
    }

    #[test]
    fn lines_get_a_name_that_every_system_allows() {
        for (name, line) in [
            ("Fix the login page!", "x/fix-the-login-page"),
            ("  a..b / -c.lock ", "x/a-b-c-lock"),
            ("Åtgärda inloggning", "x/åtgärda-inloggning"),
            ("修复登录", "x/修复登录"),
            ("👍", "x/1a2b"),
            ("one two three four five six seven eight nine ten", "x/one-two-three-four-five-six-seven-eight"),
        ] {
            assert_eq!(line_name("x/", name, "1a2b"), line, "{name}");
        }
        assert_eq!(line_name("", &"a".repeat(90), "").len(), LONGEST_LINE);
    }
}
