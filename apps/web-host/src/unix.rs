//! Native standalone desktop GUI host for macOS (WKWebView via `winit` + `wry`)
//! and Linux (WebKitGTK via `gtk 0.19` + `wry::WebViewBuilderExtUnix`, supporting
//! both X11 and Wayland natively).

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::{borrow::Cow, sync::Arc};

#[cfg(any(target_os = "macos", target_os = "linux"))]
use quota_core::dashboard::{Reply, Startup, API_VERSION};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use wry::{
    http::{Request as HttpRequest, Response},
    NewWindowResponse, WebView, WebViewBuilder,
};

#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::standalone_core::{local_url, POLICY, REQUEST_LIMIT, SCHEME, START_URL};
use crate::unix_backend::UnixBackend;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    {
        macos::run()
    }
    #[cfg(target_os = "linux")]
    {
        linux::run()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = UnixBackend::start;
        Err("QuotaMochi desktop GUI is supported on Windows, macOS, and Linux.".into())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn build_init_script(startup: &Startup) -> String {
    let initial = serde_json::json!({
        "page": startup.page.name(),
        "apiVersion": API_VERSION,
        "language": startup.language,
    });
    format!(
        "window.__quotaMochiStartup={initial};\n{}",
        include_str!("bridge.js"),
    )
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn deliver_reply(webview: &WebView, reply: Reply) {
    match reply {
        Reply::Response { id, result } => {
            if let Ok(json) = serde_json::to_string(&result) {
                let _ = webview.evaluate_script(&format!(
                    "window.QuotaMochiHost?.receive({id},{json})"
                ));
            }
        }
        Reply::Focus { page } => {
            let page = page.name();
            let _ = webview.evaluate_script(&format!("window.QuotaMochiHost?.navigate({page:?})"));
        }
        Reply::Close => {}
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn serve(request: HttpRequest<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let raw_path = request.uri().path();
    let path = if raw_path == "/" { "/index.html" } else { raw_path };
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

#[cfg(target_os = "macos")]
mod macos {
    use std::io;

    use winit::{
        application::ApplicationHandler,
        dpi::LogicalSize,
        event::WindowEvent,
        event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
        window::{Window, WindowId},
    };

    use super::*;

    struct MacHost {
        backend: Arc<UnixBackend>,
        startup: Startup,
        proxy: EventLoopProxy<Reply>,
        webview: Option<WebView>,
        window: Option<Window>,
        error: Option<String>,
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(UnixBackend::start().map_err(io::Error::other)?);
        let startup = backend.startup();
        let events = EventLoop::<Reply>::with_user_event().build()?;
        let proxy = events.create_proxy();
        let mut host = MacHost {
            backend,
            startup,
            proxy,
            webview: None,
            window: None,
            error: None,
        };
        events.run_app(&mut host)?;
        host.backend.shutdown();
        host.error
            .map_or(Ok(()), |error| Err(io::Error::other(error).into()))
    }

    impl MacHost {
        fn create(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Box<dyn std::error::Error>> {
            let window = event_loop.create_window(
                Window::default_attributes()
                    .with_title("QuotaMochi")
                    .with_visible(false)
                    .with_inner_size(LogicalSize::new(self.startup.width, self.startup.height))
                    .with_min_inner_size(LogicalSize::new(680, 520)),
            )?;
            let script = build_init_script(&self.startup);
            let backend = Arc::clone(&self.backend);
            let proxy = self.proxy.clone();

            let webview = WebViewBuilder::new()
                .with_devtools(cfg!(debug_assertions))
                .with_initialization_script(script)
                .with_custom_protocol(SCHEME.into(), |_, req| serve(req))
                .with_navigation_handler(|url| local_url(&url))
                .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                .with_ipc_handler(move |message| {
                    if !local_url(&message.uri().to_string())
                        || message.body().len() > REQUEST_LIMIT
                    {
                        return;
                    }
                    let proxy = proxy.clone();
                    backend.dispatch(message.into_body(), move |reply| {
                        let _ = proxy.send_event(reply);
                    });
                })
                .with_url(START_URL)
                .build(&window)?;

            window.set_visible(true);
            window.focus_window();
            self.webview = Some(webview);
            self.window = Some(window);
            Ok(())
        }

        fn close(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(window) = self.window.as_ref().filter(|w| !w.is_maximized()) {
                let size = window.inner_size().to_logical::<u32>(window.scale_factor());
                self.backend.save_window_size(size.width, size.height);
            }
            self.webview = None;
            self.window = None;
            self.backend.shutdown();
            event_loop.exit();
        }
    }

    impl ApplicationHandler<Reply> for MacHost {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_none() {
                if let Err(error) = self.create(event_loop) {
                    self.error = Some(error.to_string());
                    event_loop.exit();
                }
            }
        }

        fn user_event(&mut self, event_loop: &ActiveEventLoop, reply: Reply) {
            if matches!(reply, Reply::Close) {
                self.close(event_loop);
                return;
            }
            if let Some(webview) = &self.webview {
                deliver_reply(webview, reply);
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            if matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
                self.close(event_loop);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        cell::RefCell,
        collections::VecDeque,
        fs, io,
        sync::Mutex,
    };

    use gtk::{glib, prelude::*};
    use wry::{WebContext, WebViewBuilderExtUnix};

    use super::*;

    struct GtkHost {
        // Drop WebView before WebContext per wry's ownership contract.
        webview: WebView,
        _web_context: WebContext,
    }

    thread_local! {
        static GTK_HOST: RefCell<Option<GtkHost>> = const { RefCell::new(None) };
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        gtk::init().map_err(|err| io::Error::other(format!("GTK init failed: {err}")))?;

        let backend = Arc::new(UnixBackend::start().map_err(io::Error::other)?);
        let startup = backend.startup();

        let web_data_dir = startup.profile.join("webkitgtk");
        let _ = fs::create_dir_all(&web_data_dir);
        let mut web_context = WebContext::new(Some(web_data_dir));

        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title("QuotaMochi");
        window.set_default_size(startup.width as i32, startup.height as i32);
        window.set_size_request(680, 520);

        let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.add(&vbox);

        let reply_queue: Arc<Mutex<VecDeque<Reply>>> = Arc::new(Mutex::new(VecDeque::new()));
        let script = build_init_script(&startup);
        let backend_ipc = Arc::clone(&backend);
        let queue_ipc = Arc::clone(&reply_queue);

        let webview = WebViewBuilder::new_with_web_context(&mut web_context)
            .with_devtools(cfg!(debug_assertions))
            .with_clipboard(true)
            .with_initialization_script(script)
            .with_custom_protocol(SCHEME.into(), |_, req| serve(req))
            .with_navigation_handler(|url| local_url(&url))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_ipc_handler(move |message| {
                if !local_url(&message.uri().to_string()) || message.body().len() > REQUEST_LIMIT {
                    return;
                }
                let queue = Arc::clone(&queue_ipc);
                backend_ipc.dispatch(message.into_body(), move |reply| {
                    if let Ok(mut pending) = queue.lock() {
                        pending.push_back(reply);
                    }
                    let drain_queue = Arc::clone(&queue);
                    glib::MainContext::default().invoke(move || {
                        let replies: Vec<Reply> = drain_queue
                            .lock()
                            .map(|mut pending| pending.drain(..).collect())
                            .unwrap_or_default();
                        GTK_HOST.with(|slot| {
                            if let Some(host) = slot.borrow().as_ref() {
                                for reply in replies {
                                    if matches!(reply, Reply::Close) {
                                        gtk::main_quit();
                                        return;
                                    }
                                    deliver_reply(&host.webview, reply);
                                }
                            }
                        });
                    });
                });
            })
            .with_url(START_URL)
            .build_gtk(&vbox)?;

        GTK_HOST.with(|slot| {
            *slot.borrow_mut() = Some(GtkHost {
                webview,
                _web_context: web_context,
            });
        });

        let backend_close = Arc::clone(&backend);
        window.connect_delete_event(move |win, _| {
            if !win.is_maximized() {
                let (w, h) = win.size();
                if w > 0 && h > 0 {
                    backend_close.save_window_size(w as u32, h as u32);
                }
            }
            GTK_HOST.with(|slot| {
                *slot.borrow_mut() = None;
            });
            backend_close.shutdown();
            gtk::main_quit();
            glib::Propagation::Proceed
        });

        window.show_all();
        gtk::main();

        GTK_HOST.with(|slot| {
            *slot.borrow_mut() = None;
        });
        backend.shutdown();
        Ok(())
    }
}
