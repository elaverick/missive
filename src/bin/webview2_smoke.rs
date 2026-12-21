#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use missive::render::{
    build_email_document, is_wry_html_data_url, navigation_policy, EmailRenderStyle,
    NavigationPolicy,
};
use std::{
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::windows::WindowAttributesExtWindows,
    window::{Window, WindowId},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    NewWindowResponse, Rect, WebView, WebViewBuilder,
};

fn append_log(message: &str) {
    let path = std::env::var_os("MISSIVE_WEBVIEW2_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("missive-webview2-smoke.log"));
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}

#[derive(Default)]
struct SmokeApp {
    window: Option<Window>,
    webview: Option<WebView>,
    document: Option<String>,
    bounds: Option<Rect>,
    create_webview_after: Option<Instant>,
}

impl SmokeApp {
    fn create_webview(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.as_ref() else {
            append_log("MISSIVE_WEBVIEW2_CREATE_ERROR: parent window is missing");
            event_loop.exit();
            return;
        };
        let Some(document) = self.document.take() else {
            append_log("MISSIVE_WEBVIEW2_CREATE_ERROR: HTML document is missing");
            event_loop.exit();
            return;
        };
        let Some(bounds) = self.bounds.take() else {
            append_log("MISSIVE_WEBVIEW2_CREATE_ERROR: child bounds are missing");
            event_loop.exit();
            return;
        };

        append_log("MISSIVE_WEBVIEW2_BEGIN_CREATE_AFTER_PARENT_VISIBLE_DELAY");
        let builder = WebViewBuilder::new()
            .with_bounds(bounds)
            // A contrasting default surface lets CI distinguish the loaded
            // HTML background from an initialized-but-empty WebView2 child.
            .with_background_color((255, 0, 255, 255))
            .with_visible(true)
            .with_focused(false)
            .with_html(document)
            .with_javascript_disabled()
            .with_autoplay(false)
            .with_general_autofill_enabled(false)
            .with_clipboard(true)
            .with_incognito(true)
            .with_download_started_handler(|_, _| false)
            .with_navigation_handler({
                let initial_html_navigation = Arc::new(AtomicBool::new(true));
                move |url| {
                    let initial_wry_document = is_wry_html_data_url(&url)
                        && initial_html_navigation
                            .compare_exchange(
                                true,
                                false,
                                Ordering::Relaxed,
                                Ordering::Relaxed,
                            )
                            .is_ok();
                    let policy = if initial_wry_document {
                        NavigationPolicy::AllowInView
                    } else {
                        navigation_policy(&url)
                    };
                    append_log(&format!("MISSIVE_WEBVIEW2_NAVIGATION:{url}:{policy:?}"));
                    match policy {
                        NavigationPolicy::AllowInView => true,
                        NavigationPolicy::OpenExternally => {
                            let _ = webbrowser::open(&url);
                            false
                        }
                        NavigationPolicy::Block => false,
                    }
                }
            })
            .with_new_window_req_handler(|url, _| {
                if navigation_policy(&url) == NavigationPolicy::OpenExternally {
                    let _ = webbrowser::open(&url);
                }
                NewWindowResponse::Deny
            })
            .with_on_page_load_handler(|event, url| {
                let event = match event {
                    wry::PageLoadEvent::Started => "STARTED",
                    wry::PageLoadEvent::Finished => "FINISHED",
                };
                append_log(&format!("MISSIVE_WEBVIEW2_PAGE_LOAD_{event}: {url}"));
            });

        match builder.build_as_child(window) {
            Ok(webview) => {
                append_log("MISSIVE_WEBVIEW2_CHILD_CREATED");
                append_log(&format!("MISSIVE_WEBVIEW2_URL_AFTER_LOAD:{:?}", webview.url()));
                let dom_query = r#"JSON.stringify({
                    title: document.title,
                    readyState: document.readyState,
                    text: document.body ? document.body.innerText : null,
                    background: document.body ? getComputedStyle(document.body).backgroundColor : null
                })"#;
                match webview.evaluate_script_with_callback(dom_query, |result| {
                    append_log(&format!("MISSIVE_WEBVIEW2_DOM_STATE:{result}"));
                }) {
                    Ok(()) => append_log("MISSIVE_WEBVIEW2_DOM_QUERY_SENT"),
                    Err(error) => append_log(&format!("MISSIVE_WEBVIEW2_DOM_QUERY_ERROR:{error}")),
                }
                window.request_redraw();
                self.webview = Some(webview);
            }
            Err(error) => {
                append_log(&format!("MISSIVE_WEBVIEW2_CREATE_ERROR: {error}"));
                event_loop.exit();
            }
        }
    }
}

impl ApplicationHandler for SmokeApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let monitor_size = event_loop
            .primary_monitor()
            .map(|monitor| monitor.size())
            .unwrap_or(PhysicalSize::new(1200, 760));
        let width = monitor_size.width.min(1200).max(640);
        let height = monitor_size.height.min(760).max(480);
        append_log(&format!("MISSIVE_WEBVIEW2_WINDOW_SIZE:{width}x{height}"));

        let attributes = Window::default_attributes()
            .with_title("Missive WebView2 smoke")
            .with_inner_size(PhysicalSize::new(width, height))
            .with_position(PhysicalPosition::new(0, 0))
            .with_decorations(false)
            .with_clip_children(true)
            .with_resizable(false)
            .with_visible(true);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(error) => {
                append_log(&format!("MISSIVE_WEBVIEW2_WINDOW_ERROR: {error}"));
                event_loop.exit();
                return;
            }
        };

        // Exercise the exact sanitized document used by the production reader,
        // not a hand-written permissive HTML page.
        let document = match build_email_document(
            r#"<h1>Missive WebView2 smoke test</h1>
               <p>This is a native Wry child WebView hosted in a plain Win32 window.</p>
               <p>The content should be visible immediately, without moving or resizing the window.</p>
               <p><strong>Page content rendered successfully.</strong></p>"#,
            EmailRenderStyle::default(),
        ) {
            Ok(document) => document,
            Err(error) => {
                append_log(&format!("MISSIVE_WEBVIEW2_DOCUMENT_ERROR:{error}"));
                event_loop.exit();
                return;
            }
        };
        append_log(&format!("MISSIVE_WEBVIEW2_HTML_BYTES:{}", document.len()));
        append_log(&format!(
            "MISSIVE_WEBVIEW2_HTML_HAS_TEXT:{}",
            document.contains("Page content rendered successfully.")
        ));

        let physical_size = window.inner_size();
        // Match the production layout: an inset child inside the parent.
        let left = 405_u32.min(physical_size.width.saturating_sub(320));
        let top = 294_u32.min(physical_size.height.saturating_sub(240));
        let child_width = physical_size.width.saturating_sub(left + 12).max(1);
        let child_height = physical_size.height.saturating_sub(top + 12).max(1);
        let scale_factor = window.scale_factor();
        let logical_position =
            PhysicalPosition::new(left, top).to_logical::<f64>(scale_factor);
        let logical_size =
            PhysicalSize::new(child_width, child_height).to_logical::<f64>(scale_factor);
        append_log(&format!(
            "MISSIVE_WEBVIEW2_CHILD_BOUNDS:{left},{top},{child_width},{child_height}"
        ));
        let bounds = Rect {
            position: LogicalPosition::new(logical_position.x, logical_position.y).into(),
            size: LogicalSize::new(logical_size.width, logical_size.height).into(),
        };

        self.window = Some(window);
        self.document = Some(document);
        self.bounds = Some(bounds);

        // Production waits until the parent window has been shown and had
        // time to paint before creating WebView2. Reproduce that sequence:
        // WebView2 can accept DOM calls yet never present if created too early.
        let deadline = Instant::now() + Duration::from_millis(750);
        self.create_webview_after = Some(deadline);
        event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.webview.is_some() {
            return;
        }
        if self
            .create_webview_after
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.create_webview_after = None;
            event_loop.set_control_flow(ControlFlow::Wait);
            self.create_webview(event_loop);
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {}
            _ => {}
        }
    }
}

fn main() {
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            append_log(&format!("MISSIVE_WEBVIEW2_EVENT_LOOP_ERROR: {error}"));
            std::process::exit(1);
        }
    };
    let mut app = SmokeApp::default();
    if let Err(error) = event_loop.run_app(&mut app) {
        append_log(&format!("MISSIVE_WEBVIEW2_RUN_ERROR: {error}"));
        std::process::exit(1);
    }
}
