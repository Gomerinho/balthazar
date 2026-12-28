//! YahooQuotePageParser: the logo URLs Yahoo's quote page carries for the symbol it is about.
//!
//! The page embeds its API responses as `<script type="application/json">` blocks, each a JSON
//! envelope whose `body` is the response as a JSON string. A quote object in there has `symbol`,
//! `logoUrl` (a mark for a light background) and `logoUrlDarkMode`.
//!
//! The page also lists dozens of other companies (trending tickers, "people also watch"), each
//! with its own logo URL, and the first `s.yimg.com/lg/logos/` URL in the page belongs to one of
//! them. So this never scans the page for a logo URL: it parses the JSON and only accepts the
//! object whose `symbol` is the one asked for. A layout change can make it find nothing, which it
//! reports as NotQuoted or RefusedMark, never as a missing mark; it cannot make it find the wrong
//! company.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use url::Url;

/// The only host a logo may be downloaded from. Anything else in the page is ignored.
pub const IMAGE_HOST: &str = "s.yimg.com";

/// The tag boundaries only; what is inside is handed to a JSON parser.
static JSON_SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script\b[^>]*\btype="application/json"[^>]*>(.*?)</script>"#)
        .expect("regex")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoUrls {
    pub light: Url,
    pub dark: Option<Url>,
}

/// What the page says about one symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotePage {
    /// The page quotes the symbol and carries a usable mark for it.
    Marked(LogoUrls),
    /// The page quotes the symbol without a `logoUrl`, and carries other companies' marks, so it
    /// is the layout this parser reads: Yahoo has none.
    Unmarked,
    /// The quote has a `logoUrl` this parser will not download (another host, not https): a CDN
    /// move, not a missing mark.
    RefusedMark,
    /// No quote object for the symbol, or one on a page carrying no usable mark at all: a layout
    /// this parser no longer reads, or a consent or anti-bot page served with a 200. Says nothing
    /// about whether a mark exists.
    NotQuoted,
}

pub fn read(html: &str, symbol: &str) -> QuotePage {
    let mut scan = Scan {
        symbol,
        mark: None,
        mark_refused: false,
        quoted_without_mark: false,
        page_has_a_mark: false,
    };
    for block in JSON_SCRIPT.captures_iter(html) {
        let Some(root) = parse(&block[1]) else {
            continue;
        };
        scan.visit(&root);
        if scan.mark.is_none()
            && let Some(body) = root.get("body").and_then(Value::as_str).and_then(parse)
        {
            scan.visit(&body);
        }
        if let Some(mark) = scan.mark.take() {
            return QuotePage::Marked(mark);
        }
    }
    scan.verdict()
}

/// What the whole page has said so far about the symbol, and whether it carries any mark.
struct Scan<'a> {
    symbol: &'a str,
    mark: Option<LogoUrls>,
    mark_refused: bool,
    quoted_without_mark: bool,
    page_has_a_mark: bool,
}

impl Scan<'_> {
    fn visit(&mut self, root: &Value) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match node {
                Value::Object(fields) => {
                    let raw = fields.get("logoUrl").and_then(Value::as_str);
                    let light = raw.and_then(image_url);
                    self.page_has_a_mark |= light.is_some();
                    let about_the_symbol = fields
                        .get("symbol")
                        .and_then(Value::as_str)
                        .is_some_and(|symbol| symbol.eq_ignore_ascii_case(self.symbol));
                    if about_the_symbol {
                        if let Some(light) = light {
                            let dark = fields
                                .get("logoUrlDarkMode")
                                .and_then(Value::as_str)
                                .and_then(image_url);
                            self.mark = Some(LogoUrls { light, dark });
                            return;
                        }
                        // Only a quote object counts: the page also has other objects keyed by
                        // the symbol (recommendations, news) that never carry a logo.
                        if raw.is_some_and(|raw| !raw.trim().is_empty()) {
                            self.mark_refused = true;
                        } else if fields.contains_key("quoteType") {
                            self.quoted_without_mark = true;
                        }
                    }
                    stack.extend(fields.values());
                }
                Value::Array(items) => stack.extend(items),
                _ => {}
            }
        }
    }

    /// A missing mark is only believed on a page that carries other companies' marks, which
    /// Yahoo's quote pages always do: without one, the field was renamed or moved and every
    /// symbol would look unmarked.
    fn verdict(&self) -> QuotePage {
        if self.mark_refused {
            QuotePage::RefusedMark
        } else if self.quoted_without_mark && self.page_has_a_mark {
            QuotePage::Unmarked
        } else {
            QuotePage::NotQuoted
        }
    }
}

/// An https URL on IMAGE_HOST, or None. The page is untrusted input.
pub fn image_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim()).ok()?;
    let on_the_image_host = url.scheme() == "https"
        && url.host_str() == Some(IMAGE_HOST)
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none();
    on_the_image_host.then_some(url)
}

fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok()
}
