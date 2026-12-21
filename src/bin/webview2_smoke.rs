use missive::render::{build_email_document, EmailRenderStyle};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    Rect, WebView, WebViewBuilder,
};

#[derive(Default)]
struct SmokeApp {
    window: Option<Window>,
    webview: Option<WebView>,
}

impl ApplicationHandler for SmokeApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let attributes = Window::default_attributes()
            .with_title("Missive WebView2 smoke")
            .with_inner_size(PhysicalSize::new(1200, 760))
            .with_position(PhysicalPosition::new(0, 0))
            .with_decorations(false)
            .with_visible(true);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(error) => {
                eprintln!("MISSIVE_WEBVIEW2_WINDOW_ERROR: {error}");
                event_loop.exit();
                return;
            }
        };

        let fragment = r#"
            <h1>Missive WebView2 smoke test</h1>
            <p>This is a native Wry child WebView hosted in a plain Win32 window.</p>
            <p>The content should be visible immediately, without moving or resizing the window.</p>
            <p><strong>Page content rendered successfully.</strong></p>
        "#;
        let document = match build_email_document(fragment, EmailRenderStyle::default()) {
            Ok(document) => document,
            Err(error) => {
                eprintln!("MISSIVE_WEBVIEW2_DOCUMENT_ERROR: {error}");
                event_loop.exit();
                return;
            }
        };

        let physical_size = window.inner_size();
        let logical_size = physical_size.to_logical::<f64>(window.scale_factor());
        let bounds = Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(logical_size.width, logical_size.height).into(),
        };

        let builder = WebViewBuilder::new()
            .with_bounds(bounds)
            .with_background_color((255, 254, 248, 255))
            .with_visible(true)
            .with_focused(false)
            .with_html(document)
            .with_javascript_disabled()
            .with_autoplay(false)
            .with_general_autofill_enabled(false)
            .with_on_page_load_handler(|event, url| {
                let event = match event {
                    wry::PageLoadEvent::Started => "STARTED",
                    wry::PageLoadEvent::Finished => "FINISHED",
                };
                println!("MISSIVE_WEBVIEW2_PAGE_LOAD_{event}: {url}");
            });

        match builder.build_as_child(&window) {
            Ok(webview) => {
                println!("MISSIVE_WEBVIEW2_CHILD_CREATED");
                self.webview = Some(webview);
                self.window = Some(window);
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            Err(error) => {
                eprintln!("MISSIVE_WEBVIEW2_CREATE_ERROR: {error}");
                event_loop.exit();
            }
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
            WindowEvent::Resized(physical_size) => {
                if let (Some(window), Some(webview)) =
                    (self.window.as_ref(), self.webview.as_ref())
                {
                    let logical_size =
                        physical_size.to_logical::<f64>(window.scale_factor());
                    let bounds = Rect {
                        position: LogicalPosition::new(0.0, 0.0).into(),
                        size: LogicalSize::new(logical_size.width, logical_size.height).into(),
                    };
                    if let Err(error) = webview.set_bounds(bounds) {
                        eprintln!("MISSIVE_WEBVIEW2_RESIZE_ERROR: {error}");
                    }
                }
            }
            WindowEvent::RedrawRequested => {}
            _ => {}
        }
    }
}

fn main() {
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            eprintln!("MISSIVE_WEBVIEW2_EVENT_LOOP_ERROR: {error}");
            std::process::exit(1);
        }
    };
    let mut app = SmokeApp::default();
    if let Err(error) = event_loop.run_app(&mut app) {
        eprintln!("MISSIVE_WEBVIEW2_RUN_ERROR: {error}");
        std::process::exit(1);
    }
}