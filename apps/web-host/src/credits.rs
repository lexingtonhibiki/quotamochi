//! Isolated read-only WebView2 browser for official credit/billing consoles.
//! No dashboard IPC, no provider keys, no focus stealing in silent mode.

use std::{
    io,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use quota_core::credits::{
    CreditReaderLot, CreditReaderOk, CreditReaderOutcome, CreditReaderRequest,
    OPENAI_CREDITS_POOL_ID,
};
use quota_win::web;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::windows::WindowAttributesExtWindows,
    window::{Icon, Window, WindowId},
};
use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder};

const OPENAI_READER_JS: &str = include_str!("../ui/credit-reader.js");

const ALLOWED_HOSTS: &[&str] = &[
    "platform.openai.com",
    "www.workbuddy.ai",
    "www.workbuddy.cn",
    "www.trae.ai",
    "www.trae.cn",
];

const AUTH_HOSTS: &[&str] = &[
    "auth.openai.com",
    "auth0.openai.com",
    "login.openai.com",
    "accounts.google.com",
    "login.microsoftonline.com",
    "appleid.apple.com",
];

const SILENT_TIMEOUT: Duration = Duration::from_secs(40);
const INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(600);
const AUTH_SETTLE: Duration = Duration::from_millis(2500);
const NET_ERROR_SETTLE: Duration = Duration::from_millis(1500);
const POLL_DEFAULT: Duration = Duration::from_millis(800);
const POLL_INTERACTIVE_CONFIRM: Duration = Duration::from_millis(350);
const BUSY_STUCK_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_SILENT_INVALID_STREAK: u8 = 5;

enum ReaderEvent {
    ScriptResult(String),
    Navigation(String),
    PageLoad(PageLoadEvent, String),
}

#[derive(Debug, PartialEq, Eq)]
enum JsMessage {
    Ok(CreditReaderOk),
    AwaitingConfirm,
    Auth { host: Option<String> },
    Invalid { detail: Option<String> },
    Loading,
}

struct Reader {
    request: CreditReaderRequest,
    target_normalized: String,
    eval_script: String,
    context: WebContext,
    proxy: EventLoopProxy<ReaderEvent>,
    view: Option<WebView>,
    window: Option<Window>,
    deadline: Instant,
    next_poll: Instant,
    busy_since: Option<Instant>,
    page_loaded: bool,
    awaiting_confirm: bool,
    last_url: String,
    auth_since: Option<(Instant, String)>,
    net_error_since: Option<Instant>,
    invalid_streak: u8,
    emitted: bool,
}

impl Reader {
    fn emit(&mut self, outcome: CreditReaderOutcome) {
        if !self.emitted {
            self.emitted = true;
            let _ = web::write_json(&mut io::stdout().lock(), &outcome);
        }
    }

    fn close(&mut self, el: &ActiveEventLoop) {
        self.view = None;
        self.window = None;
        el.exit();
    }

    fn finish(&mut self, el: &ActiveEventLoop, outcome: CreditReaderOutcome) {
        self.emit(outcome);
        self.close(el);
    }

    fn observe_url(&mut self, url: &str, now: Instant) {
        if !url.is_empty() {
            self.last_url = url.to_owned();
        }
        if self.request.interactive {
            return;
        }
        if is_network_error_url(url) {
            if self.net_error_since.is_none() {
                self.net_error_since = Some(now);
            }
            self.auth_since = None;
            return;
        }
        self.net_error_since = None;

        if let Some(host) = detect_auth_host(url) {
            match &mut self.auth_since {
                Some((_, current_host)) => *current_host = host,
                None => self.auth_since = Some((now, host)),
            }
        } else if matches_target_url(url, &self.target_normalized) {
            self.auth_since = None;
        }
    }

    fn check_silent_early_exits(&mut self, el: &ActiveEventLoop, now: Instant) -> bool {
        if self.request.interactive {
            return false;
        }
        if let Some((since, host)) = &self.auth_since {
            if now.duration_since(*since) >= AUTH_SETTLE {
                let host = Some(host.clone());
                self.finish(el, CreditReaderOutcome::AuthRequired { host });
                return true;
            }
        }
        if let Some(since) = self.net_error_since {
            if now.duration_since(since) >= NET_ERROR_SETTLE {
                self.finish(
                    el,
                    CreditReaderOutcome::NetworkError {
                        detail: Some("Failed to load credit console page".into()),
                    },
                );
                return true;
            }
        }
        false
    }

    fn next_wakeup(&self) -> Instant {
        let mut wake = self.next_poll.min(self.deadline);
        if !self.request.interactive {
            if let Some((since, _)) = &self.auth_since {
                wake = wake.min(*since + AUTH_SETTLE);
            }
            if let Some(since) = self.net_error_since {
                wake = wake.min(since + NET_ERROR_SETTLE);
            }
        }
        wake
    }
}

impl ApplicationHandler<ReaderEvent> for Reader {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.view.is_some() || self.emitted {
            return;
        }
        let icon = quota_win::window::application_icon_rgba()
            .and_then(|(rgba, width, height)| Icon::from_rgba(rgba, width, height).ok());
        let attrs = Window::default_attributes()
            .with_title(window_title(&self.request.pool_id))
            .with_window_icon(icon.clone())
            .with_taskbar_icon(icon)
            .with_inner_size(LogicalSize::new(1040, 760))
            .with_visible(self.request.interactive)
            .with_active(self.request.interactive)
            .with_skip_taskbar(!self.request.interactive);
        let Ok(window) = el.create_window(attrs) else {
            self.finish(
                el,
                CreditReaderOutcome::NetworkError {
                    detail: Some("Could not create credit reader window".into()),
                },
            );
            return;
        };

        let nav_proxy = self.proxy.clone();
        let load_proxy = self.proxy.clone();
        let view = WebViewBuilder::new_with_web_context(&mut self.context)
            // Keep WebView internal visible=true on hidden top-level HWND so layout & getClientRects() work.
            .with_visible(true)
            .with_focused(self.request.interactive)
            .with_autoplay(false)
            .with_navigation_handler(move |url| {
                let allowed = allow_navigation(&url);
                if allowed {
                    let _ = nav_proxy.send_event(ReaderEvent::Navigation(url));
                }
                allowed
            })
            .with_on_page_load_handler(move |event, url| {
                let _ = load_proxy.send_event(ReaderEvent::PageLoad(event, url));
            })
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_url(&self.request.url)
            .build(&window);

        let Ok(view) = view else {
            drop(window);
            self.finish(
                el,
                CreditReaderOutcome::NetworkError {
                    detail: Some("Could not initialize WebView2 credit reader".into()),
                },
            );
            return;
        };
        self.view = Some(view);
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
            self.finish(el, CreditReaderOutcome::Cancelled);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: ReaderEvent) {
        if self.emitted {
            return;
        }
        let now = Instant::now();
        match event {
            ReaderEvent::Navigation(url) => {
                self.page_loaded = false;
                self.awaiting_confirm = false;
                self.invalid_streak = 0;
                self.observe_url(&url, now);
                let _ = self.check_silent_early_exits(el, now);
            }
            ReaderEvent::PageLoad(phase, url) => {
                match phase {
                    PageLoadEvent::Started => {
                        self.page_loaded = false;
                        self.awaiting_confirm = false;
                        self.invalid_streak = 0;
                    }
                    PageLoadEvent::Finished => {
                        self.page_loaded = true;
                        self.next_poll = now;
                    }
                }
                self.observe_url(&url, now);
                let _ = self.check_silent_early_exits(el, now);
            }
            ReaderEvent::ScriptResult(raw) => {
                self.busy_since = None;
                if raw.len() > web::REQUEST_LIMIT - 2 {
                    self.finish(
                        el,
                        CreditReaderOutcome::ParseError {
                            detail: Some("Credit reader payload exceeded limit".into()),
                        },
                    );
                    return;
                }
                match parse_js_message(&raw) {
                    JsMessage::Ok(ok_data) => {
                        self.finish(el, CreditReaderOutcome::ok(ok_data));
                    }
                    JsMessage::AwaitingConfirm => {
                        self.awaiting_confirm = true;
                        self.invalid_streak = 0;
                        self.auth_since = None;
                        self.next_poll = now + POLL_INTERACTIVE_CONFIRM;
                    }
                    JsMessage::Auth { host } => {
                        self.awaiting_confirm = false;
                        self.invalid_streak = 0;
                        if !self.request.interactive {
                            let resolved = host
                                .filter(|h| !h.is_empty())
                                .or_else(|| extract_host(&self.last_url))
                                .unwrap_or_else(|| "auth".into());
                            match &mut self.auth_since {
                                Some((_, current)) => *current = resolved,
                                None => self.auth_since = Some((now, resolved)),
                            }
                            let _ = self.check_silent_early_exits(el, now);
                        }
                    }
                    JsMessage::Invalid { detail } => {
                        self.awaiting_confirm = false;
                        if !self.request.interactive && self.page_loaded {
                            self.invalid_streak = self.invalid_streak.saturating_add(1);
                            if self.invalid_streak >= MAX_SILENT_INVALID_STREAK {
                                self.finish(el, CreditReaderOutcome::ParseError { detail });
                            }
                        }
                    }
                    JsMessage::Loading => {
                        self.awaiting_confirm = false;
                        self.invalid_streak = 0;
                    }
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.emitted {
            return;
        }
        let now = Instant::now();
        if now >= self.deadline {
            self.finish(el, CreditReaderOutcome::Timeout);
            return;
        }

        if let Some(view) = &self.view {
            if let Ok(url) = view.url() {
                self.observe_url(&url, now);
            }
        }
        if self.check_silent_early_exits(el, now) {
            return;
        }

        if let Some(started) = self.busy_since {
            if now.duration_since(started) >= BUSY_STUCK_TIMEOUT {
                self.busy_since = None;
            }
        }

        if now >= self.next_poll {
            let interval = if self.request.interactive && self.awaiting_confirm {
                POLL_INTERACTIVE_CONFIRM
            } else {
                POLL_DEFAULT
            };
            self.next_poll = now + interval;

            if self.busy_since.is_none() {
                if let Some(view) = &self.view {
                    if view
                        .url()
                        .is_ok_and(|url| matches_target_url(&url, &self.target_normalized))
                    {
                        let proxy = self.proxy.clone();
                        if view
                            .evaluate_script_with_callback(&self.eval_script, move |s| {
                                let _ = proxy.send_event(ReaderEvent::ScriptResult(s));
                            })
                            .is_ok()
                        {
                            self.busy_since = Some(now);
                        }
                    } else {
                        self.awaiting_confirm = false;
                    }
                }
            }
        }

        el.set_control_flow(ControlFlow::WaitUntil(self.next_wakeup()));
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let request: CreditReaderRequest =
        web::read_json(&mut io::stdin().lock(), web::REQUEST_LIMIT)?
            .ok_or_else(|| io::Error::other("Missing credit reader request"))?;

    let browser_profile = match resolve_browser_dir(&request.profile_dir, &request.browser_dir) {
        Ok(dir) => dir,
        Err(reason) => {
            emit_outcome_and_exit(CreditReaderOutcome::ParseError {
                detail: Some(reason.into()),
            });
            return Ok(());
        }
    };

    let target_normalized = match validate_target_url(&request.url) {
        Ok(norm) => norm,
        Err(reason) => {
            emit_outcome_and_exit(CreditReaderOutcome::ParseError {
                detail: Some(reason.into()),
            });
            return Ok(());
        }
    };

    let eval_script = match build_eval_script(&request.reader_id, &target_normalized, request.interactive) {
        Ok(script) => script,
        Err(reason) => {
            emit_outcome_and_exit(CreditReaderOutcome::ParseError {
                detail: Some(reason.into()),
            });
            return Ok(());
        }
    };

    let timeout = if request.interactive {
        INTERACTIVE_TIMEOUT
    } else {
        SILENT_TIMEOUT
    };
    let el = EventLoop::<ReaderEvent>::with_user_event().build()?;
    let now = Instant::now();
    let mut reader = Reader {
        last_url: request.url.clone(),
        request,
        target_normalized,
        eval_script,
        context: WebContext::new(Some(browser_profile)),
        proxy: el.create_proxy(),
        view: None,
        window: None,
        deadline: now + timeout,
        next_poll: now + Duration::from_millis(400),
        busy_since: None,
        page_loaded: false,
        awaiting_confirm: false,
        auth_since: None,
        net_error_since: None,
        invalid_streak: 0,
        emitted: false,
    };
    el.run_app(&mut reader)?;
    if !reader.emitted {
        reader.emit(CreditReaderOutcome::Cancelled);
    }
    Ok(())
}

fn emit_outcome_and_exit(outcome: CreditReaderOutcome) {
    let _ = web::write_json(&mut io::stdout().lock(), &outcome);
}

fn window_title(pool_id: &str) -> &'static str {
    match pool_id {
        OPENAI_CREDITS_POOL_ID => {
            "QuotaMochi · OpenAI | 登录后点击右上角确认同步 · 关闭取消"
        }
        "workbuddy-ai" | "workbuddy-cn" => {
            "QuotaMochi · WorkBuddy | 登录后确认同步 · 关闭取消"
        }
        "trae-ai-credits" => "QuotaMochi · Trae | 登录后确认同步 · 关闭取消",
        "trae-cn-credits" => "QuotaMochi · Trae CN | 登录后确认同步 · 关闭取消",
        _ => "QuotaMochi · Credit Reader | 确认后同步 · 关闭取消",
    }
}

fn build_eval_script(
    reader_id: &str,
    normalized_target: &str,
    interactive: bool,
) -> Result<String, &'static str> {
    let body = match reader_id {
        OPENAI_CREDITS_POOL_ID | "openai" => OPENAI_READER_JS,
        _ => return Err("Unsupported credit reader"),
    };
    let target_json =
        serde_json::to_string(normalized_target).map_err(|_| "Invalid target URL")?;
    let interactive_js = if interactive { "true" } else { "false" };
    Ok(format!(
        "(function(){{\
            var cur=(location.origin+location.pathname).replace(/\\/+$/,'');\
            if(cur.toLowerCase()!=={target_json}.toLowerCase()){{return null;}}\
            var __QM_READER_OPTS__={{interactive:{interactive_js}}};\
            return (\n{body}\n);\
        }})()"
    ))
}

fn resolve_browser_dir(profile_dir: &Path, browser_dir: &str) -> Result<PathBuf, &'static str> {
    if profile_dir.as_os_str().is_empty() {
        return Err("Missing profile directory");
    }
    if browser_dir.is_empty()
        || browser_dir.len() > 128
        || browser_dir.trim() != browser_dir
        || browser_dir.starts_with('/')
        || browser_dir.starts_with('\\')
        || browser_dir.contains(':')
        || browser_dir.chars().any(|c| c.is_control())
    {
        return Err("Invalid browser profile path");
    }

    let mut resolved = profile_dir.to_path_buf();
    let mut count = 0usize;
    for raw_seg in browser_dir.split(['/', '\\']) {
        if raw_seg.is_empty()
            || raw_seg == "."
            || raw_seg == ".."
            || raw_seg.ends_with('.')
            || raw_seg.ends_with(' ')
            || raw_seg
                .chars()
                .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        {
            return Err("Invalid browser profile path");
        }
        resolved.push(raw_seg);
        count += 1;
    }
    for comp in Path::new(browser_dir).components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err("Path traversal rejected in browserDir");
        }
    }
    if count == 0 {
        return Err("Invalid browser profile path");
    }
    Ok(resolved)
}

fn parse_https_host_and_path(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    if rest.is_empty()
        || rest.contains('\\')
        || rest.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let end_auth = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end_auth];
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return None;
    }
    let host = authority.to_ascii_lowercase();
    if !host
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
    {
        return None;
    }
    let tail = &rest[end_auth..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let raw_path = &tail[..path_end];
    let path = raw_path.trim_end_matches('/').to_owned();
    Some((host, path))
}

fn validate_target_url(url: &str) -> Result<String, &'static str> {
    let (host, path) = parse_https_host_and_path(url).ok_or("URL must be a valid HTTPS origin")?;
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err("URL host is not in official credit console allowlist");
    }
    Ok(format!("https://{host}{path}"))
}

fn matches_target_url(current_url: &str, normalized_target: &str) -> bool {
    let Some((host, path)) = parse_https_host_and_path(current_url) else {
        return false;
    };
    format!("https://{host}{path}").eq_ignore_ascii_case(normalized_target)
}

fn allow_navigation(url: &str) -> bool {
    url == "about:blank"
        || (url.starts_with("https://")
            && !url.contains('\\')
            && !url.chars().any(|c| c.is_control()))
}

fn is_network_error_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("chrome-error://")
        || lower.starts_with("edge://")
        || lower.starts_with("about:neterror")
}

fn extract_host(url: &str) -> Option<String> {
    parse_https_host_and_path(url).map(|(host, _)| host)
}

fn detect_auth_host(url: &str) -> Option<String> {
    let (host, path) = parse_https_host_and_path(url)?;
    if AUTH_HOSTS.contains(&host.as_str()) || host.ends_with(".auth0.com") {
        return Some(host);
    }
    let lower_path = path.to_ascii_lowercase();
    let is_auth_path = lower_path
        .split('/')
        .any(|seg| matches!(seg, "login" | "log-in" | "signin" | "sign-in" | "oauth" | "oauth2" | "authorize" | "sso"))
        || lower_path.contains("/u/login");
    if is_auth_path {
        return Some(host);
    }
    None
}

fn parse_js_message(raw: &str) -> JsMessage {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return JsMessage::Loading;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return JsMessage::Loading;
    };
    let Some(obj) = val.as_object() else {
        return JsMessage::Loading;
    };
    match obj.get("status").and_then(|v| v.as_str()) {
        Some("ok") => match parse_ok_payload(obj) {
            Ok(ok_data) => JsMessage::Ok(ok_data),
            Err(detail) => JsMessage::Invalid {
                detail: Some(detail.into()),
            },
        },
        Some("awaiting_confirm") => JsMessage::AwaitingConfirm,
        Some("auth") => {
            let host = obj
                .get("authHost")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 128)
                .map(str::to_owned);
            JsMessage::Auth { host }
        }
        Some("invalid") => {
            let detail = obj
                .get("detail")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 128)
                .map(str::to_owned);
            JsMessage::Invalid { detail }
        }
        _ => JsMessage::Loading,
    }
}

fn parse_ok_payload(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Result<CreditReaderOk, &'static str> {
    let lots_val = obj.get("lots").cloned().ok_or("missing_lots")?;
    let lots: Vec<CreditReaderLot> =
        serde_json::from_value(lots_val).map_err(|_| "invalid_lot_schema")?;

    let mut sum_total: u64 = 0;
    let mut sum_remaining: u64 = 0;
    for lot in &lots {
        if lot.total_minor == Some(0) {
            return Err("invalid_lot_amount");
        }
        if lot.total_minor.is_some_and(|tot| lot.remaining_minor > tot) {
            return Err("invalid_lot_amount");
        }
        if lot.perpetual && (lot.expires_on.is_some() || lot.expires_at.is_some()) {
            return Err("invalid_lot_expiry");
        }
        if let (Some(received), Some(expires)) = (lot.received_on, lot.expires_on) {
            if expires < received {
                return Err("invalid_lot_dates");
            }
        }
        sum_remaining = sum_remaining
            .checked_add(lot.remaining_minor)
            .ok_or("balance_overflow")?;
        if let Some(tot) = lot.total_minor {
            sum_total = sum_total.checked_add(tot).ok_or("balance_overflow")?;
        }
    }

    let total_minor = match obj.get("totalMinor") {
        None | Some(serde_json::Value::Null) => Some(sum_total),
        Some(v) => Some(v.as_u64().ok_or("invalid_total_minor")?),
    };
    let remaining_minor = match obj.get("remainingMinor") {
        None | Some(serde_json::Value::Null) => Some(sum_remaining),
        Some(v) => Some(v.as_u64().ok_or("invalid_remaining_minor")?),
    };
    if let (Some(rem), Some(tot)) = (remaining_minor, total_minor) {
        if rem > tot {
            return Err("invalid_pool_total");
        }
    }

    let organization = obj
        .get("organization")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64 && !s.contains('@'))
        .map(str::to_owned);

    Ok(CreditReaderOk {
        organization,
        total_minor,
        remaining_minor,
        lots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_dir_accepts_valid_relative_dirs_and_rejects_traversal() {
        let base = Path::new(r"C:\Users\Test\AppData\Local\QuotaMochi");
        assert_eq!(
            resolve_browser_dir(base, "openai-browser").unwrap(),
            base.join("openai-browser")
        );
        assert_eq!(
            resolve_browser_dir(base, "credit-browsers/workbuddy-ai").unwrap(),
            base.join("credit-browsers").join("workbuddy-ai")
        );
        assert_eq!(
            resolve_browser_dir(base, "credit-browsers/trae-ai-credits").unwrap(),
            base.join("credit-browsers").join("trae-ai-credits")
        );
        assert_eq!(
            resolve_browser_dir(base, "credit-browsers/trae-cn-credits").unwrap(),
            base.join("credit-browsers").join("trae-cn-credits")
        );

        for bad in [
            "",
            " ",
            ".",
            "..",
            "../escape",
            "credit-browsers/../../escape",
            "credit-browsers/./sub",
            "credit-browsers//sub",
            "credit-browsers/",
            r"C:\Windows\System32",
            "C:relative",
            r"\\server\share\dir",
            "/etc/passwd",
            r"\rooted",
            "openai-browser:ads",
            "bad*name",
            "trailing.",
            " openai-browser",
        ] {
            assert!(
                resolve_browser_dir(base, bad).is_err(),
                "expected rejection for browser_dir={bad:?}"
            );
        }
    }

    #[test]
    fn target_url_enforces_official_https_allowlist() {
        assert_eq!(
            validate_target_url(
                "https://platform.openai.com/settings/organization/billing/credit-grants?org=1#top"
            )
            .unwrap(),
            "https://platform.openai.com/settings/organization/billing/credit-grants"
        );
        assert_eq!(
            validate_target_url("https://www.workbuddy.ai/profile/plans-usage/").unwrap(),
            "https://www.workbuddy.ai/profile/plans-usage"
        );
        assert_eq!(
            validate_target_url("https://www.workbuddy.cn/profile/plans-usage").unwrap(),
            "https://www.workbuddy.cn/profile/plans-usage"
        );
        assert_eq!(
            validate_target_url("https://www.trae.ai/account-setting#usage").unwrap(),
            "https://www.trae.ai/account-setting"
        );
        assert_eq!(
            validate_target_url("https://www.trae.cn/dashboard").unwrap(),
            "https://www.trae.cn/dashboard"
        );
        assert_eq!(
            window_title("trae-ai-credits"),
            "QuotaMochi · Trae | 登录后确认同步 · 关闭取消"
        );

        for bad in [
            "http://platform.openai.com/settings/organization/billing/credit-grants",
            "http://www.trae.ai/account-setting#usage",
            "https://platform.openai.com@evil.example/settings",
            "https://platform.openai.com.evil.example/settings",
            "https://evil.platform.openai.com/settings",
            "https://evil.trae.ai/account-setting#usage",
            "https://docs.trae.ai/ide/new-plans-and-billing",
            "https://www.trae.ai.evil.example/account-setting",
            "https://www.trae.ai:8443/account-setting",
            r"https://platform.openai.com\evil.example/settings",
            "https://platform.openai.com:8443/settings",
            "https://example.com/billing",
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
        ] {
            assert!(
                validate_target_url(bad).is_err(),
                "expected rejection for url={bad:?}"
            );
        }
    }

    #[test]
    fn target_url_matching_ignores_query_fragment_and_trailing_slash() {
        let norm = validate_target_url(
            "https://platform.openai.com/settings/organization/billing/credit-grants",
        )
        .unwrap();
        assert!(matches_target_url(
            "https://platform.openai.com/settings/organization/billing/credit-grants/?tab=all#grants",
            &norm
        ));
        assert!(!matches_target_url(
            "https://platform.openai.com/settings/organization/general",
            &norm
        ));
        assert!(!matches_target_url(
            "https://auth.openai.com/u/login/identifier",
            &norm
        ));
    }

    #[test]
    fn auth_host_detection_catches_login_redirects_without_false_positives() {
        assert_eq!(
            detect_auth_host("https://auth.openai.com/u/login/identifier?state=abc").as_deref(),
            Some("auth.openai.com")
        );
        assert_eq!(
            detect_auth_host("https://auth0.openai.com/authorize?client_id=x").as_deref(),
            Some("auth0.openai.com")
        );
        assert_eq!(
            detect_auth_host("https://platform.openai.com/login").as_deref(),
            Some("platform.openai.com")
        );
        assert_eq!(
            detect_auth_host("https://www.workbuddy.ai/u/login?next=/profile").as_deref(),
            Some("www.workbuddy.ai")
        );
        assert_eq!(
            detect_auth_host("https://acme.auth0.com/u/login").as_deref(),
            Some("acme.auth0.com")
        );

        assert_eq!(
            detect_auth_host(
                "https://platform.openai.com/settings/organization/billing/credit-grants"
            ),
            None
        );
        assert_eq!(
            detect_auth_host("https://www.workbuddy.ai/profile/plans-usage"),
            None
        );
        assert_eq!(
            detect_auth_host("https://www.trae.ai/login").as_deref(),
            Some("www.trae.ai")
        );
        assert_eq!(
            detect_auth_host("https://www.trae.ai/account-setting#usage"),
            None
        );
        assert_eq!(detect_auth_host("https://www.trae.cn/dashboard"), None);
    }

    #[test]
    fn parses_js_messages_across_all_states_and_validates_lots() {
        let ok_json = r#"{
            "status": "ok",
            "organization": "Acme Research",
            "totalMinor": 10000,
            "remainingMinor": 7525,
            "lots": [{
                "source": "grant",
                "totalMinor": 10000,
                "remainingMinor": 7525,
                "receivedOn": "2027-03-15",
                "expiresOn": "2027-04-15",
                "perpetual": false
            }]
        }"#;
        let JsMessage::Ok(ok) = parse_js_message(ok_json) else {
            panic!("expected ok payload");
        };
        assert_eq!(ok.organization.as_deref(), Some("Acme Research"));
        assert_eq!(ok.total_minor, Some(10000));
        assert_eq!(ok.remaining_minor, Some(7525));
        assert_eq!(ok.lots.len(), 1);
        assert_eq!(ok.lots[0].source.as_deref(), Some("grant"));

        // Valid empty grant table
        let empty_json = r#"{"status":"ok","organization":null,"totalMinor":0,"remainingMinor":0,"lots":[]}"#;
        let JsMessage::Ok(empty) = parse_js_message(empty_json) else {
            panic!("expected ok empty payload");
        };
        assert!(empty.lots.is_empty());
        assert_eq!(empty.remaining_minor, Some(0));

        // Interactive awaiting_confirm
        assert_eq!(
            parse_js_message(r#"{"status":"awaiting_confirm"}"#),
            JsMessage::AwaitingConfirm
        );

        // Auth message
        assert_eq!(
            parse_js_message(r#"{"status":"auth","authHost":"auth.openai.com"}"#),
            JsMessage::Auth {
                host: Some("auth.openai.com".into())
            }
        );

        // Malformed lot rejected (remaining > total)
        let bad_lot = r#"{
            "status": "ok",
            "totalMinor": 100,
            "remainingMinor": 200,
            "lots": [{
                "source": "grant",
                "totalMinor": 100,
                "remainingMinor": 200,
                "receivedOn": "2027-03-15",
                "expiresOn": "2027-04-15",
                "perpetual": false
            }]
        }"#;
        assert!(matches!(parse_js_message(bad_lot), JsMessage::Invalid { .. }));

        // Loading / null
        assert_eq!(parse_js_message("null"), JsMessage::Loading);
        assert_eq!(parse_js_message(r#"{"status":"loading"}"#), JsMessage::Loading);
    }

    #[test]
    fn outcome_round_trips_as_single_json_line() {
        let outcome = CreditReaderOutcome::AuthRequired {
            host: Some("auth.openai.com".into()),
        };
        let mut buf = Vec::new();
        web::write_json(&mut buf, &outcome).unwrap();
        let line = String::from_utf8(buf).unwrap();
        assert_eq!(line.matches('\n').count(), 1);
        let decoded: CreditReaderOutcome =
            web::read_json(&mut io::Cursor::new(line.as_bytes()), web::REQUEST_LIMIT)
                .unwrap()
                .unwrap();
        assert_eq!(decoded, outcome);
    }
}
