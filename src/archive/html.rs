use email_sanitize::{Sanitized, Sanitizer};
use std::sync::OnceLock;

static EMAIL_HTML_SANITIZER: OnceLock<Sanitizer> = OnceLock::new();

/// Sanitizes untrusted message HTML using conservative email-client defaults.
/// Remote images and sender CSS are blocked by default. The returned fragment
/// must still be rendered inside a contained or sealed view.
pub fn sanitize_html(source: &str) -> email_sanitize::Result<Sanitized> {
    EMAIL_HTML_SANITIZER
        .get_or_init(Sanitizer::default)
        .sanitize(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_active_content_event_handlers_and_unsafe_urls() {
        let safe = sanitize_html(
            r#"<p onclick="steal()">Hello</p><script>alert(1)</script><a href="javascript:alert(1)">link</a>"#,
        ).unwrap();
        assert!(safe.as_str().contains("Hello"));
        assert!(!safe.as_str().contains("onclick"));
        assert!(!safe.as_str().contains("<script"));
        assert!(!safe.as_str().contains("javascript:"));
    }

    #[test]
    fn blocks_remote_images_by_default_but_keeps_cid_references() {
        let safe = sanitize_html(
            r#"<img src="https://tracker.example/pixel.gif"><img src="cid:logo@example.test">"#,
        ).unwrap();
        assert_eq!(safe.blocked_remote(), 1);
        assert!(safe.as_str().contains("cid:logo@example.test"));
        assert!(!safe.as_str().contains("tracker.example"));
    }

    #[test]
    fn removes_sender_styles_by_default() {
        let safe = sanitize_html(
            r#"<style>body{background:url(https://tracker.example/x)}</style><p class="sender" style="color:red">Still readable</p>"#,
        ).unwrap();
        assert!(safe.as_str().contains("Still readable"));
        assert!(!safe.as_str().contains("style"));
        assert!(!safe.as_str().contains("sender"));
        assert!(!safe.as_str().contains("tracker.example"));
    }

    #[test]
    fn removes_embedded_html_data_urls_from_untrusted_links() {
        let safe = sanitize_html(
            r#"<a href="data:text/html;charset=utf-8;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==">unsafe document</a>
               <a href="data:image/png;base64,AAAA">unsafe image URL</a>"#,
        )
        .unwrap();

        assert!(safe.as_str().contains("unsafe document"));
        assert!(!safe.as_str().contains("data:text/html"));
        assert!(!safe.as_str().contains("data:image/png"));
    }

    #[test]
    fn refuses_markup_that_exceeds_input_limits() {
        let oversized = format!("<p>{}</p>", "x".repeat(16 * 1024 * 1024));
        let error = sanitize_html(&oversized).unwrap_err();
        assert_eq!(
            error.kind(),
            &email_sanitize::ErrorKind::LimitExceeded(email_sanitize::Limit::Input)
        );
    }
}
