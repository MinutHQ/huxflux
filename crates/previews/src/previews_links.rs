//! Servers write their own address into pages. A browser would leave the preview there, so it is replaced on the way.

use crate::previews_network::Address;

const HOSTS: [&str; 4] = ["localhost", "127.0.0.1", "0.0.0.0", "[::1]"];

struct Pattern {
    from: Vec<u8>,
    to: Vec<u8>,
}

/// Works on a text in pieces, and holds back only what can be the beginning of an address.
pub(crate) struct Links {
    /// Longest first.
    patterns: Vec<Pattern>,
    held: Vec<u8>,
}

impl Links {
    /// Only addresses with this very port are replaced. The preview leads nowhere else.
    pub(crate) fn new(port: u16, own: &Address) -> Self {
        let own = own.authority();
        let mut patterns = Vec::new();
        for (scheme, becomes) in
            [("https:", "http:"), ("http:", "http:"), ("wss:", "ws:"), ("ws:", "ws:"), ("", "")]
        {
            // The second is how some write it into JSON.
            for slashes in ["//", r"\/\/"] {
                for host in HOSTS {
                    patterns.push(Pattern {
                        from: format!("{scheme}{slashes}{host}:{port}").into(),
                        to: format!("{becomes}{slashes}{own}").into(),
                    });
                }
            }
        }
        patterns.sort_by_key(|pattern| std::cmp::Reverse(pattern.from.len()));
        Self { patterns, held: Vec::new() }
    }

    pub(crate) fn push(&mut self, part: &[u8]) -> Vec<u8> {
        self.held.extend_from_slice(part);
        self.take(false)
    }

    /// Nothing comes any more.
    pub(crate) fn finish(&mut self) -> Vec<u8> {
        self.take(true)
    }

    fn take(&mut self, is_last: bool) -> Vec<u8> {
        let text = std::mem::take(&mut self.held);
        let mut done = Vec::with_capacity(text.len());
        let mut rest = text.as_slice();
        while let Some(at) = rest.iter().position(|byte| b"hw/\\".contains(byte)) {
            let (before, from_here) = rest.split_at(at);
            done.extend_from_slice(before);
            rest = from_here;
            let found = self.patterns.iter().find(|pattern| rest.starts_with(&pattern.from));
            let after = found.map(|pattern| (pattern, rest.get(pattern.from.len()..).unwrap_or_default()));
            match after {
                // Port 3000 is also how 30001 begins.
                Some((_, [])) if !is_last => break,
                Some((pattern, after)) if !after.first().is_some_and(u8::is_ascii_digit) => {
                    done.extend_from_slice(&pattern.to);
                    rest = after;
                }
                _ if !is_last && self.patterns.iter().any(|pattern| pattern.from.starts_with(rest)) => break,
                _ => {
                    let (one, after) = rest.split_at(1);
                    done.extend_from_slice(one);
                    rest = after;
                }
            }
        }
        if rest.first().is_some_and(|byte| b"hw/\\".contains(byte)) {
            self.held = rest.to_vec();
        } else {
            done.extend_from_slice(rest);
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links() -> Links {
        Links::new(3000, &Address { host: "p1.localhost".into(), port: 5000 })
    }

    /// In pieces of every size, because a server decides where they end.
    fn changed(text: &str) -> String {
        let whole = |size: usize| {
            let mut links = links();
            let mut all: Vec<u8> = text.as_bytes().chunks(size).flat_map(|part| links.push(part)).collect();
            all.extend(links.finish());
            String::from_utf8(all).unwrap()
        };
        let first = whole(text.len());
        for size in 1..text.len() {
            assert_eq!(whole(size), first, "in pieces of {size}");
        }
        first
    }

    #[test]
    fn its_own_address_becomes_the_one_of_the_preview() {
        for (from, to) in [
            (r#"<a href="http://localhost:3000/a">"#, r#"<a href="http://p1.localhost:5000/a">"#),
            ("https://127.0.0.1:3000", "http://p1.localhost:5000"),
            ("new WebSocket('wss://localhost:3000/hmr')", "new WebSocket('ws://p1.localhost:5000/hmr')"),
            ("ws://[::1]:3000", "ws://p1.localhost:5000"),
            (r"http:\/\/0.0.0.0:3000\/a", r"http:\/\/p1.localhost:5000\/a"),
            ("src=//localhost:3000/x", "src=//p1.localhost:5000/x"),
            (
                "hhttp://localhost:3000http://localhost:3000",
                "hhttp://p1.localhost:5000http://p1.localhost:5000",
            ),
            ("é http://localhost:3000 é", "é http://p1.localhost:5000 é"),
        ] {
            assert_eq!(changed(from), to);
        }
    }

    #[test]
    fn everything_else_stays_as_it_is() {
        for text in [
            "http://localhost:30001/",
            "http://localhost:3001/ http://localhost/ http",
            "http://my.localhost:3000/ http://localhost.evil.dev:3000",
            "localhost:3000 is where it runs",
            "https://example.com:3000/ww//hh\\/\\/",
        ] {
            assert_eq!(changed(text), text);
        }
    }

    #[test]
    fn nothing_waits_that_can_go_already() {
        let mut links = links();
        assert_eq!(links.push(b"data: hello\n\n"), b"data: hello\n\n");
        assert_eq!(links.push(b"data: http://loc"), b"data: ");
        assert_eq!(links.push(b"al\n\n"), b"http://local\n\n");
    }
}
