use crate::archive::html::sanitize_html;
use std::error::Error;
use std::fmt;
use url::Url;

/// The typeface used by the email reading surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReaderFont {
    Serif,
    Sans,
}

/// Presentation settings for the native email reading surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EmailRenderStyle {
    pub dark_mode: bool,
    pub font: ReaderFont,
    pub font_size_px: u8,
}

impl Default for EmailRenderStyle {
    fn default() -> Self {
        Self {
            dark_mode: false,
            font: ReaderFont::Serif,
            font_size_px: 13,
        }
    }
}

/// Wry's Windows HTML-string limit is 2 MiB. Leave room for the document shell.
pub const MAX_RENDERED_MESSAGE_BYTES: usize = 1_500_000;

/// Errors while preparing content for the native reader.
#[derive(Debug)]
pub enum RenderError {
    Sanitization(email_sanitize::Error),
    MessageTooLarge { actual: usize, limit: usize },
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sanitization(error) => write!(formatter, "HTML sanitization failed: {error}"),
            Self::MessageTooLarge { actual, limit } => write!(
                formatter,
                "HTML message is too large to render ({actual} bytes; limit {limit})"
            ),
        }
    }
}

impl Error for RenderError {}

impl From<email_sanitize::Error> for RenderError {
    fn from(error: email_sanitize::Error) -> Self {
        Self::Sanitization(error)
    }
}

/// Navigation is deliberately restricted to in-page fragments and explicitly
/// delegated web/mail links. Other schemes are never loaded by the WebView.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationPolicy {
    AllowInView,
    OpenExternally,
    Block,
}

pub fn navigation_policy(url: &str) -> NavigationPolicy {
    if url == "about:blank" || url.starts_with("about:blank#") {
        return NavigationPolicy::AllowInView;
    }

    let Ok(parsed) = Url::parse(url) else {
        return NavigationPolicy::Block;
    };

    match parsed.scheme() {
        "http" | "https" | "mailto" => NavigationPolicy::OpenExternally,
        _ => NavigationPolicy::Block,
    }
}

/// Re-sanitizes the stored message fragment and wraps it in a complete,
/// deliberately restricted HTML document for Wry.
///
/// Remote resources, scripts, forms and frames are blocked by the generated
/// Content Security Policy. JavaScript is disabled in the native WebView too.
pub fn build_email_document(
    untrusted_fragment: &str,
    style: EmailRenderStyle,
) -> Result<String, RenderError> {
    if untrusted_fragment.len() > MAX_RENDERED_MESSAGE_BYTES {
        return Err(RenderError::MessageTooLarge {
            actual: untrusted_fragment.len(),
            limit: MAX_RENDERED_MESSAGE_BYTES,
        });
    }

    let sanitized = sanitize_html(untrusted_fragment)?;
    let blocked_remote_images = sanitized.blocked_remote();
    let blocked_images_notice = if blocked_remote_images > 0 {
        let image_label = if blocked_remote_images == 1 { "image" } else { "images" };
        format!(
            r#"<aside class="missive-blocked-remote" role="note"><strong>Remote images blocked</strong><p>Missive blocked {blocked_remote_images} remote {image_label} to protect your privacy. Some parts of this message may not be visible.</p></aside>"#
        )
    } else {
        String::new()
    };
    let (background, foreground, muted, link) = if style.dark_mode {
        ("#222321", "#e5e2d8", "#a6a399", "#c2a77d")
    } else {
        ("#fffef8", "#2a2823", "#77746b", "#806a4c")
    };
    let font_family = match style.font {
        ReaderFont::Serif => r#""Noto Serif", Georgia, "Times New Roman", serif"#,
        ReaderFont::Sans => r#""Segoe UI", Arial, sans-serif"#,
    };
    let font_size = style.font_size_px.clamp(12, 20);

    let document = format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="referrer" content="no-referrer">
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'; font-src data:; connect-src 'none'; frame-src 'none'; media-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'">
  <title>Message</title>
  <style>
    :root {{
      color-scheme: {color_scheme};
      background: {background};
      color: {foreground};
      font-family: {font_family};
      font-size: {font_size}px;
    }}
    * {{ box-sizing: border-box; }}
    html, body {{
      width: 100%;
      min-height: 100%;
      margin: 0;
      background: {background};
      color: {foreground};
    }}
    body {{
      font-family: {font_family};
      font-size: {font_size}px;
      line-height: 1.65;
      overflow-wrap: anywhere;
      word-break: normal;
    }}
    .message-body {{
      padding: 22px 34px 30px;
      max-width: 100%;
    }}
    .missive-blocked-remote {{
      margin: 0 0 1.35em;
      padding: 11px 14px;
      border: 1px solid {muted};
      border-radius: 5px;
      background: {background};
      color: {muted};
      font-size: .92em;
      line-height: 1.5;
    }}
    .missive-blocked-remote p {{ margin: .25em 0 0; }}
    p {{ margin: 0 0 1.15em; }}
    p:last-child {{ margin-bottom: 0; }}
    a {{ color: {link}; text-decoration: underline; text-underline-offset: 2px; }}
    img, video {{ max-width: 100%; height: auto; }}
    table {{ max-width: 100%; border-collapse: collapse; }}
    td, th {{ vertical-align: top; }}
    pre {{ max-width: 100%; white-space: pre-wrap; overflow-wrap: anywhere; }}
    blockquote {{
      margin: 1em 0;
      padding-left: 1em;
      border-left: 2px solid {muted};
      color: {muted};
    }}
    hr {{ border: 0; border-top: 1px solid {muted}; opacity: .35; }}
  </style>
</head>
<body>
  <main class="message-body">{blocked_images_notice}{message_html}</main>
</body>
</html>"#,
        color_scheme = if style.dark_mode { "dark" } else { "light" },
        background = background,
        foreground = foreground,
        font_family = font_family,
        font_size = font_size,
        link = link,
        muted = muted,
        message_html = sanitized.as_str(),
    );

    if document.len() > MAX_RENDERED_MESSAGE_BYTES + 8_192 {
        return Err(RenderError::MessageTooLarge {
            actual: document.len(),
            limit: MAX_RENDERED_MESSAGE_BYTES + 8_192,
        });
    }

    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use html5ever::driver::parse_document;
    use html5ever::tendril::TendrilSink;
    use markup5ever_rcdom::{Handle, NodeData, RcDom};

    #[derive(Default)]
    struct ParsedDocument {
        tags: Vec<String>,
        attributes: Vec<(String, String)>,
        text: String,
    }

    fn collect(node: &Handle, result: &mut ParsedDocument) {
        match &node.data {
            NodeData::Element { name, attrs, .. } => {
                result.tags.push(name.local.to_string());
                for attribute in attrs.borrow().iter() {
                    result.attributes.push((
                        attribute.name.local.to_string(),
                        attribute.value.to_string(),
                    ));
                }
            }
            NodeData::Text { contents } => result.text.push_str(&contents.borrow()),
            _ => {}
        }

        for child in node.children.borrow().iter() {
            collect(child, result);
        }
    }

    fn parse(document: &str) -> ParsedDocument {
        let dom = parse_document(RcDom::default(), Default::default()).one(document);
        let mut result = ParsedDocument::default();
        collect(&dom.document, &mut result);
        result
    }

    #[test]
    fn produces_a_valid_html5_document_with_message_content_and_structure() {
        let document = build_email_document(
            "<p>A quiet message with <strong>emphasis</strong>.</p><p>Second paragraph.</p>",
            EmailRenderStyle::default(),
        )
        .unwrap();
        let parsed = parse(&document);

        for required in [
            "html", "head", "meta", "title", "style", "body", "main", "p", "strong",
        ] {
            assert!(
                parsed.tags.iter().any(|tag| tag == required),
                "rendered document is missing the {required} element"
            );
        }
        assert!(parsed.text.contains("A quiet message with emphasis."));
        assert!(parsed.text.contains("Second paragraph."));
    }

    #[test]
    fn sanitizes_active_content_event_handlers_and_remote_resources() {
        let document = build_email_document(
            r#"<p onclick="steal()">Readable content</p>
               <script>document.location='https://tracker.example/steal'</script>
               <iframe src="https://tracker.example/frame"></iframe>
               <img src="https://tracker.example/pixel.png" onerror="steal()">
               <a href="javascript:alert(1)">Unsafe link</a>"#,
            EmailRenderStyle::default(),
        )
        .unwrap();
        let parsed = parse(&document);

        assert!(parsed.text.contains("Readable content"));
        assert!(!parsed.tags.iter().any(|tag| {
            matches!(tag.as_str(), "script" | "iframe" | "object" | "embed" | "form")
        }));
        assert!(!parsed.attributes.iter().any(|(name, _)| name.starts_with("on")));
        assert!(!document.contains("tracker.example"));
        assert!(!document.contains("javascript:"));
    }

    #[test]
    fn tells_the_reader_when_remote_images_were_blocked() {
        let document = build_email_document(
            r#"<img src="https://images.example.test/campaign.jpg">"#,
            EmailRenderStyle::default(),
        )
        .unwrap();
        let parsed = parse(&document);

        assert!(parsed.text.contains("Remote images blocked"));
        assert!(parsed.text.contains("blocked 1 remote image"));
        assert!(parsed.text.contains("protect your privacy"));
        assert!(!document.contains("images.example.test"));

        let ordinary = build_email_document(
            "<p>A message with local text.</p>",
            EmailRenderStyle::default(),
        )
        .unwrap();
        assert!(!ordinary.contains("Remote images blocked"));
    }

    #[test]
    fn document_policy_blocks_remote_fetches_frames_forms_and_scripts() {
        let document =
            build_email_document("<p>Offline by default.</p>", EmailRenderStyle::default())
                .unwrap();
        let parsed = parse(&document);
        let policy = document
            .split("http-equiv=\"Content-Security-Policy\"")
            .nth(1)
            .expect("document should declare a CSP");

        for directive in [
            "default-src 'none'",
            "img-src data: cid:",
            "connect-src 'none'",
            "frame-src 'none'",
            "object-src 'none'",
            "form-action 'none'",
            "base-uri 'none'",
        ] {
            assert!(policy.contains(directive), "missing CSP directive: {directive}");
        }
        assert!(!parsed.tags.iter().any(|tag| tag == "script"));
    }

    #[test]
    fn reader_theme_and_typography_are_applied_to_the_document() {
        let light = build_email_document(
            "<p>Light reading.</p>",
            EmailRenderStyle {
                dark_mode: false,
                font: ReaderFont::Serif,
                font_size_px: 13,
            },
        )
        .unwrap();
        let dark = build_email_document(
            "<p>Dark reading.</p>",
            EmailRenderStyle {
                dark_mode: true,
                font: ReaderFont::Sans,
                font_size_px: 17,
            },
        )
        .unwrap();

        assert!(light.contains("color-scheme: light"));
        assert!(light.contains("#fffef8"));
        assert!(light.contains("Noto Serif"));
        assert!(light.contains("font-size: 13px"));
        assert!(dark.contains("color-scheme: dark"));
        assert!(dark.contains("#222321"));
        assert!(dark.contains("Segoe UI"));
        assert!(dark.contains("font-size: 17px"));
    }

    #[test]
    fn stored_html_is_sanitized_again_at_the_rendering_boundary() {
        let already_stored =
            r#"<p>Stored text</p><img src="https://remote.invalid/pixel"><script>bad()</script>"#;
        let first = sanitize_html(already_stored).unwrap();
        let second =
            build_email_document(first.as_str(), EmailRenderStyle::default()).unwrap();

        let parsed = parse(&second);
        assert!(parsed.text.contains("Stored text"));
        assert!(!second.contains("remote.invalid"));
        assert!(!parsed.tags.iter().any(|tag| tag == "script"));
    }

    #[test]
    fn rejects_documents_that_exceed_the_native_webview_limit() {
        let huge = "x".repeat(MAX_RENDERED_MESSAGE_BYTES + 1);
        let error = build_email_document(&huge, EmailRenderStyle::default()).unwrap_err();
        assert!(matches!(error, RenderError::MessageTooLarge { .. }));
    }

    #[test]
    fn navigation_policy_only_delegates_http_https_and_mailto() {
        assert_eq!(navigation_policy("about:blank"), NavigationPolicy::AllowInView);
        assert_eq!(
            navigation_policy("about:blank#section"),
            NavigationPolicy::AllowInView
        );
        assert_eq!(
            navigation_policy("https://example.com/message"),
            NavigationPolicy::OpenExternally
        );
        assert_eq!(
            navigation_policy("mailto:person@example.com"),
            NavigationPolicy::OpenExternally
        );

        for blocked in [
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "ftp://example.com/file",
            "not a URL",
        ] {
            assert_eq!(
                navigation_policy(blocked),
                NavigationPolicy::Block,
                "unexpectedly allowed navigation to {blocked}"
            );
        }
    }
}
