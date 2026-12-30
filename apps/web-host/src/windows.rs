use std::{
    borrow::Cow,
    io::{self, BufReader},
    thread,
};

use quota_core::dashboard::{HostMessage, Reply, Request, Startup, API_VERSION};
use quota_win::web;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::windows::WindowAttributesExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Icon, Window, WindowId},
};
use wry::{
    http::{Request as HttpRequest, Response},
    NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
};

const SCHEME: &str = "quotamochi";
const ORIGIN: &str = "https://quotamochi.local";
const START_URL: &str = "quotamochi://local/index.html";
const POLICY: &str = concat!(
    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; ",
    "img-src 'self' data:; frame-ancestors 'none'; form-action 'none'; base-uri 'none'"
);

enum Event {
    Message(Reply),
    Disconnected,
}

struct Host {
    startup: Startup,
    context: WebContext,
    webview: Option<WebView>,
    window: Option<Window>,
    error: Option<String>,
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = BufReader::new(io::stdin());
    let startup: Startup = web::read_json(&mut input, web::REQUEST_LIMIT)?
        .ok_or_else(|| io::Error::other("Web host requires a local parent"))?;
    if startup.api_version != API_VERSION {
        return Err(io::Error::other("Unsupported QuotaMochi main-window protocol").into());
    }
    let events = EventLoop::with_user_event().build()?;
    let proxy = events.create_proxy();
    thread::Builder::new()
        .name("web-host-pipe".into())
        .spawn(move || {
            while let Ok(Some(message)) = web::read_json(&mut input, web::REPLY_LIMIT) {
                if proxy.send_event(Event::Message(message)).is_err() {
                    return;
                }
            }
            let _ = proxy.send_event(Event::Disconnected);
        })?;
    let context = WebContext::new(Some(startup.profile.join("webview2")));
    let mut host = Host {
        startup,
        context,
        webview: None,
        window: None,
        error: None,
    };
    events.run_app(&mut host)?;
    host.error
        .map_or(Ok(()), |error| Err(io::Error::other(error).into()))
}

impl Host {
    fn create(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Box<dyn std::error::Error>> {
        let icon = quota_win::window::application_icon_rgba()
            .and_then(|(rgba, width, height)| Icon::from_rgba(rgba, width, height).ok());
        let window = event_loop.create_window(
            Window::default_attributes()
                .with_title("QuotaMochi")
                .with_window_icon(icon.clone())
                .with_taskbar_icon(icon)
                .with_visible(false)
                .with_inner_size(LogicalSize::new(self.startup.width, self.startup.height))
                .with_min_inner_size(LogicalSize::new(680, 520)),
        )?;
        let initial = serde_json::json!({
            "page": self.startup.page.name(),
            "apiVersion": API_VERSION,
            "language": self.startup.language,
        });
        let script = format!(
            "window.__quotaMochiStartup={initial};\n{}",
            include_str!("bridge.js"),
        );
        let webview = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_https_scheme(true)
            .with_devtools(cfg!(debug_assertions))
            .with_initialization_script(script)
            .with_custom_protocol(SCHEME.into(), |_, req| serve(req))
            .with_navigation_handler(|url| local_url(&url))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_ipc_handler(|message| {
                if !local_url(&message.uri().to_string())
                    || message.body().len() > web::REQUEST_LIMIT - 64
                {
                    return;
                }
                let request = match serde_json::from_str::<Request>(message.body()) {
                    Ok(request) => HostMessage::Request(request),
                    Err(_) => {
                        let id = serde_json::from_str::<serde_json::Value>(message.body())
                            .ok()
                            .and_then(|message| message.get("id")?.as_u64())
                            .and_then(|id| u32::try_from(id).ok());
                        let Some(id) = id else { return };
                        HostMessage::InvalidRequest { id }
                    }
                };
                let _ = web::write_json(&mut io::stdout().lock(), &request);
            })
            .with_url(START_URL)
            .build(&window)?;
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err(io::Error::other("Missing Windows dashboard handle").into());
        };
        let owner = handle.hwnd.get() as usize as u64;
        web::write_json(&mut io::stdout().lock(), &HostMessage::Ready { owner })?;
        window.set_visible(true);
        self.webview = Some(webview);
        self.window = Some(window);
        Ok(())
    }

    fn close(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.as_ref().filter(|window| !window.is_maximized()) {
            let size = window.inner_size().to_logical::<u32>(window.scale_factor());
            let _ = web::write_json(
                &mut io::stdout().lock(),
                &HostMessage::Closing {
                    width: size.width,
                    height: size.height,
                },
            );
        }
        self.webview = None;
        self.window = None;
        event_loop.exit();
    }
}

impl ApplicationHandler<Event> for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            if let Err(error) = self.create(event_loop) {
                self.error = Some(error.to_string());
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let Event::Message(message) = event else {
            event_loop.exit();
            return;
        };
        if let Some(webview) = &self.webview {
            match message {
                Reply::Response { id, result } => {
                    if let Ok(json) = serde_json::to_string(&result) {
                        let _ = webview.evaluate_script(&format!(
                            "window.QuotaMochiHost?.receive({id},{json})"
                        ));
                    }
                }
                Reply::Focus { page } => {
                    if let Some(window) = &self.window {
                        window.set_minimized(false);
                        window.focus_window();
                    }
                    let page = page.name();
                    let _ = webview
                        .evaluate_script(&format!("window.QuotaMochiHost?.navigate({page:?})"));
                }
                Reply::Close => self.close(event_loop),
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
            self.close(event_loop);
        }
    }
}

fn local_url(url: &str) -> bool {
    url.strip_prefix(ORIGIN)
        .is_some_and(|path| path.starts_with('/'))
        || url
            .strip_prefix("quotamochi://local")
            .is_some_and(|path| path.starts_with('/'))
}

fn serve(request: HttpRequest<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path();
    let asset = if request.method() == wry::http::Method::GET {
        include!(concat!(env!("OUT_DIR"), "/assets.rs"))
    } else {
        None
    };
    let (status, content_type, bytes) = asset.map_or(
        (
            404,
            "text/plain; charset=utf-8",
            b"QuotaMochi asset not found".as_slice(),
        ),
        |(content_type, bytes)| (200, content_type, bytes),
    );
    Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Content-Security-Policy", POLICY)
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .body(Cow::Borrowed(bytes))
        .expect("constant headers are valid")
}
