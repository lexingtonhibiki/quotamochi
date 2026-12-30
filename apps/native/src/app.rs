use std::{
    collections::{hash_map::RandomState, HashMap, HashSet, VecDeque},
    env,
    hash::BuildHasher,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use quota_adapters::{antigravity, credentials, opendesign::DeviceAuthorization, scheduler::Scheduler};
use quota_core::{
    config::{AccountConfig, CredentialRef, DataMode, Language, StudioColors, StudioPreset, ThemeRotation, WidgetInputMode, WindowPrefs},
    display::{resolve_display_items, DisplayEdit},
    dashboard::{self as web, Action as WebAction},
    state_machine::FetchOutcome,
    Density, QuotaSnapshot, Reset, Status, Theme,
};
use quota_storage::{AccountEdit, Storage};
use quota_win::{
    dialog,
    ipc::{self, Command, Profile, View},
    tray::Tray,
    window::{cursor_position, widget_click_through, widget_menu, widget_wake_chord, write_atomic},
};
use serde::Serialize;
use tokio::sync::mpsc as tokio_mpsc;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::{ElementState, MouseButton, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::WindowId,
};

pub use crate::model::Model;
use crate::{
    appearance::{self, Appearance},
    effects::EffectPreset,
    i18n,
    model::{discover_local_accounts, update_legacy_gog_label, BrowserLogin, Notice, NoticeKind},
    renderer::Renderer,
    ui::{self, burn::{self, Level, Playback, Preview}}, updates,
    widget_input::{Pointer, WidgetInput},
    web_dashboard,
};

mod dashboard;
mod grants;

type Reply = mpsc::SyncSender<Result<(), String>>;

struct Request {
    commands: VecDeque<Command>,
    reply: Option<Reply>,
}

impl Request {
    fn new(commands: Vec<Command>, reply: Option<Reply>) -> Self {
        Self {
            commands: commands.into(),
            reply,
        }
    }
}

enum Event {
    Credits(String, u64, quota_core::credits::CreditReaderOutcome),
    CreditHarness(
        String,
        u64,
        Result<quota_core::credits::CreditPoolSnapshot, &'static str>,
    ),
    Request(Request),
    WebRequest(u64, Option<web::HostMessage>),
    SnapshotUpdated(u64, QuotaSnapshot),
    AccountProbed(u64, Box<AccountProbe>, Result<QuotaSnapshot, String>),
    OpenDesignApproval(u64, String, String),
    AntigravityProbe { token: u64, outcome: FetchOutcome },
    ReleaseChecked(Result<quota_adapters::releases::Release, quota_adapters::releases::CheckError>),
    UpdateProgress(u64, u64, Option<u64>),
    UpdateVerifying(u64),
    UpdateDownloaded(
        u64,
        Result<PathBuf, quota_adapters::releases::DownloadError>,
    ),
    QuitAcknowledged,
}

struct AccountProbe {
    config: AccountConfig,
    previous: Option<AccountConfig>,
    key: Option<credentials::SecretString>,
    short_names: crate::model::ShortNameEdits,
}

impl AccountProbe {
    fn rebind(&self) -> bool {
        let config = &self.config;
        self.key.is_some() || self.previous.as_ref().is_none_or(|old| {
            old.account.provider != config.account.provider
                || old.credential != config.credential
                || old.harness != config.harness
                || old.base_url != config.base_url
                || old.cli_path != config.cli_path
                || !old.enabled && config.enabled
        })
    }
}

fn connection_problem(code: &str) -> String {
    match code {
        "credential_missing" => i18n::text("没有读取到凭据。请确认已登录、已粘贴密钥，或让应用重新读取环境变量。", "No credential was found. Check the local sign-in or pasted key, or restart the app after setting an environment variable.").into(),
        "auth_required" => i18n::text("平台拒绝了这份凭据。请核对账号与密钥，再试一次。", "The platform rejected the credential. Check the account and key, then retry.").into(),
        "opendesign_approval_unavailable" => i18n::text("暂时无法发起 OpenDesign 浏览器授权。请重试，或在其他连接方式中使用已有的额度授权。", "OpenDesign browser authorization is unavailable. Retry or use an existing quota grant under Other connection methods.").into(),
        "opendesign_approval_expired" => i18n::text("这次浏览器授权已过期，请重新点击连接。", "The browser authorization expired. Start the connection again.").into(),
        "opendesign_approval_denied" => i18n::text("浏览器中的授权未获批准。可以重新连接并选择正确的工作区。", "Browser approval was declined. You can retry and choose the correct workspace.").into(),
        "antigravity_timeout" | "antigravity_process_failed" => i18n::text("官方 CLI 未能返回额度。请检查网络并重试。", "The CLI could not return usage. Check the connection and retry.").into(),
        "antigravity_login_required" => i18n::text("官方 CLI 尚未登录。请打开 Antigravity 登录，完成浏览器授权后再测试。无需粘贴令牌。", "Sign in to the official Antigravity CLI in your browser, then test again. No token is needed.").into(),
        "entitlement_required" => i18n::text("已联系平台，该账号缺少套餐或额度查询权限。", "The account has no eligible plan or quota-reading permission.").into(),
        "timeout" | "network_error" => i18n::text("暂时没有连上用量接口。请检查连接，然后重试。", "Could not reach the quota endpoint. Check the connection and retry.").into(),
        "process_unavailable" => i18n::text("找不到本机程序。请在高级设置选择已安装的可执行文件。", "The local tool was not found. Choose its installed executable in advanced settings.").into(),
        _ => ui::problem_hint(Some(code)),
    }
}

struct PendingAntigravity {
    token: u64,
    from_form: bool,
    config: AccountConfig,
    previous: Option<AccountConfig>,
    short_names: crate::model::ShortNameEdits,
}

struct ActiveWindow {
    renderer: Renderer,
    opening: Option<Instant>,
    burn_visible: bool,
    pointer: Option<PhysicalPosition<f64>>,
    occluded: bool,
}

struct WidgetDrag {
    window: (i32, i32),
    cursor: (i32, i32),
}

enum SchedulerMsg {
    RefreshAll { force: bool },
    RefreshOne { id: String, force: bool },
    SetInterval(u64),
    Shutdown,
}

struct SchedulerHost {
    tx: tokio_mpsc::UnboundedSender<SchedulerMsg>,
    thread: Option<thread::JoinHandle<()>>,
}

impl SchedulerHost {
    fn spawn(
        profile_dir: &Path,
        configs: Vec<AccountConfig>,
        interval: u64,
        generation: u64,
        proxy: EventLoopProxy<Event>,
    ) -> Result<Self, String> {
        let enabled_configs: Vec<AccountConfig> =
            configs.into_iter().filter(|c| c.enabled).collect();
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let dir = profile_dir.to_path_buf();
        let thread = thread::Builder::new()
            .name("quota-scheduler".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err.to_string()));
                        return;
                    }
                };
                let storage = match Storage::open(&dir) {
                    Ok(s) => s,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                let ids: Vec<String> = enabled_configs
                    .iter()
                    .map(|c| c.account.id.clone())
                    .collect();
                let scheduler = match Scheduler::new(storage, enabled_configs, None, move |snap| {
                    let _ = proxy.send_event(Event::SnapshotUpdated(generation, snap.clone()));
                }) {
                    Ok(s) => s,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                scheduler.set_shared_interval(interval);
                let _ = ready_tx.send(Ok(()));
                runtime.block_on(async move {
                    let poll_handle = scheduler.start();
                    while let Some(msg) = rx.recv().await {
                        match msg {
                            SchedulerMsg::RefreshAll { force } => {
                                for id in &ids {
                                    let sched = scheduler.clone();
                                    let id = id.clone();
                                    tokio::spawn(async move {
                                        let _ = sched.refresh_now(&id, force).await;
                                    });
                                }
                            }
                            SchedulerMsg::RefreshOne { id, force } => {
                                let sched = scheduler.clone();
                                tokio::spawn(async move {
                                    let _ = sched.refresh_now(&id, force).await;
                                });
                            }
                            SchedulerMsg::SetInterval(seconds) => scheduler.set_shared_interval(seconds),
                            SchedulerMsg::Shutdown => break,
                        }
                    }
                    poll_handle.abort();
                });
            })
            .map_err(|e| e.to_string())?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx,
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err("Scheduler initialization aborted".into())
            }
        }
    }

    fn refresh_all(&self, force: bool) {
        let _ = self.tx.send(SchedulerMsg::RefreshAll { force });
    }

    fn refresh_one(&self, id: String, force: bool) {
        let _ = self.tx.send(SchedulerMsg::RefreshOne { id, force });
    }

    fn set_interval(&self, seconds: u64) {
        let _ = self.tx.send(SchedulerMsg::SetInterval(seconds));
    }
}

impl Drop for SchedulerHost {
    fn drop(&mut self) {
        let _ = self.tx.send(SchedulerMsg::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone, Copy)]
struct BurnSample {
    received: Instant,
    window_left: Duration,
    percent: f64,
    seconds: i64,
}

impl BurnSample {
    fn heat(
        self,
        meter_id: &str,
        sensitivity: u16,
        interval: Duration,
        now: Instant,
        previous: Option<burn::Heat>,
    ) -> Option<burn::Heat> {
        let level = burn::level_for_sample(meter_id, self.percent, self.seconds, sensitivity)?;
        let hold = interval.min(self.window_left);
        (now.saturating_duration_since(self.received) < hold)
            .then(|| burn::Heat::new(previous, self.received, level, hold, self.percent))
    }
}

struct App {
    grants: grants::Sync,
    profile_dir: PathBuf,
    storage: Storage,
    scheduler: Option<SchedulerHost>,
    scheduler_generation: u64,
    proxy: EventLoopProxy<Event>,
    model: Model,
    burn_samples: HashMap<String, [Option<BurnSample>; burn::METERS.len()]>,
    active: Option<ActiveWindow>,
    web: Option<web_dashboard::Dashboard>,
    web_generation: u64,
    web_state_requests: u64,
    web_account_editor: bool,
    recreate_count: u64,
    frame_count: u64,
    tray_attached: Arc<AtomicBool>,
    tray_language: Arc<AtomicU8>,
    startup_to_tray_ms: f64,
    first_frame_ms: Option<f64>,
    repaint_at: Option<Instant>,
    rotation_at: Option<Instant>,
    widget_resize_at: Option<Instant>,
    widget_drag: Option<WidgetDrag>,
    widget_input: WidgetInput,
    account_probe_sequence: u64,
    widget_refresh_attempts: HashMap<Option<String>, Instant>,
    pending_frame: Option<Command>,
    requests: VecDeque<Request>,
    antigravity_probe_serial: u64,
    antigravity_probe: Option<PendingAntigravity>,
    error: Option<String>,
}

pub fn run() -> Result<(), String> {
    let start = Instant::now();
    let commands = ipc::parse_args(env::args_os().skip(1))?;
    let profile = Profile::resolve().map_err(|error| error.to_string())?;
    let Some(_primary) = profile.acquire().map_err(|error| error.to_string())? else {
        return profile.send(&commands);
    };
    match &commands[..] {
        [Command::Quit | Command::CloseWindow | Command::DisableClickThrough] => return Ok(()),
        [Command::StateJson(_)] => return Err("No running native instance".into()),
        _ => {}
    }

    let mut storage = Storage::open(profile.dir())?;
    let mut theme = storage.theme()?.unwrap_or_else(ui::default_theme);
    let previous_prefs = storage.window_prefs()?;
    let mut configs = storage.account_configs()?;
    let mut configs_changed = update_legacy_gog_label(&mut configs);
    if previous_prefs.is_none()
        && configs.is_empty()
        && env::var_os("AI_QUOTA_PROFILE_DIR").is_none()
    {
        configs = discover_local_accounts(&configs);
        configs_changed = !configs.is_empty();
    }
    if configs_changed {
        storage.replace_account_configs(&configs)?;
    }
    let mut prefs = previous_prefs.unwrap_or(quota_core::config::WindowPrefs {
        data_mode: DataMode::Configured,
        ..Default::default()
    });
    if prefs.data_mode != DataMode::Configured {
        prefs.data_mode = DataMode::Configured;
        storage.save_window_prefs(&prefs)?;
    }
    let rotation = &mut prefs.theme_rotation;
    let palette_updated = migrate_unchanged_presets(&mut theme, rotation);
    let threshold_updated = ui::migrate_stock_threshold(&mut theme);
    if rotation.active.is_none() {
        let colors = StudioColors::from(&theme);
        let preset = ui::PRESETS.iter().find_map(|(id, preset)| {
            (theme.background.eq_ignore_ascii_case(preset.background)
                && theme.surface.eq_ignore_ascii_case(preset.surface)
                && theme.accent.eq_ignore_ascii_case(preset.accent)).then_some(*id)
        }).unwrap_or(StudioPreset::Personal);
        if preset == StudioPreset::Personal {
            rotation.colors.insert(preset, colors);
        }
        rotation.active = Some(preset);
        rotation.restart(Utc::now());
        storage.save_theme_and_window_prefs(&theme, &prefs)?;
    } else if palette_updated || threshold_updated {
        storage.save_theme(&theme)?;
    }
    i18n::set(prefs.language);
    let snapshots = storage.snapshots()?;
    let mut model = Model::from_persisted(theme, prefs, configs, snapshots);
    model.profile_isolated = env::var_os("AI_QUOTA_PROFILE_DIR").is_some();
    model.updates = updates::Updates::load(profile.dir());
    let saved_display = storage.display_config()?.unwrap_or_default();
    let catalog = quota_adapters::display::catalog(&model.configured_accounts(), &saved_display);
    model.display_config = storage.reconcile_display(&catalog)?;
    for id in model.configured_snapshots.keys() {
        if let Ok(Some(previous)) = storage.previous_snapshot(id) {
            model.previous_snapshots.insert(id.clone(), previous);
        }
    }
    match Appearance::read(&profile.dir().join(appearance::FILE), false) {
        Ok(saved) => {
            if let Some(bg) = &saved.background {
                match appearance::decode_png(&bg.png) {
                    Ok(image) => model.background = Some(image),
                    Err(text) => {
                        model.layout_notice = Some(Notice {
                            kind: NoticeKind::Error,
                            text,
                        })
                    }
                }
            }
            model.appearance = saved;
        }
        Err(text) => {
            model.layout_notice = Some(Notice {
                kind: NoticeKind::Error,
                text,
            })
        }
    }
    let launch_demo = commands
        .iter()
        .any(|command| matches!(command, Command::Demo));

    let event_loop = EventLoop::<Event>::with_user_event()
        .build()
        .map_err(|error| error.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let tray_proxy = event_loop.create_proxy();
    let tray_language = Arc::new(AtomicU8::new(model.prefs.language.to_u8()));
    let _tray = Tray::start(Arc::clone(&tray_language), move |command| {
        let _ = tray_proxy.send_event(Event::Request(Request::new(vec![command], None)));
    })
    .map_err(|error| format!("Tray startup: {error}"))?;
    let tray_attached = _tray.attached_flag();
    let startup_to_tray_ms = ms(start.elapsed());
    let pipe_proxy = event_loop.create_proxy();
    let quit_proxy = pipe_proxy.clone();
    profile
        .listen(
            move |commands| {
                let (send, receive) = mpsc::sync_channel(1);
                pipe_proxy
                    .send_event(Event::Request(Request::new(commands, Some(send))))
                    .map_err(|_| "Native event loop has exited".to_owned())?;
                receive
                    .recv()
                    .map_err(|_| "Native event loop dropped the request".to_owned())?
            },
            move || {
                let _ = quit_proxy.send_event(Event::QuitAcknowledged);
            },
        )
        .map_err(|error| format!("IPC startup: {error}"))?;

    let mut app = App {
        grants: grants::Sync::load(profile.dir(), &mut model),
        profile_dir: profile.dir().to_path_buf(),
        storage,
        scheduler: None,
        scheduler_generation: 0,
        proxy: event_loop.create_proxy(),
        model,
        burn_samples: HashMap::new(),
        active: None,
        web: None,
        web_generation: 0,
        web_state_requests: 0,
        web_account_editor: false,
        recreate_count: 0,
        frame_count: 0,
        tray_attached,
        tray_language,
        startup_to_tray_ms,
        first_frame_ms: None,
        repaint_at: None,
        rotation_at: None,
        widget_resize_at: None,
        widget_drag: None,
        widget_input: WidgetInput::default(),
        account_probe_sequence: 0,
        widget_refresh_attempts: HashMap::new(),
        pending_frame: None,
        requests: [Request::new(commands, None)].into(),
        antigravity_probe_serial: 0,
        antigravity_probe: None,
        error: None,
    };
    app.update_rotation_deadline();
    if !launch_demo {
        app.sync_scheduler();
        if app.model.updates.settings.check_on_startup {
            app.check_release();
        }
    }
    event_loop
        .run_app(&mut app)
        .map_err(|error| error.to_string())?;
    app.error.map_or(Ok(()), Err)
}

fn migrate_unchanged_presets(theme: &mut Theme, rotation: &ThemeRotation) -> bool {
    let old_presets = [
        (StudioPreset::Paper, "#F4F1EA", "#FBFAF6", "#0A7368"),
        (StudioPreset::Graphite, "#131211", "#1A1917", "#45C2B1"),
        (StudioPreset::Graphite, "#121317", "#1B1D23", "#3DD6B8"),
        (StudioPreset::Jade, "#0F1B1E", "#17282B", "#2FE6C8"),
    ];
    let Some((preset, _, _, _)) = old_presets.into_iter().find(|&(preset, bg, panel, accent)| {
        rotation.active.is_none_or(|active| active == preset)
            && !rotation.colors.contains_key(&preset)
            && theme.background.eq_ignore_ascii_case(bg)
            && theme.surface.eq_ignore_ascii_case(panel)
            && theme.accent.eq_ignore_ascii_case(accent)
    }) else {
        return false;
    };
    let next = ui::preset_theme(preset, theme, rotation);
    if *theme == next {
        return false;
    }
    *theme = next;
    true
}

impl App {
    fn sync_display(&mut self) {
        if let Err(error) = self.reload_display() {
            self.model.display_notice = Some(crate::i18n::format!(
                "无法更新额度账本（{error}）。",
                "Could not update the quota ledger ({error})."
            ));
        }
    }

    fn reload_display(&mut self) -> Result<(), String> {
        let current = self.storage.display_config()?.unwrap_or_default();
        let catalog = quota_adapters::display::catalog(&self.model.configured_accounts(), &current);
        self.model.display_config = self.storage.reconcile_display(&catalog)?;
        self.sync_widget_size(false);
        Ok(())
    }

    fn reload_accounts(&mut self) -> Result<(), String> {
        let configs = self.storage.account_configs()?;
        let snapshots = self.storage.snapshots()?;
        self.model.configured_configs = configs;
        self.model.configured_snapshots = snapshots
            .into_iter()
            .map(|snapshot| (snapshot.account.id.clone(), snapshot))
            .collect();
        self.model.previous_snapshots.clear();
        self.model.heat.clear();
        self.burn_samples.clear();
        self.sync_scheduler();
        self.sync_widget_fonts();
        self.redraw();
        Ok(())
    }

    fn reload_credits(&mut self) -> Result<(), String> {
        self.grants = grants::Sync::load(&self.profile_dir, &mut self.model);
        self.sync_widget_size(false);
        self.sync_widget_fonts();
        self.redraw();
        Ok(())
    }

    fn current_font_request(&self) -> quota_win::fonts::FontRequest {
        let mut req = quota_win::fonts::FontRequest::for_language(self.model.prefs.language.to_u8());
        for config in &self.model.configured_configs {
            req = req.with_scanned_text([
                config.account.alias.as_str(),
                config.account.name.as_str(),
            ]);
        }
        for entry in &self.model.active_display_config().items {
            req = req.with_scanned_text(
                entry
                    .alias
                    .as_deref()
                    .into_iter()
                    .chain(entry.short_alias.as_deref()),
            );
        }
        for pool in self.model.active_credit_pools() {
            req = req.with_scanned_text([
                pool.label.as_str(),
                pool.short_label.as_str(),
            ]);
        }
        req
    }

    fn sync_widget_fonts(&mut self) {
        let request = self.current_font_request();
        if let Some(active) = &mut self.active {
            let _ = active.renderer.sync_fonts(request);
        }
    }

    fn edit_display(&mut self, revision: u64, edit: &DisplayEdit) {
        let result = if self.model.is_demo() {
            let mut config = self.model.demo_display.clone();
            let result = if revision != config.revision {
                Err("DISPLAY_REVISION_CONFLICT")
            } else {
                config.apply(edit).and_then(|changed| {
                    if changed {
                        config.next_revision()?;
                    }
                    Ok(())
                })
            };
            result
                .map(|()| self.model.demo_display = config)
                .map_err(String::from)
        } else {
            self.storage
                .edit_display(Some(revision), edit, false)
                .map(|(config, _)| self.model.display_config = config)
        };
        self.model.display_notice = match result {
            Ok(()) => None,
            Err(error) if error == "DISPLAY_REVISION_CONFLICT" => {
                self.sync_display();
                Some(crate::i18n::tr("额度账本已在另一处更新，请按当前顺序重新操作。").into())
            }
            Err(error) => Some(crate::i18n::format!(
                "无法保存额度账本（{error}）。",
                "Could not save the quota ledger ({error})."
            )),
        };
        self.sync_widget_size(false);
        self.redraw();
    }

    fn sync_scheduler(&mut self) {
        self.sync_display();
        self.scheduler = None;
        if self.model.usage_history.is_some() {
            self.load_usage_history();
        }
        self.scheduler_generation += 1;
        let has_enabled = self.model.configured_configs.iter().any(|c| c.enabled);
        if !self.model.is_demo() && has_enabled {
            if let Ok(host) = SchedulerHost::spawn(
                &self.profile_dir,
                self.model.configured_configs.clone(),
                self.model.appearance.sample_interval_seconds,
                self.scheduler_generation,
                self.proxy.clone(),
            ) {
                self.scheduler = Some(host);
            }
        }
    }

    fn load_usage_history(&mut self) {
        use crate::usage_history::UsageHistory;
        self.model.usage_history = self.storage.quota_history(UsageHistory::since(Utc::now()))
            .ok().map(UsageHistory::load);
    }

    fn open_web(&mut self, view: View) -> Result<(), String> {
        let page = dashboard::page_for_view(view);
        if let Some(dashboard) = &mut self.web {
            if dashboard.running() && dashboard.send(web::Reply::Focus { page }) {
                return Ok(());
            }
        }
        self.web = None;
        self.end_web_account_editor();
        self.web_generation = self.web_generation.wrapping_add(1);
        let generation = self.web_generation;
        let proxy = self.proxy.clone();
        let startup = web::Startup {
            api_version: web::API_VERSION,
            page,
            language: self.model.prefs.language.code().into(),
            width: self.model.prefs.dashboard_w,
            height: self.model.prefs.dashboard_h,
            profile: self.profile_dir.clone(),
        };
        self.web = Some(web_dashboard::Dashboard::start(startup, generation, move |request| {
            proxy.send_event(Event::WebRequest(generation, request)).is_ok()
        }).map_err(|error| error.to_string())?);
        self.load_usage_history();
        Ok(())
    }

    fn open_web_or_notify(&mut self, view: View) -> Result<(), String> {
        self.open_web(view).inspect_err(|_| {
            self.notify_webview2_unavailable();
        })
    }

    fn notify_webview2_unavailable(&mut self) {
        let owner = self
            .active
            .as_ref()
            .map(|active| active.renderer.hwnd_raw());
        let lang_idx = self.model.prefs.language.to_u8();
        let (_, body) = dialog::webview2_missing_copy(lang_idx);
        let _ = dialog::show_webview2_missing(owner, lang_idx);
        self.model.layout_notice = Some(Notice {
            kind: NoticeKind::Error,
            text: body.into(),
        });
        self.redraw();
    }

    fn set_widget_ball(&mut self, enabled: bool) -> Result<(), String> {
        if self.model.appearance.widget.compact_ball != enabled {
            let mut appearance = self.model.appearance.clone();
            appearance.widget.compact_ball = enabled;
            self.apply_appearance(appearance, false)?;
        }
        Ok(())
    }

    fn show_widget(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        if self.active.is_none() {
            self.model.system_reduced_motion = quota_win::window::reduce_motion();
            self.model.hud_return_at = None;
        }
        self.save_widget_size();
        self.widget_drag = None;
        self.sync_widget_size(false);
        let columns = self.model.widget_columns;
        let widget = columns.sized(&self.model.appearance.widget);
        let initial_passthrough =
            self.model.prefs.effective_widget_input_mode() != WidgetInputMode::Interactive;
        let widget_pos = self.widget_pos();
        if let Some(active) = &mut self.active {
            if !active.renderer.expand_widget(&widget, !initial_passthrough) {
                return Err(crate::i18n::tr("无法展开悬浮窗。").into());
            }
            active.renderer.set_title();
            active.renderer.window.set_minimized(false);
        } else {
            self.model.click_through = false;
            let opening = Instant::now();
            let font_request = self.current_font_request();
            let renderer = Renderer::new(
                event_loop,
                self.model.pinned,
                widget_pos,
                &widget,
                initial_passthrough,
                font_request,
            )?;
            self.active = Some(ActiveWindow {
                renderer,
                opening: Some(opening),
                burn_visible: false,
                pointer: None,
                occluded: false,
            });
            self.recreate_count += 1;
            self.first_frame_ms = None;
        }
        if let Some(active) = &mut self.active {
            active
                .renderer
                .size_widget(&widget, columns.min_width(), false);
        }
        self.model.prefs.last_view = "widget".into();
        let _ = self.storage.save_window_prefs(&self.model.prefs);
        self.update_widget_input(Instant::now());
        self.redraw();
        Ok(())
    }

    pub(super) fn has_visible_window(&self) -> bool {
        let native_visible = self.active.as_ref().is_some_and(|active| {
            !active.occluded && active.renderer.window.is_minimized() != Some(true)
        });
        native_visible || self.web.is_some()
    }

    fn widget_pos(&self) -> Option<(i32, i32)> {
        self.model.prefs.widget_x.zip(self.model.prefs.widget_y)
    }

    fn redraw(&self) {
        if let Some(active) = &self.active {
            active.renderer.window.request_redraw();
        }
    }

    fn set_widget_input(&mut self, mode: WidgetInputMode, key_wake: bool) -> Result<(), String> {
        let mut prefs = self.model.prefs.clone();
        prefs.widget_input_before_passthrough = None;
        prefs.widget_input_mode = mode;
        prefs.widget_input_suspended = false;
        prefs.widget_key_wake = key_wake;
        self.apply_widget_input(prefs, false)
    }

    fn apply_widget_input(&mut self, prefs: WindowPrefs, confirm: bool) -> Result<(), String> {
        let mode = prefs.effective_widget_input_mode();
        let saved = self.storage.save_window_prefs(&prefs);
        // The tray can recover this session even if saving preferences fails.
        if saved.is_ok() || mode == WidgetInputMode::Interactive {
            self.model.prefs = prefs;
            self.widget_input = WidgetInput::default();
            let now = Instant::now();
            if confirm && mode != WidgetInputMode::Interactive {
                self.widget_input.confirm_passthrough(now, widget_wake_chord());
            }
            self.update_widget_input(now);
        }
        self.redraw();
        saved
    }

    fn recover_widget_input(&mut self) -> Result<(), String> {
        let mut prefs = self.model.prefs.clone();
        prefs.widget_input_suspended = prefs.widget_input_mode != WidgetInputMode::Interactive;
        self.apply_widget_input(prefs, false)
    }

    fn change_widget_input(&mut self, mode: WidgetInputMode, key_wake: bool) {
        if let Err(text) = self.set_widget_input(mode, key_wake) {
            self.model.layout_notice = Some(Notice {
                kind: NoticeKind::Error,
                text,
            });
            self.redraw();
        }
    }

    fn update_widget_input(&mut self, now: Instant) {
        let Some(active) = self.active.as_ref() else {
            self.widget_input = WidgetInput::default();
            self.model.click_through = false;
            self.model.widget_toolbar = false;
            self.model.widget_awake = false;
            return;
        };
        let visible = !active.occluded;
        let renderer = &active.renderer;
        let base = self.model.appearance.widget.opacity;
        let mode = self.model.prefs.effective_widget_input_mode();
        let key_wake = self.model.prefs.widget_key_wake;
        if renderer.docked_edge().is_some() {
            self.widget_input = WidgetInput::default();
            self.model.click_through = mode != WidgetInputMode::Interactive;
            self.model.widget_toolbar = false;
            self.model.widget_awake = false;
            renderer.update_widget_effects(self.model.click_through, base);
            return;
        }
        let (inside, near, within_mid, cursor) = if !visible {
            (false, false, false, None)
        } else if WidgetInput::needs_cursor(mode, key_wake) {
            cursor_position()
                .zip(quota_win::snap::widget_rect(renderer.hwnd_raw()))
                .map(|((x, y), rect)| {
                    let contains = |margin| {
                        x >= rect.left - margin
                            && x < rect.right + margin
                            && y >= rect.top - margin
                            && y < rect.bottom + margin
                    };
                    (
                        contains(0),
                        contains((48.0 * renderer.window.scale_factor()).round() as i32),
                        contains(WidgetInput::MID_DISTANCE_PX),
                        Some((x, y)),
                    )
                })
                .unwrap_or_default()
        } else {
            (active.pointer.is_some(), false, false, None)
        };
        let pointer = Pointer {
            inside,
            near,
            chord: mode != WidgetInputMode::Interactive
                && key_wake
                && inside
                && widget_wake_chord(),
            busy: self.widget_drag.is_some() || renderer.pointer_down(),
        };
        let state = self.widget_input.update_with_cursor(
            mode,
            key_wake,
            base,
            pointer,
            within_mid,
            cursor,
            now,
        );
        if !visible {
            self.widget_input.next = None;
        }
        if !renderer.update_widget_effects(state.click_through, state.opacity) {
            self.model.layout_notice = Some(Notice {
                kind: NoticeKind::Error,
                text: crate::i18n::tr("无法切换悬浮窗穿透状态。").into(),
            });
            return;
        }
        if (state.click_through, state.toolbar, state.awake)
            != (
                self.model.click_through,
                self.model.widget_toolbar,
                self.model.widget_awake,
            )
        {
            self.model.click_through = state.click_through;
            self.model.widget_toolbar = state.toolbar;
            self.model.widget_awake = state.awake;
            renderer.window.request_redraw();
        }
    }

    fn close(&mut self, event_loop: &ActiveEventLoop) {
        self.save_widget_size();
        if let Some(active) = &self.active {
            if let Some((x, y)) = active.renderer.window_origin() {
                self.model.prefs.widget_x = Some(x);
                self.model.prefs.widget_y = Some(y);
            }
            let _ = self.storage.save_window_prefs(&self.model.prefs);
        }
        self.model.click_through = false;
        self.model.widget_toolbar = false;
        self.model.widget_awake = false;
        self.widget_input = WidgetInput::default();
        self.widget_drag = None;
        self.active = None;
        if self.web.is_none() {
            self.model.usage_history = None;
        }
        self.repaint_at = None;
        event_loop.set_control_flow(ControlFlow::Wait);
        if self.pending_frame.take().is_some() {
            self.finish_request(Err(
                "Window closed before rendering the requested frame".into()
            ));
        }
    }

    fn refresh_all(&mut self) {
        let now = Utc::now();
        if self.model.is_demo() {
            self.model.mock_batch.refresh_demo(now);
            self.model.refresh_demo_credit_pools(now);
        } else {
            self.refresh_credit_pools();
        }
        if let Some(scheduler) = &self.scheduler {
            scheduler.refresh_all(true);
        }
    }

    fn refresh_widget(&mut self, account: Option<String>) {
        let now = Instant::now();
        self.widget_refresh_attempts
            .retain(|_, last| now.duration_since(*last) < Duration::from_secs(5));
        let ready = !self.widget_refresh_attempts.contains_key(&None)
            && !self.widget_refresh_attempts.contains_key(&account);
        if ready {
            self.widget_refresh_attempts.insert(account.clone(), now);
            if self.model.is_demo() {
                self.model.mock_batch.refresh_demo(Utc::now());
            } else if let Some(scheduler) = &self.scheduler {
                if let Some(id) = account.as_ref() {
                    scheduler.refresh_one(id.clone(), false);
                } else {
                    scheduler.refresh_all(false);
                }
            }
        }
        self.model.widget_refresh = Some((now, account, ready));
        self.redraw();
    }

    fn commit_theme(&mut self, theme: Theme, prefs: WindowPrefs, animate: bool) -> Result<(), String> {
        self.storage.save_theme_and_window_prefs(&theme, &prefs)?;
        self.model.prefs = prefs;
        let colors_changed = StudioColors::from(&self.model.theme) != StudioColors::from(&theme);
        if animate && colors_changed {
            self.theme_wipe();
        }
        self.model.theme = theme;
        self.model.pinned = self.model.prefs.pinned;
        self.update_rotation_deadline();
        self.redraw();
        Ok(())
    }

    fn apply_theme_preset(&mut self, preset: StudioPreset) -> Result<(), String> {
        let mut prefs = self.model.prefs.clone();
        let rotation = &mut prefs.theme_rotation;
        let theme = ui::preset_theme(preset, &self.model.theme, rotation);
        rotation.active = Some(preset);
        rotation.restart(Utc::now());
        self.commit_theme(theme, prefs, true)
    }

    fn theme_wipe(&mut self) {
        if !self.model.reduce_motion() {
            if let Some(active) = self.active.as_mut().filter(|active| {
                !active.occluded && active.renderer.window.is_minimized() != Some(true)
            }) {
                active.renderer.start_theme_wipe();
            }
        }
    }

    fn update_rotation_deadline(&mut self) {
        let rotation = &self.model.prefs.theme_rotation;
        self.rotation_at = rotation.next_at.filter(|_| rotation.enabled && !rotation.candidates().is_empty())
            .and_then(|at| Instant::now().checked_add((at - Utc::now()).to_std().unwrap_or_default()));
    }

    fn set_theme_rotation(&mut self, mut rotation: ThemeRotation) -> Result<(), String> {
        let current = &self.model.prefs.theme_rotation;
        if current.days != rotation.days || current.enabled != rotation.enabled || current.included != rotation.included {
            rotation.restart(Utc::now());
        }
        let mut prefs = self.model.prefs.clone();
        prefs.theme_rotation = rotation;
        self.storage.save_theme_rotation(&prefs.theme_rotation)?;
        self.model.prefs = prefs;
        if self.model.reduce_motion() {
            if let Some(active) = &mut self.active {
                active.renderer.stop_theme_wipe();
            }
        }
        self.update_rotation_deadline();
        self.redraw();
        Ok(())
    }

    fn rotate_theme(&mut self) -> Result<(), String> {
        let choices = self.model.prefs.theme_rotation.candidates();
        if choices.is_empty() {
            return Err(i18n::text("请选择另一套可轮换的主题。", "Select another theme for rotation.").into());
        }
        let pick = RandomState::new().hash_one(Utc::now().timestamp_millis()) % choices.len() as u64;
        self.model.system_reduced_motion = quota_win::window::reduce_motion();
        self.apply_theme_preset(choices[pick as usize])
    }

    fn theme_result(&mut self, result: Result<(), String>) {
        self.model.layout_notice = result.err().map(|text| Notice {
            kind: NoticeKind::Error,
            text,
        });
        self.redraw();
    }

    fn toggle_burn_snooze(&mut self) {
        self.model.burn_paused_until = (!self.model.burn_paused())
            .then(|| Instant::now() + Duration::from_secs(3600));
        self.redraw();
    }

    fn widget_menu(&mut self, event_loop: &ActiveEventLoop) {
        let Some(active) = self.active.as_ref().filter(|active| {
            active.renderer.docked_edge().is_none() && !self.model.click_through
        }) else {
            return;
        };
        let prefs = &self.model.prefs;
        let mode = prefs.widget_input_mode;
        let wake = prefs.widget_key_wake;
        let mut rows = vec![
            (
                crate::i18n::tr("普通"),
                mode == WidgetInputMode::Interactive,
                Some(ui::Action::SetWidgetInput(
                    WidgetInputMode::Interactive,
                    wake,
                )),
            ),
            (
                crate::i18n::tr("点击穿透"),
                mode == WidgetInputMode::PassThrough,
                Some(ui::Action::SetWidgetInput(
                    WidgetInputMode::PassThrough,
                    wake,
                )),
            ),
            (
                crate::i18n::tr("自动闪避"),
                mode == WidgetInputMode::AutoDodge,
                Some(ui::Action::SetWidgetInput(WidgetInputMode::AutoDodge, wake)),
            ),
            (
                crate::i18n::tr("允许左 Ctrl + 左 Alt 临时操作"),
                wake,
                Some(ui::Action::SetWidgetInput(mode, !wake)),
            ),
            (
                crate::i18n::tr("纯显示 · 从托盘解锁"),
                false,
                Some(ui::Action::SetWidgetInput(
                    WidgetInputMode::PassThrough,
                    false,
                )),
            ),
            ("", false, None),
        ];
        for (preset, _) in ui::PRESETS {
            let selected = Some(preset) == self.model.prefs.theme_rotation.active;
            rows.push((
                ui::preset_name(preset),
                selected,
                Some(ui::Action::ApplyThemePreset(preset)),
            ));
        }
        let mut appearance = self.model.appearance.clone();
        appearance.burn_effect = !appearance.burn_effect;
        for (label, scale) in [
            (crate::i18n::tr("缩放 90%"), 90),
            (crate::i18n::tr("缩放 100%"), 100),
            (crate::i18n::tr("缩放 115%"), 115),
        ] {
            let mut layout = self.model.appearance.clone();
            layout.widget.scale = scale;
            rows.push((
                label,
                self.model.appearance.widget.scale == scale,
                Some(ui::Action::UpdateAppearance(layout)),
            ));
        }
        rows.extend([
            ("", false, None),
            (
                crate::i18n::tr("置顶"),
                self.model.pinned,
                Some(ui::Action::TogglePin),
            ),
            (
                crate::i18n::tr("消耗粒子特效"),
                self.model.appearance.burn_effect,
                Some(ui::Action::UpdateAppearance(appearance)),
            ),
            (
                i18n::text("立即换主题", "Rotate theme now"),
                false,
                Some(ui::Action::RotateTheme),
            ),
            (
                if self.model.burn_paused() {
                    i18n::text("恢复动效", "Resume effects")
                } else {
                    i18n::text("暂停动效 1 小时", "Pause effects for 1 hour")
                },
                self.model.burn_paused(),
                Some(ui::Action::ToggleBurnSnooze),
            ),
            (
                i18n::text("外观与设置", "Appearance & settings"),
                false,
                Some(ui::Action::Show(View::WidgetSettings)),
            ),
            (
                if self.model.appearance.widget.compact_ball {
                    i18n::text("还原悬浮窗", "Restore floating widget")
                } else {
                    i18n::text("收成悬浮球", "Switch to floating ball")
                },
                self.model.appearance.widget.compact_ball,
                Some(ui::Action::SetWidgetBall(
                    !self.model.appearance.widget.compact_ball,
                )),
            ),
            (
                crate::i18n::tr("隐藏到托盘"),
                false,
                Some(ui::Action::Close),
            ),
        ]);
        let labels = rows
            .iter()
            .map(|(label, checked, _)| (*label, *checked))
            .collect::<Vec<_>>();
        let picked = widget_menu(active.renderer.hwnd_raw(), &labels);
        if let Some(action) = picked.and_then(|index| rows.get_mut(index)?.2.take()) {
            self.handle_actions(event_loop, vec![action]);
        }
    }

    fn toggle_widget_appearance(&mut self) {
        let _ = self.open_web_or_notify(View::WidgetSettings);
    }

    fn finish_widget_drag(&mut self) {
        let Some(drag) = self.widget_drag.take() else {
            return;
        };
        self.save_widget_size();
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if active.renderer.window_origin() == Some(drag.window) {
            return;
        }
        if self.model.prefs.snap_enabled && !self.model.click_through {
            let collapse = self.model.prefs.effective_widget_input_mode() == WidgetInputMode::Interactive
                && !self.model.prefs.keep_expanded_at_edge;
            active.renderer.settle_widget_drag(collapse);
        }
        if let Some((x, y)) = active.renderer.window_origin() {
            self.model.prefs.widget_x = Some(x);
            self.model.prefs.widget_y = Some(y);
            let _ = self.storage.save_window_prefs(&self.model.prefs);
        }
    }

    fn process_requests(&mut self, event_loop: &ActiveEventLoop) {
        while self.pending_frame.is_none() && !event_loop.exiting() {
            let Some(request) = self.requests.front_mut() else {
                return;
            };
            let Some(command) = request.commands.pop_front() else {
                self.finish_request(Ok(()));
                continue;
            };
            let result = match command {
                Command::Tray => Ok(()),
                Command::WebDashboard | Command::WebPage(_) => {
                    let view = match command {
                        Command::WebPage(view) => view,
                        _ => View::Dashboard,
                    };
                    self.open_web_or_notify(view)
                }
                Command::Show(View::Widget) => self.show_widget(event_loop).map(|()| {
                    self.pending_frame = Some(Command::Show(View::Widget));
                }),
                Command::Show(view) => self.open_web_or_notify(view),
                Command::CloseWindow => {
                    self.close(event_loop);
                    Ok(())
                }
                Command::Refresh => {
                    self.refresh_all();
                    self.redraw();
                    Ok(())
                }
                Command::ConnectLocal => self.connect_local_accounts().map(|_| self.redraw()),
                Command::ReloadDisplay => self.reload_display().map(|()| {
                    self.sync_widget_fonts();
                    self.redraw();
                }),
                Command::ReloadAccounts => self.reload_accounts(),
                Command::ReloadCredits => self.reload_credits(),
                Command::ConnectAntigravity => {
                    self.start_antigravity_probe(false).map(|()| self.redraw())
                }
                Command::Demo | Command::Configured => {
                    self.set_demo(matches!(command, Command::Demo));
                    Ok(())
                }
                Command::PreviewBurn => {
                    self.preview_burn();
                    Ok(())
                }
                Command::StopPreview => {
                    self.stop_preview();
                    Ok(())
                }
                Command::RotateTheme => self.rotate_theme(),
                Command::SnoozeBurn => {
                    self.toggle_burn_snooze();
                    Ok(())
                }
                Command::SetLanguage(code) => Language::parse(&code)
                    .ok_or_else(|| format!("Unsupported language `{code}`"))
                    .and_then(|language| self.set_language(language)),
                Command::SetReducedMotion(reduced) => {
                    let mut rotation = self.model.prefs.theme_rotation.clone();
                    rotation.reduce_motion = reduced;
                    self.set_theme_rotation(rotation)
                }
                Command::ImportLayout(ref path) => self.import_layout_path(path),
                Command::ImportEffects(path) => self.import_effects(&path),
                Command::ExportEffects(path) => self.model.appearance.effects.write(&path),
                Command::SetClickThrough(enabled) => {
                    let mode = if enabled {
                        WidgetInputMode::PassThrough
                    } else {
                        WidgetInputMode::Interactive
                    };
                    self.set_widget_input(mode, self.model.prefs.widget_key_wake)
                }
                Command::AutoDodge => self
                    .set_widget_input(WidgetInputMode::AutoDodge, self.model.prefs.widget_key_wake),
                Command::LockClickThrough => self
                    .set_widget_input(WidgetInputMode::PassThrough, false)
                    .and_then(|()| self.show_widget(event_loop)),
                Command::DisableClickThrough => self.recover_widget_input(),
                Command::ImportTheme(path) => self.import_theme_path(&path).map(|()| {
                    self.redraw();
                }),
                Command::ExportTheme(path) => self.export_theme_path(&path),
                Command::Quit => {
                    self.close(event_loop);
                    let remote = self
                        .requests
                        .front()
                        .is_some_and(|request| request.reply.is_some());
                    self.finish_request(Ok(()));
                    if !remote {
                        event_loop.exit();
                    }
                    return;
                }
                Command::Capture(ref path) => {
                    if !path.is_absolute() {
                        Err("Capture path must be absolute".into())
                    } else {
                        let result = if let Some(active) = &self.active {
                            active.renderer.window.set_minimized(false);
                            self.redraw();
                            Ok(())
                        } else {
                            self.show_widget(event_loop)
                        };
                        result.map(|()| self.pending_frame = Some(command))
                    }
                }
                Command::StateJson(path) => self.write_state(&path),
            };
            if let Err(error) = result {
                self.finish_request(Err(error));
            }
        }
    }

    fn preview_burn(&mut self) {
        self.model.preview_burn = Some(Preview {
            start: Instant::now(),
            playback: Playback::Once(Level::Blaze),
        });
        self.redraw();
    }

    fn stop_preview(&mut self) {
        self.model.preview_burn = None;
        self.redraw();
    }

    fn set_language(&mut self, language: Language) -> Result<(), String> {
        let changed = self.model.prefs.language != language;
        let mut prefs = self.model.prefs.clone();
        prefs.language = language;
        self.storage.save_window_prefs(&prefs)?;
        self.model.prefs = prefs;
        i18n::set(language);
        if changed {
            self.model.layout_notice = None;
        }
        self.tray_language
            .store(language.to_u8(), Ordering::Relaxed);
        self.refresh_credit_pools();
        self.sync_widget_fonts();
        if let Some(active) = &self.active {
            active.renderer.set_title();
        }
        self.redraw();
        Ok(())
    }

    fn import_effects(&mut self, path: &Path) -> Result<(), String> {
        let preset = EffectPreset::read(path)?;
        let mut appearance = self.model.appearance.clone();
        appearance.effects = preset;
        self.apply_appearance(appearance, false)?;
        Ok(())
    }

    fn update_heat(&mut self, snapshot: &QuotaSnapshot, previous: Option<&QuotaSnapshot>) {
        let id = &snapshot.account.id;
        let last = self.model.configured_snapshots.get(id);
        if !self.model.appearance.burn_effect
            || snapshot.status != Status::Healthy
            || snapshot.observed_at <= last.and_then(|old| old.observed_at)
        {
            self.model.heat.remove(id);
            self.burn_samples.remove(id);
            return;
        }
        let utc = Utc::now();
        let now = Instant::now();
        let old_heat = self.model.heat.get(id).copied().unwrap_or_default();
        let sensitivity = self.model.appearance.effects.sensitivity;
        let interval = Duration::from_secs(self.model.appearance.sample_interval_seconds);
        let mut samples = [None; burn::METERS.len()];
        let mut next = [None; burn::METERS.len()];
        for (index, meter_id) in burn::METERS.into_iter().enumerate() {
            let Some(meter) = snapshot.meters.iter().find(|meter| meter.id == meter_id) else {
                continue;
            };
            let Reset::At { at } = meter.reset else { continue };
            let Ok(window_left) = (at - utc).to_std() else { continue };
            let same_window = last.is_some_and(|last| {
                last.meters.iter().any(|meter| {
                    meter.id == meter_id && matches!(meter.reset, Reset::At { at: old } if old == at)
                })
            });
            let old = old_heat[index].filter(|_| same_window);
            samples[index] = previous
                .and_then(|previous| ui::recent_usage(previous, snapshot, meter, utc))
                .map(|change| BurnSample {
                    received: now,
                    window_left,
                    percent: change.percent,
                    seconds: change.seconds,
                });
            next[index] = samples[index].and_then(|sample| {
                sample.heat(meter_id, sensitivity, interval, now, old)
            });
        }
        if samples.iter().any(Option::is_some) {
            self.burn_samples.insert(id.clone(), samples);
        } else {
            self.burn_samples.remove(id);
        }
        if next.iter().any(Option::is_some) {
            self.model.heat.insert(id.clone(), next);
        } else {
            self.model.heat.remove(id);
        }
    }

    fn reclassify_heat(&mut self, appearance: &Appearance) {
        let now = Instant::now();
        let previous_interval = Duration::from_secs(self.model.appearance.sample_interval_seconds);
        let interval = Duration::from_secs(appearance.sample_interval_seconds);
        self.burn_samples.retain(|_, samples| {
            for sample in samples.iter_mut() {
                *sample = sample.filter(|s| now.duration_since(s.received) < previous_interval.min(s.window_left));
            }
            samples.iter().any(Option::is_some)
        });
        self.model.heat = self.burn_samples.iter().filter_map(|(id, samples)| {
            let old = self.model.heat.get(id).copied().unwrap_or_default();
            let heat = std::array::from_fn(|index| {
                samples[index]?.heat(burn::METERS[index], appearance.effects.sensitivity, interval, now, old[index])
            });
            heat.iter().any(Option::is_some).then(|| (id.clone(), heat))
        }).collect();
    }

    fn set_demo(&mut self, enabled: bool) {
        if self.model.demo_open == enabled {
            return;
        }
        self.model.demo_open = enabled;
        if enabled {
            self.model.refresh_demo_credit_pools(Utc::now());
        } else {
            self.refresh_credit_pools();
        }
        self.model.preview_burn = enabled.then(|| Preview {
            start: Instant::now(),
            playback: Playback::Automatic,
        });
        self.model.display_notice = None;
        self.model.heat.clear();
        self.burn_samples.clear();
        self.sync_scheduler();
        self.sync_widget_fonts();
        self.redraw();
    }

    fn import_layout_path(&mut self, path: &Path) -> Result<(), String> {
        let appearance = Appearance::read(path, true)?;
        self.apply_appearance(appearance, true)?;
        self.model.layout_notice = Some(Notice {
            kind: NoticeKind::Success,
            text: crate::i18n::tr("布局已应用。").into(),
        });
        Ok(())
    }

    fn change_appearance(&mut self, appearance: Appearance) {
        self.model.layout_notice =
            self.apply_appearance(appearance, false)
                .err()
                .map(|text| Notice {
                    kind: NoticeKind::Error,
                    text,
                });
        self.redraw();
    }

    fn check_release(&mut self) {
        if self.model.updates.status.is_busy() {
            return;
        }
        let repo = updates::release_repository();
        self.model.updates.status = updates::Status::Checking;
        let proxy = self.proxy.clone();
        if thread::Builder::new()
            .name("quota-release-check".into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| quota_adapters::releases::CheckError::ClientInit)
                    .and_then(|runtime| {
                        runtime.block_on(quota_adapters::releases::latest_checked(
                            &repo,
                            updates::VERSION,
                        ))
                    });
                let _ = proxy.send_event(Event::ReleaseChecked(result));
            })
            .is_err()
        {
            self.model.updates.status = updates::Status::Error {
                release: None,
                error: updates::UpdateError::StartCheck,
            };
        }
        self.redraw();
    }

    pub(super) fn download_update(
        &mut self,
        event_loop: &ActiveEventLoop,
    ) -> Result<(), String> {
        if let Some((release, installer)) = self.model.updates.ready_installer() {
            return self.launch_update_installer(event_loop, release, installer);
        }
        let (generation, release, cancel) = self
            .model
            .updates
            .begin_download()
            .map_err(|err| err.message(self.model.prefs.language).to_owned())?;
        let repo = updates::release_repository();
        let tag = release.tag.clone();
        let dest_dir = self.profile_dir.join("updates");
        let proxy = self.proxy.clone();
        let spawned = thread::Builder::new()
            .name("quota-update-download".into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| quota_adapters::releases::DownloadError::Io)
                    .and_then(|runtime| {
                        let progress_proxy = proxy.clone();
                        runtime.block_on(
                            quota_adapters::releases::download_windows_installer_with_events(
                                &repo,
                                &tag,
                                &dest_dir,
                                cancel,
                                move |event| match event {
                                    quota_adapters::releases::DownloadEvent::Progress {
                                        downloaded,
                                        total,
                                    } => {
                                        let _ = progress_proxy.send_event(Event::UpdateProgress(
                                            generation, downloaded, total,
                                        ));
                                    }
                                    quota_adapters::releases::DownloadEvent::Verifying => {
                                        let _ = progress_proxy
                                            .send_event(Event::UpdateVerifying(generation));
                                    }
                                },
                            ),
                        )
                    });
                let _ = proxy.send_event(Event::UpdateDownloaded(generation, result));
            });
        if spawned.is_err() {
            let err = quota_adapters::releases::DownloadError::Io;
            self.model.updates.finish_download_err(generation, err);
            self.redraw();
            return Err(err.message_lang(self.model.prefs.language).to_owned());
        }
        self.redraw();
        Ok(())
    }

    pub(super) fn cancel_update(&mut self) {
        if self.model.updates.cancel_download() {
            self.redraw();
        }
    }

    pub(super) fn install_update(
        &mut self,
        event_loop: &ActiveEventLoop,
    ) -> Result<(), String> {
        let Some((release, installer)) = self.model.updates.ready_installer() else {
            return Err(i18n::text(
                "安装包尚未就绪，请先下载更新。",
                "The verified installer is not ready yet. Download the update first.",
            )
            .to_owned());
        };
        self.launch_update_installer(event_loop, release, installer)
    }

    fn close_web_dashboard(&mut self) {
        if let Some(dashboard) = self.web.take() {
            let _ = dashboard.send(web::Reply::Close);
            drop(dashboard);
        }
        self.end_web_account_editor();
    }

    fn launch_update_installer(
        &mut self,
        event_loop: &ActiveEventLoop,
        release: quota_adapters::releases::Release,
        installer: PathBuf,
    ) -> Result<(), String> {
        if !installer.is_file() {
            self.model.updates.status = updates::Status::Checked(release);
            self.redraw();
            return Err(i18n::text(
                "已下载的安装包不存在，请重新下载。",
                "The downloaded installer is missing. Please download it again.",
            )
            .to_owned());
        }
        let main_window_open = self.web.is_some();
        let args = updates::installer_args(main_window_open);
        let mut cmd = std::process::Command::new(&installer);
        cmd.args(args)
            .current_dir(env::temp_dir())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0000_0200); // CREATE_NEW_PROCESS_GROUP
        if cmd.spawn().is_err() {
            self.model.updates.status = updates::Status::Ready { release, installer };
            self.redraw();
            return Err(i18n::text(
                "无法启动更新安装程序。可重试点击「立即安装」或前往发布页手动安装。",
                "Could not launch the update installer. Retry Install now or download from Releases.",
            )
            .to_owned());
        }
        self.model.updates.status = updates::Status::Installing(release);
        self.close_web_dashboard();
        self.scheduler = None;
        for rt in self.grants.runtimes.values_mut() {
            rt.generation = rt.generation.wrapping_add(1);
            rt.job = None;
        }
        self.close(event_loop);
        event_loop.exit();
        Ok(())
    }

    fn apply_appearance(
        &mut self,
        appearance: Appearance,
        force_image: bool,
    ) -> Result<(), String> {
        let current = &self.model.appearance;
        let size_changed = (
            current.widget.width,
            current.widget.height,
            current.widget.scale,
            current.widget.compact_ball,
        ) != (
            appearance.widget.width,
            appearance.widget.height,
            appearance.widget.scale,
            appearance.widget.compact_ball,
        );
        let path =
            |appearance: &Appearance| appearance.background.as_ref().map(|bg| bg.png.clone());
        let refresh_image = force_image || path(current) != path(&appearance);
        let interval_changed = appearance.sample_interval_seconds != current.sample_interval_seconds;
        let image = if refresh_image {
            appearance
                .background
                .as_ref()
                .map(|bg| appearance::decode_png(&bg.png))
                .transpose()?
        } else {
            None
        };
        appearance.save(&self.profile_dir)?;
        if refresh_image {
            self.model.background = image;
            self.model.background_revision = self.model.background_revision.wrapping_add(1);
        }
        if !appearance.burn_effect {
            self.model.heat.clear();
            self.burn_samples.clear();
        } else if interval_changed || appearance.effects.sensitivity != current.effects.sensitivity {
            self.reclassify_heat(&appearance);
        }
        if interval_changed {
            if let Some(scheduler) = &self.scheduler {
                scheduler.set_interval(appearance.sample_interval_seconds);
            }
        }
        self.model.appearance = appearance;
        self.sync_widget_size(size_changed);
        self.update_widget_input(Instant::now());
        self.redraw();
        Ok(())
    }

    fn save_widget_size(&mut self) {
        if self.widget_resize_at.take().is_none() {
            return;
        }
        if self.model.appearance.widget.compact_ball {
            return;
        }
        let Some(active) = self
            .active
            .as_ref()
            .filter(|active| active.renderer.docked_edge().is_none())
        else {
            return;
        };
        let window = &active.renderer.window;
        let size = window.inner_size().to_logical::<u32>(window.scale_factor());
        let mut next = self.model.appearance.clone();
        next.widget.width = self
            .model
            .widget_columns
            .saved_width(next.widget.unscaled(size.width));
        next.widget.height = self
            .model
            .widget_columns
            .saved_height(next.widget.unscaled(size.height), next.widget.height);
        if next != self.model.appearance {
            match next.save(&self.profile_dir) {
                Ok(()) => self.model.appearance = next,
                Err(text) => {
                    self.model.layout_notice = Some(Notice {
                        kind: NoticeKind::Error,
                        text,
                    })
                }
            }
        }
    }

    fn sync_widget_size(&mut self, layout_changed: bool) {
        let columns = self.model.next_widget_columns();
        let resize = layout_changed || self.model.widget_columns != columns;
        self.model.widget_columns = columns;
        if resize {
            self.widget_resize_at = None;
            if let Some(active) = &mut self.active {
                active.renderer.size_widget(
                    &columns.sized(&self.model.appearance.widget),
                    columns.min_width(),
                    true,
                );
            }
        }
    }

    fn import_theme_path(&mut self, path: &Path) -> Result<(), String> {
        let mut text = String::new();
        std::fs::File::open(path).and_then(|file| file.take(16 * 1024 + 1).read_to_string(&mut text))
            .map_err(|error| format!("Could not read the theme: {error}"))?;
        let theme = Theme::from_json(&text)?;
        let mut prefs = self.model.prefs.clone();
        let rotation = &mut prefs.theme_rotation;
        rotation.active = Some(StudioPreset::Personal);
        rotation.colors.insert(StudioPreset::Personal, StudioColors::from(&theme));
        rotation.restart(Utc::now());
        self.commit_theme(theme, prefs, true)?;
        Ok(())
    }

    fn export_theme_path(&self, path: &Path) -> Result<(), String> {
        self.storage.save_theme(&self.model.theme)?;
        self.storage.export_theme_to_path(path)
    }

    fn finish_request(&mut self, result: Result<(), String>) {
        if let Some(request) = self.requests.pop_front() {
            if let Some(reply) = request.reply {
                let _ = reply.send(result);
            } else if let Err(error) = result {
                eprintln!("{error}");
                self.error = Some(error);
            }
        }
    }

    fn write_state(&self, path: &Path) -> Result<(), String> {
        if !path.is_absolute() {
            return Err("State JSON path must be absolute".into());
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct State<'a> {
            pid: u32,
            visible: bool,
            view: &'a str,
            recreate_count: u64,
            frame_count: u64,
            tray_attached: bool,
            web_dashboard_open: bool,
            web_state_requests: u64,
            accounts_count: usize,
            configured_accounts_count: usize,
            widget_accounts_count: usize,
            display_revision: u64,
            display_order: Vec<&'a str>,
            widget_display_order: Vec<&'a str>,
            widget_width: u32,
            widget_height: u32,
            widget_client_width: Option<u32>,
            widget_ball: bool,
            widget_monthly_available: bool,
            widget_opacity: u8,
            show_monthly: bool,
            account_colors: usize,
            update_status: &'static str,
            background_loaded: bool,
            burn_active: bool,
            sample_interval_seconds: u64,
            spark_spill_active: bool,
            sequence: u64,
            accent: &'a str,
            theme_density: &'a str,
            theme_low_threshold: u8,
            theme_preset: Option<StudioPreset>,
            theme_rotation_at: Option<chrono::DateTime<Utc>>,
            theme_rotation_days: u8,
            theme_rotation_enabled: bool,
            render_backend: &'a str,
            click_through: bool,
            widget_input_mode: WidgetInputMode,
            widget_preferred_input_mode: WidgetInputMode,
            widget_input_suspended: bool,
            widget_key_wake: bool,
            language: Language,
            widget_toolbar: bool,
            widget_awake: bool,
            widget_input_timer: bool,
            pinned: bool,
            snap_enabled: bool,
            data_mode: &'a str,
            onboarding_dismissed: bool,
            startup_to_tray_ms: f64,
            first_frame_ms: Option<f64>,
        }
        let snapshots = self.model.visible_accounts();
        let definitions = self.model.display_catalog(&snapshots);
        let display = self.model.active_display_config();
        let items = resolve_display_items(&snapshots, &definitions, display);
        let widget_items = items.iter().filter(|item| item.visible_in_widget());
        let state = State {
            pid: std::process::id(),
            visible: self.active.is_some(),
            view: if self.active.is_some() {
                "widget"
            } else {
                "tray"
            },
            recreate_count: self.recreate_count,
            frame_count: self.frame_count,
            tray_attached: self.tray_attached.load(Ordering::Relaxed),
            web_dashboard_open: self.web.is_some(),
            web_state_requests: self.web_state_requests,
            accounts_count: snapshots.len(),
            configured_accounts_count: self.model.configured_configs.len(),
            widget_accounts_count: widget_items
                .clone()
                .map(|item| &item.snapshot.account.id)
                .collect::<HashSet<_>>()
                .len(),
            display_revision: display.revision,
            display_order: items
                .iter()
                .filter(|item| item.selection.enabled)
                .map(|item| item.item.id.as_str())
                .collect(),
            widget_display_order: widget_items.map(|item| item.item.id.as_str()).collect(),
            widget_width: self.model.appearance.widget.width,
            widget_ball: self.model.appearance.widget.compact_ball,
            widget_height: self.model.appearance.widget.height,
            widget_client_width: self.active.as_ref().map(|active| {
                active
                    .renderer
                    .window
                    .inner_size()
                    .to_logical::<u32>(active.renderer.window.scale_factor())
                    .width
            }),
            widget_monthly_available: self.model.widget_columns.has_month,
            widget_opacity: self.model.appearance.widget.opacity,
            show_monthly: self.model.appearance.widget.show_monthly,
            account_colors: self.model.appearance.account_colors.len(),
            update_status: self.model.updates.status.state_label(),
            background_loaded: self.model.background.is_some(),
            burn_active: self
                .active
                .as_ref()
                .is_some_and(|active| active.burn_visible),
            sample_interval_seconds: self.model.appearance.sample_interval_seconds,
            spark_spill_active: self.active.as_ref().is_some_and(|active| active.renderer.spark_spill_active()),
            sequence: self.model.mock_batch.sequence,
            accent: &self.model.theme.accent,
            theme_density: match self.model.theme.density {
                Density::Comfortable => "comfortable",
                Density::Compact => "compact",
            },
            theme_low_threshold: self.model.theme.low_threshold,
            theme_preset: self.model.prefs.theme_rotation.active,
            theme_rotation_at: self.model.prefs.theme_rotation.next_at,
            theme_rotation_days: self.model.prefs.theme_rotation.days,
            theme_rotation_enabled: self.model.prefs.theme_rotation.enabled,
            render_backend: if self.active.is_some() {
                "egui/software/gdi"
            } else {
                "none"
            },
            click_through: self
                .active
                .as_ref()
                .is_some_and(|active| widget_click_through(active.renderer.hwnd_raw())),
            widget_input_mode: self.model.prefs.effective_widget_input_mode(),
            widget_preferred_input_mode: self.model.prefs.widget_input_mode,
            widget_input_suspended: self.model.prefs.widget_input_suspended,
            widget_key_wake: self.model.prefs.widget_key_wake,
            language: self.model.prefs.language,
            widget_toolbar: self.model.widget_toolbar,
            widget_awake: self.model.widget_awake,
            widget_input_timer: self.widget_input.next.is_some(),
            pinned: self.model.pinned,
            snap_enabled: self.model.prefs.snap_enabled,
            data_mode: if self.model.is_demo() {
                "mock"
            } else {
                "configured"
            },
            onboarding_dismissed: self.model.prefs.onboarding_dismissed,
            startup_to_tray_ms: self.startup_to_tray_ms,
            first_frame_ms: self.first_frame_ms,
        };
        write_atomic(path, |file| {
            serde_json::to_writer_pretty(file, &state).map_err(std::io::Error::other)
        })
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
    }

    fn paint(&mut self, event_loop: &ActiveEventLoop) {
        let Some(active) = &mut self.active else {
            return;
        };
        let pending = self.pending_frame.take();
        let capture = match &pending {
            Some(Command::Capture(path)) => Some(path.as_path()),
            _ => None,
        };
        let theme = self.model.theme.clone();
        let dock_frame = active.renderer.advance_dock_motion(Instant::now());
        let dock = active.renderer.docked_edge();
        let mut actions = Vec::new();
        let mut burn_visible = false;
        let collect_spill = dock.is_none()
            && dock_frame.is_none()
            && !active.occluded
            && self.model.appearance.effects.intensity == EffectPreset::MAX_INTENSITY;
        let result = active.renderer.render(&theme, capture, |ctx| {
            actions.clear();
            ui::burn::begin_frame(ctx, collect_spill);
            if let Some(dock_frame) = dock_frame {
                ui::draw_widget_motion(ctx, &self.model, dock_frame);
            } else if let Some(edge) = dock {
                ui::draw_docked_model(ctx, edge, &self.model, &mut actions);
            } else {
                ui::draw(ctx, View::Widget, &mut self.model, &mut actions);
                burn_visible = ui::burn::was_visible(ctx);
            }
        });
        match result {
            Ok((delay, captured)) => {
                self.frame_count += 1;
                if let Some(start) = active.opening.take() {
                    self.first_frame_ms = Some(ms(start.elapsed()));
                }
                let now = Instant::now();
                let visible = !active.occluded && active.renderer.window.is_minimized() != Some(true);
                active.burn_visible = burn_visible && visible;
                let logical_width = active
                    .renderer
                    .window
                    .inner_size()
                    .to_logical::<f32>(
                        active.renderer.window.scale_factor()
                            * f64::from(self.model.appearance.widget.scale)
                            / 100.0,
                    )
                    .width;
                if !visible && dock_frame.is_none() {
                    self.repaint_at = None;
                } else if dock_frame.is_some() {
                    self.repaint_at = Some(now + crate::renderer::DOCK_FRAME_INTERVAL);
                } else if dock.is_some() {
                    self.repaint_at = (delay != Duration::MAX)
                        .then(|| now + delay.max(Duration::from_millis(16)));
                } else if delay.is_zero() {
                    self.repaint_at = None;
                    self.redraw();
                } else {
                    let idle = idle_repaint_delay_for(&self.model, logical_width, Utc::now());
                    let next_delay = [
                        (delay != Duration::MAX).then_some(delay),
                        idle,
                    ]
                    .into_iter()
                    .flatten()
                    .min();
                    self.repaint_at = next_delay.map(|d| now + d);
                }
                if pending.is_some() {
                    if let Err(error) = captured {
                        self.finish_request(Err(error));
                    }
                    self.process_requests(event_loop);
                }
                self.handle_actions(event_loop, actions);
            }
            Err(error) => {
                active.renderer.end_spark_spill();
                self.repaint_at = None;
                if pending.is_some() {
                    self.finish_request(Err(error));
                    self.process_requests(event_loop);
                }
            }
        }
    }

    fn handle_actions(&mut self, event_loop: &ActiveEventLoop, actions: Vec<ui::Action>) {
        for action in actions {
            match action {
                ui::Action::Show(view) if view.is_main() => {
                    self.enqueue(event_loop, Command::WebPage(view));
                }
                ui::Action::Show(view) => self.enqueue(event_loop, Command::Show(view)),
                ui::Action::SetWidgetBall(enabled) => {
                    if let Err(text) = self.set_widget_ball(enabled) {
                        self.model.layout_notice = Some(Notice { kind: NoticeKind::Error, text });
                    }
                }
                ui::Action::Close => self.enqueue(event_loop, Command::CloseWindow),
                ui::Action::TogglePin => {
                    self.model.pinned = !self.model.pinned;
                    self.model.prefs.pinned = self.model.pinned;
                    let _ = self.storage.save_window_prefs(&self.model.prefs);
                    if let Some(active) = &self.active {
                        active.renderer.set_pin(self.model.pinned);
                    }
                    self.redraw();
                }
                ui::Action::ApplyWidgetInput => {
                    if self.model.prefs.widget_input_mode != WidgetInputMode::Interactive {
                        let mut prefs = self.model.prefs.clone();
                        prefs.widget_input_suspended = !prefs.widget_input_suspended;
                        let enabling = !prefs.widget_input_suspended;
                        if let Err(text) = self.apply_widget_input(prefs, enabling) {
                            self.model.layout_notice = Some(Notice { kind: NoticeKind::Error, text });
                            self.redraw();
                        }
                    }
                }
                ui::Action::SetWidgetInput(mode, key_wake) => {
                    self.change_widget_input(mode, key_wake)
                }
                ui::Action::ShowWidgetGuide
                | ui::Action::FinishWidgetGuide { .. }
                | ui::Action::SetEdgeAutoHide(_) => {}
                ui::Action::Drag => {
                    if let Some(active) = &self.active {
                        let _ = active.renderer.window.drag_window();
                    }
                }
                ui::Action::Resize(direction) => {
                    if let Some(active) = &self.active {
                        let window = &active.renderer.window;
                        if !window.is_maximized() {
                            self.widget_resize_at =
                                Some(Instant::now() + Duration::from_millis(220));
                            let _ = window.drag_resize_window(direction);
                        }
                    }
                }
                ui::Action::RefreshWidget(account) => self.refresh_widget(account),
                ui::Action::ApplyThemePreset(preset) => {
                    let result = self.apply_theme_preset(preset);
                    self.theme_result(result);
                }
                ui::Action::RotateTheme => {
                    let result = self.rotate_theme();
                    self.theme_result(result);
                }
                ui::Action::ToggleBurnSnooze => self.toggle_burn_snooze(),
                ui::Action::ToggleWidgetAppearance => self.toggle_widget_appearance(),
                ui::Action::CycleTheme => {
                    let active = self.model.prefs.theme_rotation.active;
                    let next = ui::PRESETS
                        .iter()
                        .position(|(id, _)| Some(*id) == active)
                        .map_or(0, |index| (index + 1) % ui::PRESETS.len());
                    let result = self.apply_theme_preset(ui::PRESETS[next].0);
                    self.theme_result(result);
                }
                ui::Action::UpdateAppearance(appearance) => {
                    self.change_appearance(appearance);
                }
                ui::Action::ToggleMonthly => {
                    let mut layout = self.model.appearance.clone();
                    layout.widget.show_monthly = !layout.widget.show_monthly;
                    self.change_appearance(layout);
                }
                ui::Action::EditDisplay { revision, edit } => self.edit_display(revision, &edit),
            }
        }
    }

    fn connect_local_accounts(&mut self) -> Result<usize, String> {
        let configs = self.storage.account_configs()?;
        let discovered = discover_local_accounts(&configs);
        let count = if discovered.is_empty() {
            0
        } else {
            self.storage.add_account_configs(&discovered)?
        };
        if count > 0 {
            self.reload_accounts()?;
        }
        // Installation is not proof of a usable login. Probe before adding,
        // and leave disabled accounts, already-healthy accounts, and explicit CLI profiles alone.
        let agy = configs.iter().find(|c| c.account.provider == antigravity::PROVIDER && c.harness.is_none());
        let agy_already_healthy = agy.is_some_and(|c| {
            c.enabled
                && self
                    .model
                    .configured_snapshots
                    .get(&c.account.id)
                    .is_some_and(|snap| snap.status == Status::Healthy)
        });
        if self.antigravity_probe.is_none()
            && !agy_already_healthy
            && agy.is_none_or(|c| c.enabled && c.account.id == antigravity::LOCAL_ACCOUNT_ID)
            && antigravity::locate_binary(agy.and_then(|c| c.cli_path.as_deref())).is_some()
        {
            self.start_antigravity_probe(false)?;
            self.model.account_notice = Some(Notice {
                kind: NoticeKind::Info,
                text: i18n::text("正在验证本机 Antigravity 额度…", "Checking local Antigravity usage…").into(),
            });
        }
        if self.antigravity_probe.is_none() && !self
            .model
            .configured_configs
            .iter()
            .any(|config| config.enabled)
        {
            return Err(crate::i18n::tr(
                "暂未找到可复用的登录。请选择左侧平台，按平台步骤登录或粘贴密钥。",
            )
            .into());
        }
        if self.model.is_demo() {
            self.set_demo(false);
        }
        Ok(count)
    }

    fn start_antigravity_probe(&mut self, from_form: bool) -> Result<(), String> {
        if from_form {
            let already_pending =
                self.model
                    .account_form
                    .antigravity_pending
                    .is_some_and(|token| {
                        self.antigravity_probe
                            .as_ref()
                            .is_some_and(|pending| pending.from_form && pending.token == token)
                    });
            if already_pending {
                return Ok(());
            }
        } else if self
            .antigravity_probe
            .as_ref()
            .is_some_and(|pending| pending.from_form)
        {
            // A GUI probe owns its form; let it finish instead of replacing it.
            return Ok(());
        }
        let persisted = self.storage.account_configs()?;
        let config = if from_form {
            if self.model.account_form.editing_id.is_some() {
                self.model.account_form.build_config(&persisted)?.0
            } else {
                self.model.account_form.antigravity_config(&persisted)?
            }
        } else {
            crate::model::antigravity_connection(&persisted, None, None)?
        };
        if !from_form && antigravity::locate_binary(config.cli_path.as_deref()).is_none() {
            return Err(i18n::tr("请先安装或选择 Antigravity CLI，再登录 Google 账号。").into());
        }
        let previous = persisted
            .into_iter()
            .find(|old| old.account.id == config.account.id);
        let short_names = if from_form {
            crate::model::ShortNameEdits::from_form(&self.model.account_form, &config.account.id)?
        } else {
            crate::model::ShortNameEdits::default()
        };
        self.antigravity_probe_serial = self.antigravity_probe_serial.wrapping_add(1);
        let token = self.antigravity_probe_serial;
        if from_form {
            self.model.account_form.antigravity_pending = Some(token);
            self.model.account_form.antigravity_error = None;
        }
        let proxy = self.proxy.clone();
        let probe_config = config.clone();
        let spawned = thread::Builder::new()
            .name("quota-antigravity-probe".into())
            .spawn(move || {
                let outcome = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_or_else(
                        |_| FetchOutcome::TransientError {
                            code: "probe_unavailable".into(),
                            attempted_at: Utc::now(),
                        },
                        |runtime| runtime.block_on(antigravity::fetch(&probe_config)),
                    );
                let _ = proxy.send_event(Event::AntigravityProbe { token, outcome });
            });
        if spawned.is_err() {
            if from_form {
                self.model.account_form.antigravity_pending = None;
                self.model.account_form.antigravity_error = Some("probe_unavailable".into());
            }
            return Err(i18n::text(
                "无法启动 Antigravity 验证。请重启应用后重试。",
                "Could not start Antigravity verification. Restart the app and retry.",
            )
            .into());
        }
        self.antigravity_probe = Some(PendingAntigravity {
            token,
            from_form,
            config,
            previous,
            short_names,
        });
        self.redraw();
        Ok(())
    }

    fn finish_antigravity_probe(&mut self, token: u64, outcome: FetchOutcome) {
        if self
            .antigravity_probe
            .as_ref()
            .is_none_or(|pending| pending.token != token)
        {
            return;
        }
        let pending = self.antigravity_probe.take().expect("matching probe");
        if pending.from_form {
            let form = &mut self.model.account_form;
            if form.antigravity_pending != Some(token)
                || !form.open
                || form.provider != antigravity::PROVIDER
            {
                if form.antigravity_pending == Some(token) {
                    form.antigravity_pending = None;
                }
                return;
            }
            form.antigravity_pending = None;
        }
        match outcome {
            FetchOutcome::Success(observation) => {
                if pending.from_form {
                    self.model.account_form.antigravity_error = None;
                }
                match self.apply_antigravity_connection(
                    &pending.config,
                    pending.previous.as_ref(),
                    &observation,
                    &pending.short_names,
                ) {
                    Ok(alias) => {
                        if pending.from_form {
                            self.model.account_form.open = false;
                            self.model.account_form.antigravity_error = None;
                        }
                        self.model.account_notice = Some(Notice {
                            kind: NoticeKind::Success,
                            text: i18n::format!(
                                "已验证本机 Antigravity 登录并连接「{alias}」，读取到 {} 项额度。",
                                "Connected Antigravity as {alias} and verified {} quota windows.",
                                observation.meters.len()
                            ),
                        });
                    }
                    Err(code) => {
                        if pending.from_form {
                            self.model.account_form.antigravity_error = Some(code.into());
                        }
                        self.account_error(if code == "antigravity_account_conflict" {
                            i18n::text("验证期间账号已更改，请重试。", "Account changed during verification. Try again.").into()
                        } else {
                            i18n::text("已读到额度，但未能保存账号。请重试。", "Usage verified, but saving failed. Try again.").into()
                        });
                    }
                }
            }
            other => {
                let code = fetch_failure_code(&other);
                if pending.from_form {
                    self.model.account_form.antigravity_error = Some(code.into());
                }
                self.account_error(connection_problem(code));
            }
        }
        self.redraw();
    }

    fn apply_antigravity_connection(
        &mut self,
        config: &AccountConfig,
        previous: Option<&AccountConfig>,
        observation: &QuotaSnapshot,
        short_names: &crate::model::ShortNameEdits,
    ) -> Result<String, &'static str> {
        let display = self
            .storage
            .display_config()
            .map_err(|_| "storage_unavailable")?
            .unwrap_or_default();
        let catalog = quota_adapters::display::catalog(std::slice::from_ref(observation), &display);
        let display_edits = short_names.to_display_edits(&config.account.id, &catalog);
        self.scheduler = None;
        let edited = self
            .storage
            .edit_account_and_display(
                None,
                AccountEdit {
                    previous,
                    candidate: config,
                    observation: Some(observation),
                    catalog: &catalog,
                    display_edits: &display_edits,
                    reset_history: previous.is_none_or(|old| {
                        old.credential != config.credential
                            || old.cli_path != config.cli_path
                            || !old.enabled && config.enabled
                    }),
                },
                false,
            )
            .map_err(|error| match error.as_str() {
                "ACCOUNT_ALREADY_EXISTS" | "ACCOUNT_CONFLICT" => "antigravity_account_conflict",
                _ => "storage_unavailable",
            });
        let (new_display, _) = match edited {
            Ok(pair) => pair,
            Err(code) => {
                self.sync_scheduler();
                return Err(code);
            }
        };
        self.model.display_config = new_display;
        if let Some(index) = self
            .model
            .configured_configs
            .iter()
            .position(|old| old.account.id == config.account.id)
        {
            self.model.configured_configs[index] = config.clone();
        } else {
            self.model.configured_configs.push(config.clone());
        }
        self.model
            .configured_snapshots
            .insert(config.account.id.clone(), observation.clone());
        self.model.previous_snapshots.remove(&config.account.id);
        self.model.heat.remove(&config.account.id);
        self.burn_samples.remove(&config.account.id);
        self.sync_display();
        if self.model.is_demo() {
            self.set_demo(false);
        } else {
            self.sync_scheduler();
        }
        Ok(config.account.alias.clone())
    }

    fn open_antigravity_login(&self, path: Option<&Path>) -> Result<(), String> {
        let executable = antigravity::locate_binary(path).ok_or_else(|| {
            i18n::tr("请先安装或选择 Antigravity CLI。").to_owned()
        })?;
        start_local_login(std::process::Command::new(executable).arg("login"))
    }

    fn open_codex_login(&self) -> Result<(), String> {
        let form = &self.model.account_form;
        let exe = quota_adapters::codex::locate_binary(form.tool_path()).ok_or(crate::i18n::tr(
            "请先安装 Codex CLI，或在下方选择它的程序文件。",
        ))?;
        let mut command = std::process::Command::new(exe);
        command.args(["-c", r#"cli_auth_credentials_store="file""#, "login"]);
        if form.cred_kind == crate::model::CredentialKind::ProfilePath {
            let path = Path::new(form.cred_profile_path.trim());
            if !path.is_absolute() || !path.is_dir() {
                return Err(crate::i18n::tr("请先选择 Codex 登录目录。").into());
            }
            command.env("CODEX_HOME", path);
        }
        start_local_login(&mut command)
    }

    fn browse_account_file_at(&mut self, field: ui::AccountFile, owner: Option<*mut std::ffi::c_void>) -> bool {
        let selected = match field {
            ui::AccountFile::CodexLogin | ui::AccountFile::HarnessJson | ui::AccountFile::AgentSource => {
                dialog::open_json_file(owner)
            }
            ui::AccountFile::ProviderCli | ui::AccountFile::HarnessCli => {
                dialog::open_executable(owner)
            }
        };
        let Some(path) = selected else {
            return false;
        };
        if matches!(field, ui::AccountFile::AgentSource) {
            let text = std::fs::File::open(&path).and_then(|file| {
                let mut text = String::new();
                file.take(crate::agent_source::MAX_BYTES as u64 + 1).read_to_string(&mut text)?;
                Ok(text)
            });
            match text {
                Ok(text) => self.set_agent_source(text),
                Err(_) => self.account_error(crate::i18n::text("无法读取来源配置。请选择 UTF-8 JSON 文件。", "Unable to read the source configuration. Choose a UTF-8 JSON file.").into()),
            }
            self.redraw();
            return true;
        }
        let form = &mut self.model.account_form;
        let selected = path.to_string_lossy().into_owned();
        match field {
            ui::AccountFile::CodexLogin => {
                if path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("auth.json"))
                {
                    if let Some(directory) = path.parent() {
                        form.cred_profile_path = directory.to_string_lossy().into_owned();
                    }
                } else {
                    self.model.account_notice = Some(Notice {
                        kind: NoticeKind::Error,
                        text: crate::i18n::tr("请选择已有 Codex 登录目录中的 auth.json。").into(),
                    });
                }
            }
            ui::AccountFile::ProviderCli => form.cli_path = selected,
            ui::AccountFile::HarnessJson => {
                form.harness_file = selected;
                if form.provider == "harness" && form.editing_id.is_none() {
                    let limit = quota_adapters::RESPONSE_LIMIT;
                    let snapshot = std::fs::File::open(&path).ok().and_then(|file| {
                        let mut bytes = Vec::new();
                        file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
                        (bytes.len() <= limit).then_some(())?;
                        serde_json::from_slice::<QuotaSnapshot>(&bytes).ok()
                    });
                    if let Some(snapshot) = snapshot.filter(|snapshot| {
                        snapshot.validate().is_ok()
                            && !quota_adapters::local::BUILTIN_PROVIDERS
                                .contains(&snapshot.account.provider.as_str())
                    }) {
                        form.id = snapshot.account.id;
                        form.custom_provider = snapshot.account.provider;
                        if form.alias.is_empty() {
                            form.alias = snapshot.account.alias;
                        }
                    }
                }
            }
            ui::AccountFile::HarnessCli => form.harness_executable = selected,
            ui::AccountFile::AgentSource => unreachable!(),
        }
        self.redraw();
        true
    }

    fn account_error(&mut self, text: String) {
        self.model.account_notice = Some(Notice { kind: NoticeKind::Error, text });
    }

    fn set_agent_source(&mut self, text: String) {
        if text.len() > crate::agent_source::MAX_BYTES {
            self.account_error(crate::i18n::text("来源配置超过 32 KiB。", "The source configuration exceeds 32 KiB.").into());
        } else {
            self.model.account_form.agent_source = text;
            self.model.account_notice = None;
        }
    }

    fn save_account_form(&mut self) {
        if self.model.account_form.probe_id.is_some() {
            return;
        }
        let (config, secret) = match self
            .model
            .account_form
            .build_config(&self.model.configured_configs)
        {
            Ok(pair) => pair,
            Err(err) => {
                self.model.account_notice = Some(Notice {
                    kind: NoticeKind::Error,
                    text: err,
                });
                return;
            }
        };
        if self.model.account_form.editing_id.is_none()
            && self
                .model
                .configured_configs
                .iter()
                .any(|c| c.account.id == config.account.id)
        {
            self.model.account_notice = Some(Notice {
                kind: NoticeKind::Error,
                text: crate::i18n::format!(
                    "账号 ID `{}` 已存在，请更换唯一标识。",
                    "Account ID `{}` already exists. Choose a unique ID.",
                    config.account.id
                ),
            });
            return;
        }
        if let CredentialRef::ProfilePath { .. } = &config.credential {
            let mut candidate_list = self.model.configured_configs.clone();
            candidate_list.retain(|c| c.account.id != config.account.id);
            candidate_list.push(config.clone());
            if let Err(code) = credentials::validate_profile_path(&config, &candidate_list) {
                self.model.account_notice = Some(Notice {
                    kind: NoticeKind::Error,
                    text: crate::i18n::format!("Codex Profile 校验失败 ({code})：请填写存在、唯一且非默认 ~/.codex 的目录。", "Codex profile validation failed ({code}). Choose an existing, unused folder outside the default ~/.codex."),
                });
                return;
            }
        }
        if matches!(
            config.credential,
            CredentialRef::LocalCodex
                | CredentialRef::LocalOpenCodeGo
                | CredentialRef::LocalOpenDesign
        ) && config.harness.is_none()
            && self.model.configured_configs.iter().any(|old| {
                old.account.id != config.account.id
                    && old.credential == config.credential
                    && old.harness.is_none()
            })
        {
            self.model.account_notice = Some(Notice {
                kind: NoticeKind::Error,
                text: crate::i18n::tr("此本机登录已被另一个账号使用。").into(),
            });
            return;
        }
        if config.account.provider == antigravity::PROVIDER
            && config.harness.is_none()
            && config.enabled
            && self.should_probe_antigravity_form()
        {
            if let Err(err) = self.start_antigravity_probe(true) {
                self.model.account_notice = Some(Notice {
                    kind: NoticeKind::Error,
                    text: err,
                });
            }
            return;
        }
        let short_names = match crate::model::ShortNameEdits::from_form(
            &self.model.account_form,
            &config.account.id,
        ) {
            Ok(edits) => edits,
            Err(err) => {
                self.account_error(err);
                return;
            }
        };
        let previous = self.model.configured_configs.iter()
            .find(|old| old.account.id == config.account.id).cloned();
        let attempt = AccountProbe {
            config,
            previous,
            key: secret.map(credentials::SecretString::new),
            short_names,
        };
        if !attempt.config.enabled || !attempt.rebind() {
            self.persist_account(attempt, None);
            return;
        }
        self.start_account_probe(attempt, false);
    }

    fn start_opendesign_login(&mut self) {
        let form = &self.model.account_form;
        if !form.open || form.provider != "opendesign" || form.probe_id.is_some() {
            return;
        }
        let config = match form.build_opendesign_browser_config(&self.model.configured_configs) {
            Ok(config) => config,
            Err(message) => return self.account_error(message),
        };
        let previous = self.model.configured_configs.iter()
            .find(|old| old.account.id == config.account.id).cloned();
        if previous.is_some() && form.editing_id.is_none() {
            return self.account_error(i18n::text(
                "该账号 ID 已存在，请换一个或打开现有账号。",
                "This account ID already exists. Choose another ID or open the existing account.",
            ).into());
        }
        let short_names = match crate::model::ShortNameEdits::from_form(
            &self.model.account_form,
            &config.account.id,
        ) {
            Ok(edits) => edits,
            Err(message) => return self.account_error(message),
        };
        self.start_account_probe(
            AccountProbe {
                config,
                previous,
                key: None,
                short_names,
            },
            true,
        );
    }

    fn open_opendesign_approval(&mut self) {
        let Some((url, _)) = self.model.account_form.browser_login.as_ref()
            .and_then(|login| login.approval.as_ref()) else {
            return;
        };
        let owner = self.active.as_ref().map(|active| active.renderer.hwnd_raw()).or_else(|| self.web_owner());
        if !dialog::open_https_page(owner, url) {
            self.account_error(i18n::text(
                "无法打开默认浏览器。请检查浏览器设置后，点「重新打开授权页」。",
                "Could not open the default browser. Check your browser settings and choose Reopen approval page.",
            ).into());
        }
    }

    fn start_account_probe(&mut self, mut attempt: AccountProbe, browser: bool) {
        let mut accounts = self.model.configured_configs.clone();
        accounts.retain(|account| account.account.id != attempt.config.account.id);
        accounts.push(attempt.config.clone());
        self.account_probe_sequence = self.account_probe_sequence.wrapping_add(1);
        let probe_id = self.account_probe_sequence;
        let proxy = self.proxy.clone();
        let (login, stop) = if browser {
            let (cancel, closed) = tokio::sync::watch::channel(());
            (Some(BrowserLogin { approval: None, _cancel_when_closed: cancel }), Some(closed))
        } else {
            (None, None)
        };
        self.model.account_notice = None;
        match thread::Builder::new().name("account-connection-test".into()).spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
                .map_err(|_| "fetch_unavailable".to_owned())
                .and_then(|runtime| runtime.block_on(async {
                    let probe = async {
                        if browser {
                            let authorization = DeviceAuthorization::start().await.map_err(str::to_owned)?;
                            proxy.send_event(Event::OpenDesignApproval(
                                probe_id,
                                authorization.approval_link().into(),
                                authorization.user_code().into(),
                            )).map_err(|_| "opendesign_approval_denied".to_owned())?;
                            attempt.key = Some(authorization.wait().await.map_err(str::to_owned)?);
                        }
                        match quota_adapters::probe_account(&attempt.config, &accounts, attempt.key.as_ref()).await {
                            FetchOutcome::Success(snapshot) => Ok(snapshot),
                            FetchOutcome::TransientError { code, .. } | FetchOutcome::RateLimited { code, .. }
                            | FetchOutcome::AuthExpired { code, .. } | FetchOutcome::AdapterError { code, .. } => Err(code),
                        }
                    };
                    if let Some(mut closed) = stop {
                        tokio::select! {
                            biased;
                            _ = closed.changed() => Err("opendesign_approval_denied".into()),
                            result = probe => result,
                        }
                    } else {
                        probe.await
                    }
                }));
            let _ = proxy.send_event(Event::AccountProbed(probe_id, Box::new(attempt), result));
        }) {
            Ok(_) => {
                self.model.account_form.probe_id = Some(probe_id);
                self.model.account_form.browser_login = login;
            }
            Err(_) => self.account_error(connection_problem("fetch_unavailable")),
        }
        self.redraw();
    }

    fn persist_account(&mut self, attempt: AccountProbe, observation: Option<QuotaSnapshot>) {
        let reset_observation = attempt.rebind();
        let AccountProbe {
            config,
            previous,
            key,
            short_names,
        } = attempt;
        let credential_update = match (&config.credential, key.as_ref()) {
            (CredentialRef::WindowsCredential { target }, Some(key)) => Some((target, key)),
            _ => None,
        };
        let old_key = match credential_update.map(|(target, _)| credentials::read_windows_credential(target)) {
            Some(Ok(key)) => Some(key),
            None | Some(Err("credential_missing")) => None,
            Some(Err(code)) => {
                self.account_error(connection_problem(code));
                return;
            }
        };
        if let Some((target, key)) = credential_update {
            if let Err(code) = credentials::write_windows_credential(target, key) {
                self.account_error(crate::i18n::format!("无法将密钥保存到 Windows 凭据管理器（{code}）。", "Could not save the key in Windows Credential Manager ({code})."));
                return;
            }
        }
        if reset_observation {
            self.scheduler = None;
        }
        let cached = (!reset_observation).then(|| self.model.configured_snapshots.get(&config.account.id)).flatten();
        let snapshot = config.display_snapshot(observation.as_ref().or(cached), Utc::now());
        let catalog = quota_adapters::display::catalog(&[snapshot], &self.model.display_config);
        let display_edits = short_names.to_display_edits(&config.account.id, &catalog);
        let edit = AccountEdit {
            previous: previous.as_ref(),
            candidate: &config,
            observation: observation.as_ref(),
            catalog: &catalog,
            display_edits: &display_edits,
            reset_history: reset_observation,
        };
        match self.storage.edit_account_and_display(None, edit, false) {
            Ok((display, _)) => self.model.display_config = display,
            Err(error) => {
                let restored = credential_update.map_or(Ok(()), |(target, _)| match old_key {
                    Some(key) => credentials::write_windows_credential(target, &key),
                    None => credentials::delete_windows_credential(target),
                });
                if reset_observation { self.sync_scheduler(); }
                self.account_error(if restored.is_ok() {
                    crate::i18n::format!("保存账号失败（{error}）。", "Could not save the account ({error}).")
                } else {
                    crate::i18n::text("保存失败，旧密钥也无法恢复。请重新输入密钥。", "The save failed and the old key could not be restored. Please enter your key again.").into()
                });
                return;
            }
        }
        if reset_observation {
            self.model.configured_snapshots.remove(&config.account.id);
            self.model.previous_snapshots.remove(&config.account.id);
            self.model.heat.remove(&config.account.id);
            self.burn_samples.remove(&config.account.id);
            self.model.balance_debits.remove(&config.account.id);
        }
        let tested = observation.is_some();
        if let Some(observation) = observation {
            self.model.configured_snapshots.insert(config.account.id.clone(), observation);
        }
        if let Some(existing) = self
            .model
            .configured_configs
            .iter_mut()
            .find(|c| c.account.id == config.account.id)
        {
            *existing = config.clone();
        } else {
            self.model.configured_configs.push(config.clone());
        }
        self.model.account_form.open = false;
        self.model.account_form.cred_secret_input.clear();
        if self.model.is_demo() {
            self.set_demo(false);
        } else {
            self.sync_scheduler();
        }
        self.model.account_notice = Some(Notice {
            kind: NoticeKind::Success,
            text: if tested {
                crate::i18n::format!(
                    "已通过额度查询并连接「{}」。",
                    "Verified quota and connected {}.",
                    config.account.alias
                )
            } else {
                crate::i18n::format!("已保存「{}」。", "Saved {}.", config.account.alias)
            },
        });
        self.sync_display();
    }

    fn change_account_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let index = self
            .model
            .configured_configs
            .iter()
            .position(|config| config.account.id == id)
            .ok_or_else(|| i18n::text("未找到此账号。", "Account not found.").to_owned())?;
        let mut config = self.model.configured_configs[index].clone();
        if config.enabled == enabled {
            return Ok(());
        }
        self.scheduler = None;
        config.enabled = enabled;
        let result = if enabled {
            self.storage.save_account_config_and_clear_snapshot(&config)
        } else {
            self.storage.save_account_config(&config)
        };
        if result.is_ok() {
            self.model.configured_configs[index] = config;
            self.model.heat.remove(id);
            self.burn_samples.remove(id);
            self.model.balance_debits.remove(id);
            if enabled {
                self.model.configured_snapshots.remove(id);
                self.model.previous_snapshots.remove(id);
            }
        }
        self.sync_scheduler();
        result.map_err(|error| i18n::format!("更新账号状态失败：{error}", "Could not update the account ({error})."))
    }

    fn delete_account(&mut self, id: &str) {
        if let Some(pos) = self
            .model
            .configured_configs
            .iter()
            .position(|c| c.account.id == id)
        {
            self.scheduler = None;
            if let Err(error) = self.storage.delete_account_config(id) {
                self.model.account_notice = Some(Notice {
                    kind: NoticeKind::Error,
                    text: crate::i18n::format!(
                        "删除账号失败：{error}",
                        "Could not remove the account ({error})."
                    ),
                });
                self.sync_scheduler();
                return;
            }
            let removed = self.model.configured_configs.remove(pos);
            if let CredentialRef::WindowsCredential { target } = &removed.credential {
                let _ = credentials::delete_windows_credential(target);
            }
            self.model.configured_snapshots.remove(id);
            self.model.previous_snapshots.remove(id);
            self.model.heat.remove(id);
            self.burn_samples.remove(id);
            self.model.balance_debits.remove(id);
            self.sync_scheduler();
            self.model.account_notice = Some(Notice {
                kind: NoticeKind::Info,
                text: crate::i18n::format!(
                    "已删除账号「{}」。",
                    "Removed account {}.",
                    removed.account.alias
                ),
            });
        }
    }

    pub(super) fn should_probe_antigravity_form(&self) -> bool {
        needs_antigravity_probe(
            &self.model.account_form,
            &self.model.configured_configs,
            &self.model.configured_snapshots,
        )
    }

    fn enqueue(&mut self, event_loop: &ActiveEventLoop, command: Command) {
        self.requests.push_back(Request::new(vec![command], None));
        self.process_requests(event_loop);
    }
}

fn fetch_failure_code(outcome: &FetchOutcome) -> &str {
    match outcome {
        FetchOutcome::AuthExpired { code, .. }
        | FetchOutcome::AdapterError { code, .. }
        | FetchOutcome::TransientError { code, .. }
        | FetchOutcome::RateLimited { code, .. } => code,
        FetchOutcome::Success(_) => "invalid_response",
    }
}

fn start_local_login(command: &mut std::process::Command) -> Result<(), String> {
    command
        .current_dir(env::temp_dir())
        .creation_flags(0x00000010) // CREATE_NEW_CONSOLE
        .spawn()
        .map(|_| ())
        .map_err(|_| crate::i18n::tr("无法打开本机登录程序。").into())
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.process_requests(event_loop);
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            let now = Instant::now();
            if self.widget_resize_at.is_some_and(|at| at <= now) {
                self.save_widget_size();
            }
            if self.repaint_at.is_some_and(|at| at <= now) {
                self.repaint_at = None;
                self.redraw();
            }
            if self.widget_input.next.is_some_and(|at| at <= now) {
                self.update_widget_input(now);
            }
        }
        if self.rotation_at.is_some_and(|at| at <= Instant::now()) {
            let result = self.rotate_theme();
            if result.is_err() {
                self.rotation_at = Some(Instant::now() + Duration::from_secs(900));
            }
            self.theme_result(result);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Credits(pool_id, id, outcome) => {
                if self.grants.matches_generation(&pool_id, id) {
                    self.finish_pool_sync(&pool_id, outcome);
                }
            }
            Event::CreditHarness(pool_id, id, outcome) => {
                if self.grants.matches_generation(&pool_id, id) {
                    self.finish_harness_pool_sync(&pool_id, outcome);
                }
            }
            Event::WebRequest(generation, message) => {
                let Some(dashboard) = self.web.as_mut().filter(|web| web.generation == generation) else {
                    return;
                };
                match message {
                    Some(web::HostMessage::Ready { owner }) => {
                        dashboard.ready = true;
                        dashboard.owner = Some(owner);
                    }
                    Some(web::HostMessage::Request(request)) => {
                        let switch_to_widget = matches!(&request.action, WebAction::ShowWidget { .. });
                        let result = if request.api_version == web::API_VERSION {
                            self.handle_web_action(event_loop, request.action)
                        } else {
                            Err("Unsupported QuotaMochi main-window protocol".into())
                        };
                        if let Some(dashboard) = &self.web {
                            let reply = if switch_to_widget && result.is_ok() {
                                web::Reply::Close
                            } else {
                                web::Reply::Response { id: request.id, result }
                            };
                            dashboard.send(reply);
                        }
                    }
                    Some(web::HostMessage::InvalidRequest { id }) => {
                        dashboard.send(web::Reply::Response {
                            id,
                            result: Err("Invalid main-window request".into()),
                        });
                    }
                    Some(web::HostMessage::Closing { width, height }) => {
                        if (680..=2560).contains(&width) && (520..=1600).contains(&height) {
                            self.model.prefs.dashboard_w = width;
                            self.model.prefs.dashboard_h = height;
                            let _ = self.storage.save_window_prefs(&self.model.prefs);
                        }
                    }
                    None => {
                        let failed_to_start = !dashboard.ready;
                        self.web = None;
                        self.end_web_account_editor();
                        self.model.usage_history = None;
                        if failed_to_start {
                            self.notify_webview2_unavailable();
                        }
                    }
                }
            }
            Event::Request(request) => {
                self.requests.push_back(request);
                self.process_requests(event_loop);
            }
            Event::SnapshotUpdated(generation, snapshot)
                if generation == self.scheduler_generation =>
            {
                let account_id = snapshot.account.id.clone();
                let previous = self.storage.previous_snapshot(&account_id).ok().flatten();
                self.update_heat(&snapshot, previous.as_ref());
                let detected_at = Instant::now();
                self.model.balance_debits.remove(&account_id);
                if self.model.appearance.burn_effect && !self.model.burn_paused() {
                    let debits: HashMap<_, _> = snapshot.meters.iter().filter_map(|meter| {
                        crate::balance_motion::for_observation(
                            &snapshot, meter, previous.as_ref(), detected_at,
                        ).map(|debit| (meter.id.clone(), debit))
                    }).collect();
                    if !debits.is_empty() {
                        self.model.balance_debits.insert(account_id.clone(), debits);
                    }
                }
                if let Some(previous) = previous {
                    self.model
                        .previous_snapshots
                        .insert(account_id.clone(), previous);
                }
                if let Some(history) = self.model.usage_history.as_mut() {
                    history.record(&snapshot);
                }
                let meters_changed = self
                    .model
                    .configured_snapshots
                    .get(&account_id)
                    .is_none_or(|old| !same_display_meters(old, &snapshot));
                self.model.configured_snapshots.insert(account_id, snapshot);
                if meters_changed {
                    self.sync_display();
                } else {
                    self.sync_widget_size(false);
                }
                self.sync_widget_fonts();
                self.redraw();
            }
            Event::SnapshotUpdated(_, _) => {}
            Event::OpenDesignApproval(id, url, code) => {
                let form = &mut self.model.account_form;
                if form.open && form.probe_id == Some(id) {
                    if let Some(login) = &mut form.browser_login {
                        login.approval = Some((url, code));
                        self.open_opendesign_approval();
                        self.redraw();
                    }
                }
            }
            Event::AccountProbed(id, attempt, result) => {
                if self.model.account_form.open && self.model.account_form.probe_id == Some(id) {
                    self.model.account_form.probe_id = None;
                    self.model.account_form.browser_login = None;
                    match result {
                        Ok(observation) => self.persist_account(*attempt, Some(observation)),
                        Err(code) if code == "invalid_response" && attempt.config.harness.is_some() => {
                            self.account_error(i18n::text(
                                "来源数据未通过校验。请检查 QuotaSnapshot v1 格式和账号 ID。",
                                "The source data did not pass validation. Check QuotaSnapshot v1 and the account ID.",
                            ).into());
                        }
                        Err(code) => self.account_error(connection_problem(&code)),
                    }
                    self.redraw();
                }
            }
            Event::AntigravityProbe { token, outcome } => {
                self.finish_antigravity_probe(token, outcome)
            }
            Event::ReleaseChecked(result) => {
                if !matches!(
                    self.model.updates.status,
                    updates::Status::Downloading { .. }
                        | updates::Status::Verifying(_)
                        | updates::Status::Installing(_)
                ) {
                    self.model.updates.status = match result {
                        Ok(release) => updates::Status::Checked(release),
                        Err(err) => updates::Status::Error {
                            release: self
                                .model
                                .updates
                                .status
                                .release()
                                .map(updates::clone_release),
                            error: updates::UpdateError::Check(err),
                        },
                    };
                    self.redraw();
                }
            }
            Event::UpdateProgress(generation, downloaded, total) => {
                if self
                    .model
                    .updates
                    .apply_progress(generation, downloaded, total)
                {
                    self.redraw();
                }
            }
            Event::UpdateVerifying(generation) => {
                if self.model.updates.mark_verifying(generation) {
                    self.redraw();
                }
            }
            Event::UpdateDownloaded(generation, result) => match result {
                Ok(installer) => {
                    if let Some((release, path)) =
                        self.model.updates.finish_download_ok(generation, installer)
                    {
                        let _ = self.launch_update_installer(event_loop, release, path);
                    }
                }
                Err(err) => {
                    if self.model.updates.finish_download_err(generation, err) {
                        self.redraw();
                    }
                }
            },
            Event::QuitAcknowledged => event_loop.exit(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(active) = self
            .active
            .as_mut()
            .filter(|active| active.renderer.window.id() == id)
        else {
            return;
        };
        match &event {
            WindowEvent::CursorMoved { position, .. } => active.pointer = Some(*position),
            WindowEvent::CursorLeft { .. } => active.pointer = None,
            WindowEvent::Occluded(occluded) => active.occluded = *occluded,
            _ => {}
        }
        let passive_pointer = self.model.click_through
            && matches!(
                &event,
                WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorEntered { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
            );
        let primary = match &event {
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => Some(*state),
            _ => None,
        };
        let window = &active.renderer.window;
        if primary == Some(ElementState::Pressed)
            && active.renderer.docked_edge().is_none()
            && !self.model.click_through
            && (self.model.widget_toolbar || self.model.appearance.widget.compact_ball)
        {
            if let Some((point, client)) = active.pointer.zip(window.inner_position().ok()) {
                let scale =
                    window.scale_factor() * f64::from(self.model.appearance.widget.scale) / 100.0;
                let logical = point.to_logical::<f32>(scale);
                let size = window.inner_size().to_logical::<f32>(scale);
                if self.model.appearance.widget.compact_ball
                    || ui::widget_drag_area_for_model(size.width, size.height, &self.model)
                        .contains(egui::pos2(logical.x, logical.y))
                {
                    self.widget_drag = active.renderer.window_origin().map(|origin| WidgetDrag {
                        window: origin,
                        cursor: (
                            client.x + point.x.round() as i32,
                            client.y + point.y.round() as i32,
                        ),
                    });
                }
            }
        }
        let released = primary == Some(ElementState::Released);
        let context_menu = matches!(
            &event,
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Right,
                ..
            }
        );
        let cancel_drag = matches!(&event, WindowEvent::Focused(false))
            || matches!(&event, WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Escape));
        if cancel_drag {
            if let Some(drag) = self.widget_drag.take() {
                window.set_outer_position(PhysicalPosition::<i32>::from(drag.window));
            }
        } else if let Some(drag) = self
            .widget_drag
            .as_ref()
            .filter(|_| released || matches!(event, WindowEvent::CursorMoved { .. }))
        {
            if let Some((x, y)) = cursor_position() {
                let (dx, dy) = (x - drag.cursor.0, y - drag.cursor.1);
                let origin = (drag.window.0 + dx, drag.window.1 + dy);
                let current = active.renderer.window_origin();
                let threshold = (4.0 * window.scale_factor()).round() as i32;
                if current != Some(origin)
                    && (current != Some(drag.window) || dx.abs().max(dy.abs()) >= threshold)
                {
                    window.set_outer_position(PhysicalPosition::<i32>::from(origin));
                }
            }
        }
        let is_redraw = matches!(event, WindowEvent::RedrawRequested);
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                self.close(event_loop);
                self.process_requests(event_loop);
            }
            WindowEvent::RedrawRequested => self.paint(event_loop),
            WindowEvent::Occluded(true) => {
                active.burn_visible = false;
                active.renderer.end_spark_spill();
                active.renderer.stop_theme_wipe();
                if !active.renderer.dock_animating() {
                    self.repaint_at = None;
                }
            }
            WindowEvent::Occluded(false) => self.redraw(),
            _ => {
                if matches!(event, WindowEvent::Resized(_)) && self.widget_resize_at.is_some() {
                    self.widget_resize_at = Some(Instant::now() + Duration::from_millis(220));
                }
                let renderer = &mut active.renderer;
                let response = renderer.input.on_window_event(&renderer.window, &event);
                let window_geometry_changed = matches!(
                    event,
                    WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
                );
                if window_geometry_changed {
                    renderer.invalidate_widget_effects();
                    renderer.sync_window_region();
                }
                let suppress_focus_repaint =
                    matches!(event, WindowEvent::Focused(_)) && !renderer.wants_keyboard_input();
                if !renderer.dock_animating()
                    && (window_geometry_changed
                        || (renderer.spark_spill_active() && matches!(event, WindowEvent::Moved(_)))
                        || (response.repaint && !passive_pointer && !suppress_focus_repaint))
                {
                    renderer.window.request_redraw();
                }
            }
        }
        if released {
            self.finish_widget_drag();
        }
        if context_menu {
            self.widget_menu(event_loop);
        }
        if !is_redraw {
            self.update_widget_input(Instant::now());
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.check_grants();
        let grants_next = self.grants.next_deadline(
            self.has_visible_window(),
            self.model.is_demo(),
            Utc::now(),
            Instant::now(),
        );
        let next = [
            grants_next,
            self.repaint_at,
            self.widget_resize_at,
            self.widget_input.next,
            self.rotation_at,
        ]
        .into_iter()
        .flatten()
        .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

fn same_display_meters(old: &QuotaSnapshot, new: &QuotaSnapshot) -> bool {
    old.account.id == new.account.id
        && old.account.provider == new.account.provider
        && old.account.alias == new.account.alias
        && old.source == new.source
        && old.meters.len() == new.meters.len()
        && old
            .meters
            .iter()
            .zip(&new.meters)
            .all(|(a, b)| a.id == b.id && a.kind == b.kind && a.label == b.label)
}

fn needs_antigravity_probe(
    form: &crate::model::AccountForm,
    configured: &[AccountConfig],
    snapshots: &HashMap<String, QuotaSnapshot>,
) -> bool {
    if form.provider != antigravity::PROVIDER
        || form.harness_kind != crate::model::HarnessKind::None
        || !form.enabled
        || !form.agent_source.trim().is_empty()
    {
        return false;
    }
    let Some(editing_id) = form.editing_id.as_deref() else {
        return true;
    };
    let Some(old) = configured.iter().find(|c| c.account.id == editing_id) else {
        return true;
    };
    let new_cli_path = form.tool_path().map(Path::to_path_buf);
    let cli_path_changed = old.cli_path != new_cli_path;
    let reenabling = !old.enabled && form.enabled;
    let not_healthy = snapshots
        .get(editing_id)
        .is_none_or(|snap| snap.status != Status::Healthy);
    old.harness.is_some() || cli_path_changed || reenabling || not_healthy
}

fn duration_to_next_minute(now: chrono::DateTime<Utc>) -> Duration {
    let secs_into_min = now.timestamp().rem_euclid(60) as u64;
    let subsec_nanos = u64::from(now.timestamp_subsec_nanos().min(999_999_999));
    let remaining_ns = (60 - secs_into_min) * 1_000_000_000 - subsec_nanos;
    Duration::from_nanos(remaining_ns).max(Duration::from_secs(1)) + Duration::from_millis(50)
}

fn widget_shows_expanded_status_line(model: &Model, logical_width: f32) -> bool {
    if model.appearance.widget.compact_ball || model.is_demo() || model.widget_toolbar {
        return false;
    }
    let cols = model.widget_columns.iter().count().max(1) as f32;
    let cell = (logical_width - 24.0 - 72.0 - (cols - 1.0) * 8.0) / cols;
    cell >= 104.0
}

fn idle_repaint_delay_for(
    model: &Model,
    logical_width: f32,
    now: chrono::DateTime<Utc>,
) -> Option<Duration> {
    if model.appearance.widget.compact_ball {
        return None;
    }
    let shows_clock = model.appearance.widget.show_reset
        || widget_shows_expanded_status_line(model, logical_width);
    shows_clock.then(|| duration_to_next_minute(now))
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use quota_core::display::DisplayItemId;

    use super::*;

    #[test]
    fn a_quota_burn_uses_the_sample_period_at_every_rate_and_stops_at_reset() {
        let received = Instant::now();
        let interval = Duration::from_secs(30);
        for percent in [0.10, 0.80, 2.0] {
            let sample = BurnSample {
                received,
                window_left: Duration::from_secs(60),
                percent,
                seconds: 60,
            };
            let heat = sample.heat("5h", 100, interval, received, None).unwrap();
            assert!(heat.motion(received + Duration::from_secs(29)).is_some());
            assert!(heat.motion(received + interval).is_none());
            let before_reset = BurnSample { window_left: Duration::from_secs(5), ..sample };
            let heat = before_reset.heat("5h", 100, interval, received, None).unwrap();
            assert!(heat.motion(received + before_reset.window_left).is_none());
        }
    }

    #[test]
    fn idle_repaint_skips_clock_wakeup_when_no_time_text_is_visible() {
        let now: chrono::DateTime<Utc> = "2026-12-29T12:00:15.500Z".parse().unwrap();
        let next = duration_to_next_minute(now);
        assert_eq!(next, Duration::from_millis(44_550));

        let mut model = Model::for_test();
        model.demo_open = false;
        model.appearance.widget.compact_ball = true;
        model.appearance.widget.show_reset = true;
        assert_eq!(idle_repaint_delay_for(&model, 56.0, now), None);

        model.appearance.widget.compact_ball = false;
        model.appearance.widget.show_reset = false;
        // Narrow 2-column widget without reset countdown needs no idle wakeup.
        assert_eq!(idle_repaint_delay_for(&model, 252.0, now), None);
        // Expanded widget displays status_line ("60s · X ago") so it wakes at the minute boundary.
        assert_eq!(idle_repaint_delay_for(&model, 344.0, now), Some(next));
        // Narrow widget with show_reset enabled wakes at the minute boundary.
        model.appearance.widget.show_reset = true;
        assert_eq!(idle_repaint_delay_for(&model, 252.0, now), Some(next));
    }

    #[test]
    fn antigravity_alias_only_edit_skips_probe_when_healthy() {
        let config = crate::model::antigravity_account();
        let mut snap = quota_core::Batch::demo_at(Utc::now()).accounts.remove(0);
        snap.account = config.account.clone();
        snap.status = Status::Healthy;
        let mut snapshots = HashMap::new();
        snapshots.insert(config.account.id.clone(), snap.clone());

        // New AGY account always probes.
        let add_form = crate::model::AccountForm::for_add(antigravity::PROVIDER, &[]);
        assert!(needs_antigravity_probe(&add_form, &[], &snapshots));

        // Alias-only or group-short-name-only rename on an already-healthy AGY account does NOT probe.
        let mut edit_form = crate::model::AccountForm::from_config(&config);
        edit_form.alias = "Work AGY".into();
        edit_form.group_short_names = vec![crate::model::GroupShortName {
            id: DisplayItemId::group(&config.account.id, "gemini"),
            label: "Antigravity · Gemini".into(),
            short_name: "Gem".into(),
            default_short: "Agy-G".into(),
        }];
        assert!(!needs_antigravity_probe(
            &edit_form,
            std::slice::from_ref(&config),
            &snapshots
        ));

        // Changing cli_path forces re-probe.
        let mut path_form = edit_form.clone();
        path_form.cli_path = r"C:\Tools\agy.exe".into();
        assert!(needs_antigravity_probe(
            &path_form,
            std::slice::from_ref(&config),
            &snapshots
        ));

        // Unhealthy AGY account re-probes to recover.
        let mut broken = snap;
        broken.status = Status::AuthExpired;
        snapshots.insert(config.account.id.clone(), broken);
        assert!(needs_antigravity_probe(
            &edit_form,
            std::slice::from_ref(&config),
            &snapshots
        ));

        // Disabling never probes.
        let mut disable_form = edit_form.clone();
        disable_form.enabled = false;
        assert!(!needs_antigravity_probe(
            &disable_form,
            std::slice::from_ref(&config),
            &snapshots
        ));

        // Re-enabling a disabled account probes even if snapshot was Healthy.
        let mut disabled_cfg = config.clone();
        disabled_cfg.enabled = false;
        let mut healthy_snapshots = HashMap::new();
        let mut ok_snap = quota_core::Batch::demo_at(Utc::now()).accounts.remove(0);
        ok_snap.account = config.account.clone();
        ok_snap.status = Status::Healthy;
        healthy_snapshots.insert(config.account.id.clone(), ok_snap);
        assert!(needs_antigravity_probe(
            &edit_form,
            std::slice::from_ref(&disabled_cfg),
            &healthy_snapshots
        ));
    }

    #[test]
    fn same_display_meters_detects_schema_changes_but_ignores_value_changes() {
        let now = Utc::now();
        let a = quota_core::Batch::demo_at(now).accounts.remove(0);
        let mut b = a.clone();
        b.observed_at = Some(now + chrono::TimeDelta::seconds(60));
        if let quota_core::Limit::Ratio { remaining_percent } = &mut b.meters[0].limit {
            *remaining_percent = 42.0;
        }
        assert!(same_display_meters(&a, &b));

        b.meters[0].id = "1m".into();
        assert!(!same_display_meters(&a, &b));
    }
}
