use email_sanitize::{RemoteImages, Sanitized, Sanitizer};
use std::sync::OnceLock;

static EMAIL_HTML_SANITIZER: OnceLock<Sanitizer> = OnceLock::new();
static EMAIL_HTML_ARCHIVE_SANITIZER: OnceLock<Sanitizer> = OnceLock::new();

/// Sanitizes untrusted HTML with the default privacy policy: remote image
/// requests are removed and counted, and sender CSS is removed.
pub fn sanitize_html(source: &str) -> email_sanitize::Result<Sanitized> {
    EMAIL_HTML_SANITIZER
        .get_or_init(Sanitizer::default)
        .sanitize(source)
}

/// Sanitizes HTML for archival while retaining approved HTTP(S) image URLs.
/// This performs no I/O. The renderer's Content Security Policy still blocks
/// those URLs until the reader explicitly chooses to show remote images.
pub fn sanitize_html_preserving_remote_images(
    source: &str,
) -> email_sanitize::Result<Sanitized> {
    EMAIL_HTML_ARCHIVE_SANITIZER
        .get_or_init(|| {
            Sanitizer::builder()
                .remote_images(RemoteImages::Allowed)
                .build()
                .expect("the remote-image archive sanitizer configuration is valid")
        })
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
    fn archival_sanitizer_preserves_only_safe_remote_image_references() {
        let safe = sanitize_html_preserving_remote_images(
            r#"<p onclick="steal()">Readable</p>
               <script>alert(1)</script>
               <img src="https://images.example.test/photo.jpg">
               <img src="javascript:alert(1)">
               <a href="javascript:alert(1)">unsafe link</a>"#,
        )
        .unwrap();

        assert!(safe.as_str().contains("Readable"));
        assert!(safe.as_str().contains("https://images.example.test/photo.jpg"));
        assert!(!safe.as_str().contains("onclick"));
        assert!(!safe.as_str().contains("<script"));
        assert!(!safe.as_str().contains("javascript:"));
        assert_eq!(
            safe.remote_fetches(),
            ["https://images.example.test/photo.jpg"]
        );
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
