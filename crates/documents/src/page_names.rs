//! What browsers and people expect of an element, by its name.

/// They are shown and can be moved, but what is in them stays as it is.
pub(crate) const FIXED: [&str; 22] = [
    "script", "style", "template", "noscript", "svg", "math", "iframe", "object", "embed", "canvas", "video",
    "audio", "select", "textarea", "datalist", "picture", "map", "frameset", "xmp", "noembed", "noframes",
    "title",
];
/// Of those, what nobody sees.
pub(crate) const UNSEEN: [&str; 4] = ["script", "style", "template", "noscript"];
/// They can be a part of a sentence.
pub(crate) const INLINE: [&str; 36] = [
    "a", "abbr", "b", "bdi", "bdo", "big", "br", "button", "cite", "code", "data", "del", "dfn", "em",
    "font", "i", "img", "input", "ins", "kbd", "label", "mark", "q", "ruby", "rt", "rp", "s", "samp",
    "small", "span", "strike", "strong", "sub", "sup", "time", "u",
];
/// Also inline, or unusual.
pub(crate) const INLINE_TOO: [&str; 3] = ["tt", "var", "wbr"];
/// For text, even if there is none yet.
pub(crate) const TEXT: [&str; 19] = [
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "td",
    "th",
    "dt",
    "dd",
    "pre",
    "figcaption",
    "caption",
    "summary",
    "legend",
    "a",
    "button",
];
/// They end without an end tag, when the next one begins: what ends, and what begins then.
pub(crate) const ENDS: [(&str, &[&str]); 11] = [
    ("li", &["li"]),
    ("dt", &["dt", "dd"]),
    ("dd", &["dt", "dd"]),
    ("tr", &["tr", "tbody", "tfoot", "thead"]),
    ("td", &["td", "th", "tr", "tbody", "tfoot", "thead"]),
    ("th", &["td", "th", "tr", "tbody", "tfoot", "thead"]),
    ("thead", &["tbody", "tfoot"]),
    ("tbody", &["tbody", "tfoot"]),
    ("option", &["option", "optgroup"]),
    ("colgroup", &["tr", "tbody", "thead", "tfoot"]),
    ("caption", &["tr", "tbody", "thead", "tfoot", "colgroup"]),
];
pub(crate) const ENDS_PARAGRAPH: [&str; 33] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
    "summary",
];
/// An element in one of these never ends one outside.
pub(crate) const BORDERS: [&str; 7] = ["table", "td", "th", "caption", "button", "template", "object"];
