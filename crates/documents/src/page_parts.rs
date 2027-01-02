//! Takes a page apart into what people see and move: sections, paragraphs, pictures. Every letter of the file is in
//! exactly one part.

use crate::page_names::{BORDERS, ENDS, ENDS_PARAGRAPH, FIXED, INLINE, INLINE_TOO, TEXT, UNSEEN};
use crate::page_source::{Kind, Token, is_space, is_void, tokens};

/// Deeper than any page that somebody made.
const DEEPEST: usize = 200;

/// The page as a whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Page {
    /// Up to where the visible part begins.
    pub(crate) head: String,
    pub(crate) parts: Vec<Part>,
    pub(crate) tail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// Space and comments before it. They go with it.
    pub(crate) before: String,
    pub(crate) body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Body {
    /// `close` also has the space before the end tag. It is empty if there is no end tag.
    Element {
        open: String,
        close: String,
        inside: Inside,
    },
    /// Text between elements.
    Words(String),
    Fixed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Inside {
    /// Text with what is a part of it, such as links.
    Words(String),
    Parts(Vec<Part>),
}

/// An element as it is in the source.
#[derive(Debug, Default)]
struct Element<'a> {
    name: String,
    open: &'a str,
    inside: Vec<Piece<'a>>,
    close: &'a str,
}

#[derive(Debug)]
enum Piece<'a> {
    Text(&'a str),
    Comment(&'a str),
    Fixed(String, String),
    Element(Element<'a>),
    /// An end without a start. A browser ignores it, wherever it is between two parts.
    Stray(&'a str),
}

pub(crate) fn page(source: &str) -> Page {
    let all = tokens(source);
    let (head, tail) = visible(&all);
    let text = |tokens: &[Token<'_>]| tokens.iter().map(|token| token.source).collect::<String>();
    let middle = all.get(head..tail).unwrap_or_default();
    let (parts, rest) = match elements(middle) {
        Some(pieces) => parts(&pieces),
        None => (vec![Part { before: String::new(), body: Body::Fixed(text(middle)) }], String::new()),
    };
    let tail = rest + &text(all.get(tail..).unwrap_or_default());
    Page { head: text(all.get(..head).unwrap_or_default()), parts, tail }
}

/// From which token on a page is visible, and until which.
fn visible(all: &[Token<'_>]) -> (usize, usize) {
    let body = all.iter().position(|token| token.kind == Kind::Start && token.name == "body");
    let head = body.map_or_else(|| end_of_head(all), |body| body + 1);
    let ends = |token: &Token<'_>| token.kind == Kind::End && ["body", "html"].contains(&&*token.name);
    let tail = all.iter().skip(head).position(ends).map_or(all.len(), |tail| head + tail);
    (head, tail)
}

fn end_of_head(all: &[Token<'_>]) -> usize {
    const IN_HEAD: [&str; 10] =
        ["html", "head", "title", "meta", "link", "style", "script", "base", "noscript", "template"];
    let mut end = 0;
    for (place, token) in all.iter().enumerate() {
        let belongs = match token.kind {
            Kind::Text => is_space(token.source),
            Kind::Comment | Kind::Raw => true,
            Kind::Start | Kind::End => IN_HEAD.contains(&&*token.name),
            Kind::Broken => false,
        };
        if !belongs {
            break;
        }
        // Space before the first part belongs to that.
        if token.kind != Kind::Text {
            end = place + 1;
        }
    }
    end
}

/// `None` if it is nested too deep.
fn elements<'a>(tokens: &[Token<'a>]) -> Option<Vec<Piece<'a>>> {
    let mut open = vec![Element::default()];
    let mut all = tokens.iter();
    while let Some(token) = all.next() {
        let piece = match token.kind {
            Kind::Text | Kind::Raw => Piece::Text(token.source),
            Kind::Comment => Piece::Comment(token.source),
            Kind::Broken => Piece::Fixed(String::new(), token.source.to_owned()),
            Kind::Start if FIXED.contains(&&*token.name) => fixed(token, &mut all),
            Kind::Start => {
                end_implied(&mut open, &token.name);
                let element = Element { name: token.name.clone(), open: token.source, ..Element::default() };
                if !is_void(&token.name) {
                    open.push(element);
                    if open.len() > DEEPEST {
                        return None;
                    }
                    continue;
                }
                Piece::Element(element)
            }
            Kind::End => {
                let place = open.iter().rposition(|element| element.name == token.name);
                let is_inside = |place: &usize| {
                    let within = open.iter().skip(place + 1);
                    within.take_while(|element| !BORDERS.contains(&&*element.name)).count() + place + 1
                        == open.len()
                };
                match place.filter(is_inside) {
                    Some(place) => {
                        end_until(&mut open, place + 1);
                        let mut element = open.pop()?;
                        element.close = token.source;
                        Piece::Element(element)
                    }
                    None => Piece::Stray(token.source),
                }
            }
        };
        open.last_mut()?.inside.push(piece);
    }
    end_until(&mut open, 1);
    open.pop().map(|all| all.inside)
}

/// Everything up to its end, as one piece.
fn fixed<'t, 'a: 't>(start: &Token<'a>, rest: &mut impl Iterator<Item = &'t Token<'a>>) -> Piece<'a> {
    let (mut source, mut depth) = (start.source.to_owned(), 1_usize);
    if is_void(&start.name) || (start.source.ends_with("/>") && ["svg", "math"].contains(&&*start.name)) {
        return Piece::Fixed(start.name.clone(), source);
    }
    while depth > 0 {
        // Without an end it takes everything, so it can't be in a sentence.
        let Some(token) = rest.next() else { return Piece::Fixed(String::new(), source) };
        if token.name == start.name {
            match token.kind {
                Kind::Start if !token.source.ends_with("/>") => depth += 1,
                Kind::End => depth -= 1,
                _ => {}
            }
        }
        source.push_str(token.source);
    }
    Piece::Fixed(start.name.clone(), source)
}

/// Ends those that the start of this one ends.
fn end_implied(open: &mut Vec<Element<'_>>, next: &str) {
    while let Some(place) = open.iter().enumerate().rev().find_map(|(place, element)| {
        let ends_paragraph = element.name == "p" && ENDS_PARAGRAPH.contains(&next);
        let ends = ENDS.iter().any(|(name, by)| *name == element.name && by.contains(&next));
        (ends || ends_paragraph).then_some(place)
    }) {
        // A list in a list begins again.
        let between = open.iter().skip(place + 1);
        let is_border = |element: &Element<'_>| {
            BORDERS.contains(&&*element.name) || ["ul", "ol", "dl", "menu"].contains(&&*element.name)
        };
        if between.into_iter().any(is_border) {
            return;
        }
        end_until(open, place);
    }
}

fn end_until(open: &mut Vec<Element<'_>>, length: usize) {
    while open.len() > length.max(1) {
        if let (Some(element), Some(parent)) = (open.pop(), open.last_mut()) {
            parent.inside.push(Piece::Element(element));
        }
    }
}

impl Piece<'_> {
    /// Whether it can be a part of a sentence.
    fn is_inline(&self) -> bool {
        match self {
            Self::Text(_) | Self::Comment(_) => true,
            Self::Fixed(name, _) => !name.is_empty() && name != "title",
            Self::Stray(_) => false,
            Self::Element(element) => {
                (INLINE.contains(&&*element.name) || INLINE_TOO.contains(&&*element.name))
                    && (is_void(&element.name) || !element.close.is_empty())
                    && element.inside.iter().all(Piece::is_inline)
            }
        }
    }

    /// Nobody sees a script, so it must not go with the words around it.
    fn is_in_sentence(&self) -> bool {
        self.is_inline() && !matches!(self, Self::Fixed(name, _) if UNSEEN.contains(&&**name))
    }

    fn is_text(&self) -> bool {
        matches!(self, Self::Text(text) if !is_space(text))
    }

    fn write(&self, whole: &mut String) {
        match self {
            Self::Text(text) | Self::Comment(text) | Self::Stray(text) => whole.push_str(text),
            Self::Fixed(_, source) => whole.push_str(source),
            Self::Element(element) => {
                whole.push_str(element.open);
                element.inside.iter().for_each(|piece| piece.write(whole));
                whole.push_str(element.close);
            }
        }
    }
}

/// Whether nothing in the text of a part reaches beyond it.
pub(crate) fn is_contained(words: &str) -> bool {
    elements(&tokens(words)).is_some_and(|pieces| pieces.iter().all(Piece::is_inline))
}

/// Space and comments, and nothing else.
pub(crate) fn is_trivia(source: &str) -> bool {
    let is =
        |token: &Token<'_>| token.kind == Kind::Comment || token.kind == Kind::Text && is_space(token.source);
    tokens(source).iter().all(is)
}

pub(crate) fn is_fixed(name: &str) -> bool {
    FIXED.contains(&name)
}

fn source_of(pieces: &[Piece<'_>]) -> String {
    let mut whole = String::new();
    for piece in pieces {
        piece.write(&mut whole);
    }
    whole
}

/// The parts of an element, and what is left behind the last one.
fn parts(pieces: &[Piece<'_>]) -> (Vec<Part>, String) {
    let (mut all, mut before) = (Vec::new(), String::new());
    for group in pieces.chunk_by(|one, other| one.is_in_sentence() && other.is_in_sentence()) {
        if group.iter().any(Piece::is_text) && group.iter().all(Piece::is_in_sentence) {
            let words = source_of(group);
            let start = words.len() - words.trim_ascii_start().len();
            let end = words.trim_ascii_end().len();
            before.push_str(words.get(..start).unwrap_or_default());
            let text = words.get(start..end).unwrap_or_default().to_owned();
            all.push(Part { before: std::mem::take(&mut before), body: Body::Words(text) });
            before.push_str(words.get(end..).unwrap_or_default());
            continue;
        }
        for piece in group {
            let body = match piece {
                Piece::Text(text) | Piece::Comment(text) => {
                    before.push_str(text);
                    continue;
                }
                Piece::Fixed(_, source) => Body::Fixed(source.clone()),
                Piece::Stray(source) => Body::Fixed((*source).to_owned()),
                Piece::Element(element) => part(element),
            };
            all.push(Part { before: std::mem::take(&mut before), body });
        }
    }
    (all, before)
}

fn part(element: &Element<'_>) -> Body {
    let is_words = element.inside.iter().all(Piece::is_in_sentence)
        && !is_void(&element.name)
        && (TEXT.contains(&&*element.name) || element.inside.iter().any(Piece::is_text));
    let (inside, rest) = if is_words {
        (Inside::Words(source_of(&element.inside)), String::new())
    } else {
        let (parts, rest) = parts(&element.inside);
        (Inside::Parts(parts), rest)
    };
    Body::Element { open: element.open.to_owned(), close: rest + element.close, inside }
}

impl Page {
    pub(crate) fn count(&self) -> usize {
        self.parts.iter().map(Part::count).sum()
    }
}

impl Part {
    fn count(&self) -> usize {
        1 + self.body.parts().iter().map(Self::count).sum::<usize>()
    }
}

impl Body {
    pub(crate) fn parts(&self) -> &[Part] {
        match self {
            Self::Element { inside: Inside::Parts(parts), .. } => parts,
            _ => &[],
        }
    }
}
