//! What the browser shows while the user decides in an app. It has no scripts and takes no input.

use axum::{
    http::{
        HeaderName, HeaderValue, StatusCode,
        header::{
            CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY, REFRESH,
            X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::{IntoResponse, Response},
};
use huxflux_access::ConnectRequest;

pub(crate) const HEADERS: [(HeaderName, HeaderValue); 5] = [
    (CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8")),
    (CACHE_CONTROL, HeaderValue::from_static("no-store")),
    (
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'none'",
        ),
    ),
    // The address of the page is a secret.
    (REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
    (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
];

fn escaped(text: &str) -> String {
    let mut safe = String::new();
    for letter in text.chars() {
        match letter {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            _ => safe.push(letter),
        }
    }
    safe
}

fn page(status: StatusCode, title: &str, content: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=en><meta charset=utf-8>\
         <meta name=viewport content=\"width=device-width\"><title>{title}</title>\
         <style>:root{{color-scheme:light dark}}body{{font:1rem/1.5 system-ui;max-width:28rem;margin:15vh auto;\
         padding:0 1rem}}strong{{display:block;font:600 3rem ui-monospace,monospace;letter-spacing:.2em}}</style>\
         <h1>{title}</h1>{content}</html>"
    );
    (status, HEADERS, html).into_response()
}

/// Nobody has checked where a stranger wants the browser to go, so the browser stays here.
pub(crate) fn refused(why: &str) -> Response {
    page(StatusCode::BAD_REQUEST, "This can't connect", &format!("<p>{}</p>", escaped(why)))
}

/// Looks again every other second, and goes on by itself once the user has decided.
pub(crate) fn waiting(request: &ConnectRequest, code: &str) -> Response {
    let who = match &request.address {
        Some(address) => format!("It is at home at <b>{}</b>.", escaped(address)),
        None => format!("Nobody has checked who it is. It is at <b>{}</b>.", escaped(&request.returns_to)),
    };
    let text = format!(
        "<p>{} wants to start chats and work in your Huxflux. {who}</p>\
         <p>Open Huxflux, choose this request under “Needs you”, and enter this code:</p>\
         <p><strong>{code}</strong></p>\
         <p>Never give this code to anybody else. Close this page if you didn't want to connect.</p>",
        escaped(&request.name)
    );
    let mut page = page(StatusCode::OK, "Allow this in Huxflux", &text);
    page.headers_mut().insert(REFRESH, HeaderValue::from_static("2"));
    page
}

pub(crate) fn declined(back: &str) -> Response {
    let back = format!("<p>It gets no access. <a href=\"{}\">Go back</a></p>", escaped(back));
    page(StatusCode::OK, "You declined", &back)
}

pub(crate) fn over() -> Response {
    let text = "<p>You can close it. If nothing was connected, start again in the other system.</p>";
    page(StatusCode::OK, "This page has done its work", text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_change_the_page() {
        assert_eq!(escaped("<a href='x'>&\"</a>"), "&lt;a href=&#39;x&#39;&gt;&amp;&quot;&lt;/a&gt;");
    }
}
