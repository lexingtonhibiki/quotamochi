use std::{
    collections::{HashSet, VecDeque},
    env,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use quota_adapters::{antigravity, credentials, scheduler::Scheduler};
use quota_core::{
    config::{AccountConfig, CredentialRef, DataMode},
    display::{resolve_display_items, DisplayEdit},
    state_machine::FetchOutcome,
    Density, QuotaSnapshot, Reset, Status,
};
use quota_storage::{AccountEdit, Storage};
use quota_win::{
    dialog,
    ipc::{self, Command, Profile, View},
    tray::Tray,
    window::{cursor_position, write_atomic},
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
    appearance::{self, Appearance, Background, WIDGET_MAX, WIDGET_MIN},
    model::{discover_local_accounts, update_legacy_gog_label, Notice, NoticeKind, ThemeDraft},
    renderer::Renderer,
    ui, updates,
};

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
    Request(Request),
    SnapshotUpdated(u64, QuotaSnapshot),
    AntigravityProbe { token: u64, outcome: FetchOutcome },
    ReleaseChecked(Result<quota_adapters::releases::Release, &'static str>),
    QuitAcknowledged,
}

struct PendingAntigravity {
    token: u64,
    from_form: bool,
    config: AccountConfig,
    previous: Option<AccountConfig>,
}

struct ActiveWindow {
    renderer: Renderer,
    view: View,
    opening: Option<Instant>,
    burn_visible: bool,
    pointer: Option<PhysicalPosition<f64>>,
}

struct WidgetDrag {
    window: (i32, i32),
    cursor: (i32, i32),
}

enum SchedulerMsg {
    RefreshAll { force: bool },
    RefreshOne { id: String, force: bool },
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
}

impl Drop for SchedulerHost {
    fn drop(&mut self) {
        let _ = self.tx.send(SchedulerMsg::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct App {
    profile_dir: PathBuf,
    storage: Storage,
    scheduler: Option<SchedulerHost>,
    scheduler_generation: u64,
    proxy: EventLoopProxy<Event>,
    model: Model,
    active: Option<ActiveWindow>,
    last_view: View,
    recreate_count: u64,
    frame_count: u64,
    tray_attached: Arc<AtomicBool>,
    startup_to_tray_ms: f64,
    first_frame_ms: Option<f64>,
    repaint_at: Option<Instant>,
    widget_resize_at: Option<Instant>,
    widget_drag: Option<WidgetDrag>,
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
    if ui::migrate_stock_threshold(&mut theme) {
        storage.save_theme(&theme)?;
    }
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
    let snapshots = storage.snapshots()?;
    let audit_events = storage.audit_events()?;
    let mut model = Model::from_persisted(theme, prefs, configs, snapshots, audit_events);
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
    let initial_last_view = view_from_pref(&model.prefs.last_view);

    let event_loop = EventLoop::<Event>::with_user_event()
        .build()
        .map_err(|error| error.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let tray_proxy = event_loop.create_proxy();
    let _tray = Tray::start(move |command| {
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
        profile_dir: profile.dir().to_path_buf(),
        storage,
        scheduler: None,
        scheduler_generation: 0,
        proxy: event_loop.create_proxy(),
        model,
        active: None,
        last_view: initial_last_view,
        recreate_count: 0,
        frame_count: 0,
        tray_attached,
        startup_to_tray_ms,
        first_frame_ms: None,
        repaint_at: None,
        widget_resize_at: None,
        widget_drag: None,
        pending_frame: None,
        requests: [Request::new(commands, None)].into(),
        antigravity_probe_serial: 0,
        antigravity_probe: None,
        error: None,
    };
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

impl App {
    fn sync_display(&mut self) {
        if let Err(error) = self.reload_display() {
            self.model.display_notice = Some(format!("无法更新额度账本（{error}）。"));
        }
    }

    fn reload_display(&mut self) -> Result<(), String> {
        let current = self.storage.display_config()?.unwrap_or_default();
        let catalog = quota_adapters::display::catalog(&self.model.configured_accounts(), &current);
        self.model.display_config = self.storage.reconcile_display(&catalog)?;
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
        self.sync_scheduler();
        self.redraw();
        Ok(())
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
                Some("额度账本已在另一处更新，请按当前顺序重新操作。".into())
            }
            Err(error) => Some(format!("无法保存额度账本（{error}）。")),
        };
        self.redraw();
    }

    fn sync_scheduler(&mut self) {
        self.sync_display();
        self.scheduler = None;
        self.scheduler_generation += 1;
        let has_enabled = self.model.configured_configs.iter().any(|c| c.enabled);
        if !self.model.is_demo() && has_enabled {
            if let Ok(host) = SchedulerHost::spawn(
                &self.profile_dir,
                self.model.configured_configs.clone(),
                self.scheduler_generation,
                self.proxy.clone(),
            ) {
                self.scheduler = Some(host);
            }
        }
    }

    fn show(&mut self, event_loop: &ActiveEventLoop, view: View) -> Result<(), String> {
        self.save_widget_size();
        self.widget_drag = None;
        let widget_pos = self.widget_pos();
        let dashboard_size = (self.model.prefs.dashboard_w, self.model.prefs.dashboard_h);
        if let Some(active) = &mut self.active {
            let changed_shape = (active.view == View::Widget) != (view == View::Widget);
            if changed_shape {
                if active.view == View::Widget {
                    if let Some((x, y)) = active.renderer.window_origin() {
                        self.model.prefs.widget_x = Some(x);
                        self.model.prefs.widget_y = Some(y);
                    }
                } else if !active.renderer.window.is_maximized() {
                    let size = active.renderer.window.inner_size();
                    let scale = active.renderer.window.scale_factor().max(1.0);
                    self.model.prefs.dashboard_w = ((size.width as f64) / scale).round() as u32;
                    self.model.prefs.dashboard_h = ((size.height as f64) / scale).round() as u32;
                }
                let updated_widget_pos = self.model.prefs.widget_x.zip(self.model.prefs.widget_y);
                if view != View::Widget {
                    self.model.click_through = false;
                }
                active.renderer.configure(
                    view,
                    self.model.pinned,
                    updated_widget_pos,
                    (self.model.prefs.dashboard_w, self.model.prefs.dashboard_h),
                    &self.model.appearance.widget,
                    true,
                );
            } else {
                if !active
                    .renderer
                    .expand_widget(&self.model.appearance.widget, true)
                {
                    return Err("无法展开悬浮窗。".into());
                }
                active.renderer.set_title(view);
            }
            if active.view != view {
                active.burn_visible = false;
                active.pointer = None;
            }
            active.view = view;
            active.renderer.window.set_minimized(false);
            if view != View::Widget {
                active.renderer.window.focus_window();
            }
        } else {
            self.model.click_through = false;
            let opening = Instant::now();
            let renderer = Renderer::new(
                event_loop,
                view,
                self.model.pinned,
                widget_pos,
                dashboard_size,
                &self.model.appearance.widget,
            )?;
            self.active = Some(ActiveWindow {
                renderer,
                view,
                opening: Some(opening),
                burn_visible: false,
                pointer: None,
            });
            self.recreate_count += 1;
            self.first_frame_ms = None;
        }
        self.last_view = view;
        self.model.prefs.last_view = view_pref_str(view).into();
        let _ = self.storage.save_window_prefs(&self.model.prefs);
        self.redraw();
        Ok(())
    }

    fn widget_pos(&self) -> Option<(i32, i32)> {
        self.model.prefs.widget_x.zip(self.model.prefs.widget_y)
    }

    fn redraw(&self) {
        if let Some(active) = &self.active {
            active.renderer.window.request_redraw();
        }
    }

    fn set_click_through(&mut self, enabled: bool) {
        self.model.click_through = false;
        if let Some(active) = &mut self.active {
            if enabled && active.view == View::Widget {
                self.widget_drag = None;
                self.model.click_through = active
                    .renderer
                    .expand_widget(&self.model.appearance.widget, false);
            }
            let opacity = if active.view == View::Widget {
                self.model.appearance.widget.opacity
            } else {
                100
            };
            active
                .renderer
                .set_widget_effects(self.model.click_through, opacity);
        }
    }

    fn close(&mut self, event_loop: &ActiveEventLoop) {
        self.save_widget_size();
        if let Some(active) = &self.active {
            if active.view == View::Widget {
                if let Some((x, y)) = active.renderer.window_origin() {
                    self.model.prefs.widget_x = Some(x);
                    self.model.prefs.widget_y = Some(y);
                }
            } else {
                let size = active.renderer.window.inner_size();
                let scale = active.renderer.window.scale_factor().max(1.0);
                self.model.prefs.dashboard_w = ((size.width as f64) / scale).round() as u32;
                self.model.prefs.dashboard_h = ((size.height as f64) / scale).round() as u32;
            }
            let _ = self.storage.save_window_prefs(&self.model.prefs);
        }
        self.model.click_through = false;
        self.widget_drag = None;
        self.active = None;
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
        }
        if let Some(scheduler) = &self.scheduler {
            scheduler.refresh_all(true);
        }
    }

    fn finish_widget_drag(&mut self) {
        let Some(drag) = self.widget_drag.take() else {
            return;
        };
        self.save_widget_size();
        let Some(active) = self
            .active
            .as_mut()
            .filter(|active| active.view == View::Widget)
        else {
            return;
        };
        if active.renderer.window_origin() == Some(drag.window) {
            return;
        }
        if self.model.prefs.snap_enabled && !self.model.click_through {
            active
                .renderer
                .settle_widget_drag(!self.model.prefs.keep_expanded_at_edge);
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
                Command::Show(view) => self.show(event_loop, view).map(|()| {
                    self.pending_frame = Some(Command::Show(view));
                }),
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
                Command::ReloadDisplay => self.reload_display().map(|()| self.redraw()),
                Command::ReloadAccounts => self.reload_accounts(),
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
                Command::ImportLayout(ref path) => self.import_layout_path(path),
                Command::SetClickThrough(enabled) => {
                    self.set_click_through(enabled);
                    self.redraw();
                    Ok(())
                }
                Command::DisableClickThrough => {
                    self.set_click_through(false);
                    self.redraw();
                    Ok(())
                }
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
                            self.show(event_loop, self.last_view)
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
        self.model.preview_burn = Some(Instant::now());
        self.redraw();
    }

    fn update_heat(&mut self, snapshot: &QuotaSnapshot, previous: Option<&QuotaSnapshot>) {
        let id = &snapshot.account.id;
        if !self.model.appearance.burn_effect || snapshot.status != Status::Healthy {
            self.model.heat.remove(id);
            return;
        }
        let last = self.model.configured_snapshots.get(id);
        if snapshot.observed_at <= last.and_then(|old| old.observed_at) {
            return;
        }
        let Some(config) = self
            .model
            .configured_configs
            .iter()
            .find(|cfg| &cfg.account.id == id)
        else {
            return;
        };
        let utc = Utc::now();
        let now = Instant::now();
        let old_heat = self.model.heat.get(id).copied().unwrap_or_default();
        let next = std::array::from_fn(|index| {
            let meter_id = ui::burn::METERS[index];
            let meter = snapshot.meters.iter().find(|meter| meter.id == meter_id)?;
            let Reset::At { at } = meter.reset else {
                return None;
            };
            let time_left = (at - utc).to_std().ok()?;
            let old = old_heat[index].filter(|_| {
                last.is_some_and(|last| {
                    last.meters.iter().any(|meter| {
                        meter.id == meter_id
                            && matches!(meter.reset, Reset::At { at: old } if old == at)
                    })
                })
            });
            if let Some((change, strength)) = previous
                .and_then(|previous| ui::recent_usage(previous, snapshot, meter, utc))
                .and_then(|change| {
                    let strength = ui::burn::strength(meter_id, change.percent, change.seconds)?;
                    Some((change, strength))
                })
            {
                let hold =
                    ui::burn::hold(change.seconds, config.poll_interval_seconds()).min(time_left);
                return Some(ui::burn::Heat::warm(old, now, strength, hold));
            }
            let mut cooling = old?;
            cooling.cool(now);
            cooling.motion(now).map(|_| cooling)
        });
        if next.iter().any(Option::is_some) {
            self.model.heat.insert(id.clone(), next);
        } else {
            self.model.heat.remove(id);
        }
    }

    fn set_demo(&mut self, enabled: bool) {
        if self.model.demo_open == enabled {
            return;
        }
        self.model.demo_open = enabled;
        self.model.display_notice = None;
        self.model.selected = None;
        self.model.account_filter = crate::model::AccountFilter::All;
        self.model.heat.clear();
        self.sync_scheduler();
        self.redraw();
    }

    fn import_layout_path(&mut self, path: &Path) -> Result<(), String> {
        let appearance = Appearance::read(path, true)?;
        self.apply_appearance(appearance, true)?;
        self.model.layout_notice = Some(Notice {
            kind: NoticeKind::Success,
            text: "布局已应用。".into(),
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
        if matches!(self.model.updates.status, updates::Status::Checking) {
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
                    .map_err(|_| "无法启动版本检查。")
                    .and_then(|runtime| {
                        runtime.block_on(quota_adapters::releases::latest(&repo, updates::VERSION))
                    });
                let _ = proxy.send_event(Event::ReleaseChecked(result));
            })
            .is_err()
        {
            self.model.updates.status = updates::Status::Error("无法启动版本检查。");
        }
        self.redraw();
    }

    fn set_update_on_startup(&mut self, check_on_startup: bool) {
        let settings = updates::Settings { check_on_startup };
        match settings.save(&self.profile_dir) {
            Ok(()) => self.model.updates.settings = settings,
            Err(message) => self.model.updates.status = updates::Status::Error(message),
        }
        self.redraw();
    }

    fn apply_appearance(
        &mut self,
        appearance: Appearance,
        force_image: bool,
    ) -> Result<(), String> {
        let current = &self.model.appearance;
        let size_changed = (current.widget.width, current.widget.height)
            != (appearance.widget.width, appearance.widget.height);
        let path =
            |appearance: &Appearance| appearance.background.as_ref().map(|bg| bg.png.clone());
        let refresh_image = force_image || path(current) != path(&appearance);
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
        }
        self.model.appearance = appearance;
        if let Some(active) = self
            .active
            .as_mut()
            .filter(|active| active.view == View::Widget)
        {
            let widget = &self.model.appearance.widget;
            if size_changed && active.renderer.expand_widget(widget, false) {
                self.widget_resize_at = None;
                let _ = active
                    .renderer
                    .window
                    .request_inner_size(winit::dpi::LogicalSize::new(widget.width, widget.height));
            }
            active
                .renderer
                .set_widget_effects(self.model.click_through, widget.opacity);
        }
        self.redraw();
        Ok(())
    }

    fn save_widget_size(&mut self) {
        if self.widget_resize_at.take().is_none() {
            return;
        }
        let Some(active) = self.active.as_ref().filter(|active| {
            active.view == View::Widget && active.renderer.docked_edge().is_none()
        }) else {
            return;
        };
        let window = &active.renderer.window;
        let size = window.inner_size().to_logical::<u32>(window.scale_factor());
        let mut next = self.model.appearance.clone();
        next.widget.width = size.width.clamp(WIDGET_MIN.0, WIDGET_MAX.0);
        next.widget.height = size.height.clamp(WIDGET_MIN.1, WIDGET_MAX.1);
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

    fn import_theme_path(&mut self, path: &Path) -> Result<(), String> {
        let theme = self.storage.import_theme_from_path(path)?;
        self.model.theme = theme.clone();
        self.model.theme_draft = ThemeDraft::from_state(&theme, &self.model.prefs);
        self.model.theme_notice = Some(Notice {
            kind: NoticeKind::Success,
            text: format!("已导入并应用主题 JSON（{}）。", path.display()),
        });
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
            accounts_count: usize,
            configured_accounts_count: usize,
            widget_accounts_count: usize,
            display_revision: u64,
            display_order: Vec<&'a str>,
            widget_display_order: Vec<&'a str>,
            widget_width: u32,
            widget_height: u32,
            widget_opacity: u8,
            show_monthly: bool,
            account_colors: usize,
            update_status: &'static str,
            background_loaded: bool,
            burn_active: bool,
            sequence: u64,
            accent: &'a str,
            theme_density: &'a str,
            theme_low_threshold: u8,
            render_backend: &'a str,
            click_through: bool,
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
            view: match self.active.as_ref().map(|active| active.view) {
                None => "tray",
                Some(View::Dashboard) => "dashboard",
                Some(View::Widget) => "widget",
                Some(View::Theme) => "theme",
                Some(View::Accounts) => "accounts",
            },
            recreate_count: self.recreate_count,
            frame_count: self.frame_count,
            tray_attached: self.tray_attached.load(Ordering::Relaxed),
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
            widget_height: self.model.appearance.widget.height,
            widget_opacity: self.model.appearance.widget.opacity,
            show_monthly: self.model.appearance.show_monthly,
            account_colors: self.model.appearance.account_colors.len(),
            update_status: match &self.model.updates.status {
                updates::Status::Idle => "idle",
                updates::Status::Checking => "checking",
                updates::Status::Checked(release) if release.update_available => "available",
                updates::Status::Checked(_) => "current",
                updates::Status::Error(_) => "error",
            },
            background_loaded: self.model.background.is_some(),
            burn_active: self
                .active
                .as_ref()
                .is_some_and(|active| active.burn_visible),
            sequence: self.model.mock_batch.sequence,
            accent: &self.model.theme.accent,
            theme_density: match self.model.theme.density {
                Density::Comfortable => "comfortable",
                Density::Compact => "compact",
            },
            theme_low_threshold: self.model.theme.low_threshold,
            render_backend: if self.active.is_some() {
                "egui/software/gdi"
            } else {
                "none"
            },
            click_through: self.model.click_through,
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
        let view = active.view;
        let dock_frame = active.renderer.advance_dock_motion(Instant::now());
        let dock = active.renderer.docked_edge();
        let mut actions = Vec::new();
        let mut burn_visible = false;
        let result = active.renderer.render(&theme, capture, |ctx| {
            actions.clear();
            if let Some(dock_frame) = dock_frame {
                ui::draw_widget_motion(ctx, &self.model, dock_frame);
            } else if let Some(edge) = dock {
                ui::draw_docked(ctx, edge, &theme, &mut actions);
            } else {
                ui::burn::begin_frame(ctx);
                ui::draw(ctx, view, &mut self.model, &mut actions);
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
                active.burn_visible =
                    burn_visible && active.renderer.window.is_minimized() != Some(true);
                if dock_frame.is_some() {
                    self.repaint_at = Some(now + crate::renderer::DOCK_FRAME_INTERVAL);
                } else if dock.is_some() {
                    self.repaint_at = (delay != Duration::MAX)
                        .then(|| now + delay.max(Duration::from_millis(16)));
                } else if delay.is_zero() {
                    self.repaint_at = None;
                    self.redraw();
                } else {
                    let delay = if active.burn_visible {
                        let frame = match view {
                            View::Widget => 62,
                            View::Theme => 55,
                            View::Dashboard | View::Accounts => 120,
                        };
                        delay.min(Duration::from_millis(frame))
                    } else {
                        delay
                    };
                    self.repaint_at = Some(now + delay.min(Duration::from_secs(30)));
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
                ui::Action::Show(view) => self.enqueue(event_loop, Command::Show(view)),
                ui::Action::ShowAccountDetail(id) => {
                    self.model.selected = Some(id);
                    self.model.account_filter = crate::model::AccountFilter::All;
                    self.enqueue(event_loop, Command::Show(View::Dashboard));
                }
                ui::Action::Close => self.enqueue(event_loop, Command::CloseWindow),
                ui::Action::TogglePin => {
                    self.model.pinned = !self.model.pinned;
                    self.model.prefs.pinned = self.model.pinned;
                    self.model.theme_draft.pinned_default = self.model.pinned;
                    let _ = self.storage.save_window_prefs(&self.model.prefs);
                    if let Some(active) = &self.active {
                        active
                            .renderer
                            .set_pin(active.view == View::Widget && self.model.pinned);
                    }
                    self.redraw();
                }
                ui::Action::ToggleClickThrough => {
                    let next = !self.model.click_through;
                    self.set_click_through(next);
                    self.redraw();
                }
                ui::Action::SetEdgeAutoHide(enabled) => {
                    let mut prefs = self.model.prefs.clone();
                    prefs.keep_expanded_at_edge = !enabled;
                    match self.storage.save_window_prefs(&prefs) {
                        Ok(()) => {
                            self.model.prefs = prefs;
                            self.model.layout_notice = None;
                        }
                        Err(text) => {
                            self.model.layout_notice = Some(Notice {
                                kind: NoticeKind::Error,
                                text,
                            });
                        }
                    }
                    self.redraw();
                }
                ui::Action::Drag => {
                    if let Some(active) = &self.active {
                        let _ = active.renderer.window.drag_window();
                    }
                }
                ui::Action::Minimize => {
                    if let Some(active) = &self.active {
                        active.renderer.window.set_minimized(true);
                    }
                }
                ui::Action::ToggleMaximize => {
                    if let Some(active) = &self.active {
                        let window = &active.renderer.window;
                        window.set_maximized(!window.is_maximized());
                    }
                }
                ui::Action::Resize(direction) => {
                    if let Some(active) = &self.active {
                        let window = &active.renderer.window;
                        if !window.is_maximized() {
                            if active.view == View::Widget {
                                self.widget_resize_at =
                                    Some(Instant::now() + Duration::from_millis(220));
                            }
                            let _ = window.drag_resize_window(direction);
                        }
                    }
                }
                ui::Action::ShowProviderAccounts(provider) => {
                    self.model.provider_filter = Some(provider);
                    self.model.account_selection = None;
                    self.model.account_selection_expanded = false;
                    self.enqueue(event_loop, Command::Show(View::Accounts));
                }
                ui::Action::RefreshAll => {
                    self.refresh_all();
                    self.redraw();
                }
                ui::Action::RefreshAccount(id) => {
                    if let Some(scheduler) = &self.scheduler {
                        scheduler.refresh_one(id, true);
                    }
                    self.redraw();
                }
                ui::Action::Select(id) => {
                    self.model.selected = id;
                    self.redraw();
                }
                ui::Action::SaveAndApplyTheme {
                    theme,
                    snap_enabled,
                    pinned_default,
                } => {
                    match self.storage.save_theme(&theme) {
                        Ok(()) => {
                            self.model.theme = theme.clone();
                            self.model.prefs.snap_enabled = snap_enabled;
                            self.model.prefs.pinned = pinned_default;
                            self.model.pinned = pinned_default;
                            let _ = self.storage.save_window_prefs(&self.model.prefs);
                            self.model.theme_draft =
                                ThemeDraft::from_state(&theme, &self.model.prefs);
                            self.model.theme_notice = Some(Notice {
                                kind: NoticeKind::Success,
                                text: "已自动保存".into(),
                            });
                        }
                        Err(err) => {
                            self.model.theme_notice = Some(Notice {
                                kind: NoticeKind::Error,
                                text: err,
                            });
                        }
                    }
                    self.redraw();
                }
                ui::Action::ImportThemeDialog => {
                    let owner = self.active.as_ref().map(|a| a.renderer.hwnd_raw());
                    if let Some(path) = dialog::open_json_file(owner) {
                        if let Err(err) = self.import_theme_path(&path) {
                            self.model.theme_notice = Some(Notice {
                                kind: NoticeKind::Error,
                                text: format!("导入失败，已保留原主题：{err}"),
                            });
                        }
                        self.redraw();
                    }
                }
                ui::Action::ExportThemeDialog => {
                    let owner = self.active.as_ref().map(|a| a.renderer.hwnd_raw());
                    if let Some(path) = dialog::save_json_file(owner, "quota-theme.json") {
                        match self.export_theme_path(&path) {
                            Ok(()) => {
                                self.model.theme_notice = Some(Notice {
                                    kind: NoticeKind::Success,
                                    text: format!("主题 JSON 已导出至 {}。", path.display()),
                                });
                            }
                            Err(err) => {
                                self.model.theme_notice = Some(Notice {
                                    kind: NoticeKind::Error,
                                    text: format!("导出失败：{err}"),
                                });
                            }
                        }
                        self.redraw();
                    }
                }
                ui::Action::UpdateAppearance(appearance) => {
                    self.change_appearance(appearance);
                }
                ui::Action::ToggleMonthly => {
                    let mut layout = self.model.appearance.clone();
                    layout.show_monthly = !layout.show_monthly;
                    self.change_appearance(layout);
                }
                ui::Action::SetAccountColor { account_id, color } => {
                    let mut layout = self.model.appearance.clone();
                    match color {
                        Some(color) => {
                            layout.account_colors.insert(account_id, color);
                        }
                        None => {
                            layout.account_colors.remove(&account_id);
                        }
                    }
                    self.change_appearance(layout);
                }
                ui::Action::CheckRelease => self.check_release(),
                ui::Action::SetUpdateOnStartup(enabled) => self.set_update_on_startup(enabled),
                ui::Action::OpenProject => {
                    let owner = self
                        .active
                        .as_ref()
                        .map(|active| active.renderer.hwnd_raw());
                    let url = format!("https://github.com/{}", updates::release_repository());
                    if !dialog::open_https_page(owner, &url) {
                        self.model.updates.status =
                            updates::Status::Error("无法打开 GitHub 项目页。");
                        self.redraw();
                    }
                }
                ui::Action::OpenReleasePage => {
                    if let updates::Status::Checked(release) = &self.model.updates.status {
                        let owner = self
                            .active
                            .as_ref()
                            .map(|window| window.renderer.hwnd_raw());
                        if release.update_available && !dialog::open_https_page(owner, &release.url)
                        {
                            self.model.updates.status = updates::Status::Error(
                                "无法打开默认浏览器，可从 GitHub 仓库进入发布页。",
                            );
                            self.redraw();
                        }
                    }
                }
                ui::Action::EditDisplay { revision, edit } => self.edit_display(revision, &edit),
                ui::Action::PreviewBurn => self.preview_burn(),
                ui::Action::ImportLayoutDialog => {
                    let owner = self.active.as_ref().map(|a| a.renderer.hwnd_raw());
                    if let Some(path) = dialog::open_json_file(owner) {
                        if let Err(text) = self.import_layout_path(&path) {
                            self.model.layout_notice = Some(Notice {
                                kind: NoticeKind::Error,
                                text,
                            });
                        }
                        self.redraw();
                    }
                }
                ui::Action::ChooseBackground => {
                    let owner = self.active.as_ref().map(|a| a.renderer.hwnd_raw());
                    if let Some(png) = dialog::open_png_file(owner) {
                        let mut layout = self.model.appearance.clone();
                        let opacity = layout.background.as_ref().map_or(18, |bg| bg.opacity);
                        layout.background = Some(Background { png, opacity });
                        self.model.layout_notice =
                            self.apply_appearance(layout, true)
                                .err()
                                .map(|text| Notice {
                                    kind: NoticeKind::Error,
                                    text,
                                });
                        self.redraw();
                    }
                }
                ui::Action::SetDemo(enabled) => self.set_demo(enabled),
                ui::Action::ConnectLocal => {
                    self.model.account_notice = Some(match self.connect_local_accounts() {
                        Ok(0) => Notice {
                            kind: NoticeKind::Info,
                            text: "账号已显示在列表中。要连接其他账号，请选择平台或自定义来源。"
                                .into(),
                        },
                        Ok(count) => Notice {
                            kind: NoticeKind::Success,
                            text: format!("已接入 {count} 个本机账号，正在读取用量。"),
                        },
                        Err(text) => Notice {
                            kind: NoticeKind::Error,
                            text,
                        },
                    });
                    self.redraw();
                }
                ui::Action::ConnectAntigravity => {
                    if let Err(text) = self.start_antigravity_probe(true) {
                        self.model.account_notice = Some(Notice {
                            kind: NoticeKind::Error,
                            text,
                        });
                        self.redraw();
                    }
                }
                ui::Action::OpenAntigravity => {
                    let path = if self.model.account_form.open {
                        self.model.account_form.tool_path()
                    } else {
                        self.model
                            .configured_configs
                            .iter()
                            .find(|config| {
                                Some(config.account.id.as_str())
                                    == self.model.account_selection.as_deref()
                            })
                            .and_then(|config| config.cli_path.as_deref())
                    };
                    let result = antigravity::locate_binary(path)
                        .ok_or_else(|| "请先安装或选择 Antigravity CLI。".to_owned())
                        .and_then(|exe| start_local_login(&mut std::process::Command::new(exe)));
                    if let Err(text) = result {
                        self.model.account_notice = Some(Notice {
                            kind: NoticeKind::Error,
                            text,
                        });
                        self.redraw();
                    }
                }
                ui::Action::OpenCodexLogin => {
                    if let Err(text) = self.open_codex_login() {
                        self.model.account_notice = Some(Notice {
                            kind: NoticeKind::Error,
                            text,
                        });
                        self.redraw();
                    }
                }
                ui::Action::OpenHelp(url) => {
                    let owner = self
                        .active
                        .as_ref()
                        .map(|active| active.renderer.hwnd_raw());
                    if !dialog::open_https_page(owner, url) {
                        self.model.account_notice = Some(Notice {
                            kind: NoticeKind::Error,
                            text: "无法打开帮助网页。".into(),
                        });
                        self.redraw();
                    }
                }
                ui::Action::BrowseAccountFile(field) => self.browse_account_file(field),
                ui::Action::SaveAccountForm => {
                    self.save_account_form();
                    self.redraw();
                }
                ui::Action::ToggleAccountEnabled { id, enabled } => {
                    if let Some(index) = self
                        .model
                        .configured_configs
                        .iter()
                        .position(|c| c.account.id == id)
                    {
                        let mut config = self.model.configured_configs[index].clone();
                        let reenabled = !config.enabled && enabled;
                        config.enabled = enabled;
                        self.scheduler = None;
                        let result = if reenabled {
                            self.storage.save_account_config_and_clear_snapshot(&config)
                        } else {
                            self.storage.save_account_config(&config)
                        };
                        match result {
                            Ok(()) => {
                                self.model.configured_configs[index] = config;
                                self.model.heat.remove(&id);
                                if reenabled {
                                    self.model.configured_snapshots.remove(&id);
                                    self.model.previous_snapshots.remove(&id);
                                }
                            }
                            Err(error) => {
                                self.model.account_notice = Some(Notice {
                                    kind: NoticeKind::Error,
                                    text: format!("更新账号状态失败：{error}"),
                                });
                            }
                        }
                        self.sync_scheduler();
                    }
                    self.redraw();
                }
                ui::Action::DeleteAccount(id) => {
                    self.delete_account(&id);
                    self.redraw();
                }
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
        self.model.provider_filter = None;
        if !self
            .model
            .configured_configs
            .iter()
            .any(|config| config.enabled)
        {
            return Err("暂未找到可复用的登录。请选择左侧平台，按平台步骤登录或粘贴密钥。".into());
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
            return Err("请先安装或选择 Antigravity CLI，再登录 Google 账号。".into());
        }
        let previous = persisted
            .into_iter()
            .find(|old| old.account.id == config.account.id);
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
            return Err("无法启动 Antigravity 验证。请重启应用后重试。".into());
        }
        self.antigravity_probe = Some(PendingAntigravity {
            token,
            from_form,
            config,
            previous,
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
                ) {
                    Ok(alias) => {
                        if pending.from_form {
                            self.model.account_form.open = false;
                            self.model.account_form.antigravity_error = None;
                        }
                        self.model.account_notice = Some(Notice {
                            kind: NoticeKind::Success,
                            text: format!(
                                "已验证本机 Antigravity 登录并连接「{alias}」，读取到 {} 项额度。",
                                observation.meters.len()
                            ),
                        });
                    }
                    Err(code) => {
                        if pending.from_form {
                            self.model.account_form.antigravity_error = Some(code.into());
                        } else {
                            self.model.account_notice = Some(Notice {
                                kind: NoticeKind::Error,
                                text: if code == "antigravity_account_conflict" {
                                    "Antigravity 账号配置在验证期间已变化，请重新连接。".into()
                                } else {
                                    "已验证登录，但保存 Antigravity 账号失败。请重试。".into()
                                },
                            });
                        }
                    }
                }
            }
            other => {
                let code = fetch_failure_code(&other);
                if pending.from_form {
                    self.model.account_form.antigravity_error = Some(code.into());
                } else {
                    self.model.account_notice = Some(Notice {
                        kind: NoticeKind::Error,
                        text: format!(
                            "Antigravity 验证失败（{code}）。请检查官方 CLI 安装与登录后重试。"
                        ),
                    });
                }
            }
        }
        self.redraw();
    }

    fn apply_antigravity_connection(
        &mut self,
        config: &AccountConfig,
        previous: Option<&AccountConfig>,
        observation: &QuotaSnapshot,
    ) -> Result<String, &'static str> {
        let display = self
            .storage
            .display_config()
            .map_err(|_| "storage_unavailable")?
            .unwrap_or_default();
        let catalog = quota_adapters::display::catalog(std::slice::from_ref(observation), &display);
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
        self.model.account_selection = Some(config.account.id.clone());
        self.model.account_selection_expanded = true;
        self.model.provider_filter = None;
        if self.model.is_demo() {
            self.set_demo(false);
        } else {
            self.sync_scheduler();
        }
        Ok(config.account.alias.clone())
    }

    fn open_codex_login(&self) -> Result<(), String> {
        let form = &self.model.account_form;
        let exe = quota_adapters::codex::locate_binary(form.tool_path())
            .ok_or("请先安装 Codex CLI，或在下方选择它的程序文件。")?;
        let mut command = std::process::Command::new(exe);
        command.args(["-c", r#"cli_auth_credentials_store="file""#, "login"]);
        if form.cred_kind == crate::model::CredentialKind::ProfilePath {
            let path = Path::new(form.cred_profile_path.trim());
            if !path.is_absolute() || !path.is_dir() {
                return Err("请先选择 Codex 登录目录。".into());
            }
            command.env("CODEX_HOME", path);
        }
        start_local_login(&mut command)
    }

    fn browse_account_file(&mut self, field: ui::AccountFile) {
        let owner = self
            .active
            .as_ref()
            .map(|active| active.renderer.hwnd_raw());
        let selected = match field {
            ui::AccountFile::CodexLogin | ui::AccountFile::HarnessJson => {
                dialog::open_json_file(owner)
            }
            ui::AccountFile::ProviderCli | ui::AccountFile::HarnessCli => {
                dialog::open_executable(owner)
            }
        };
        let Some(path) = selected else {
            return;
        };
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
                        text: "请选择已有 Codex 登录目录中的 auth.json。".into(),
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
        }
        self.redraw();
    }

    fn save_account_form(&mut self) {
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
                text: format!("账号 ID `{}` 已存在，请更换唯一标识。", config.account.id),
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
                    text: format!("Codex Profile 校验失败 ({code})：请填写存在、唯一且非默认 ~/.codex 的目录。"),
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
                text: "此本机登录已被另一个账号使用。".into(),
            });
            return;
        }
        if config.account.provider == antigravity::PROVIDER
            && config.harness.is_none()
            && self
                .model
                .account_form
                .editing_id
                .as_deref()
                .is_some_and(|id| {
                    self.model
                        .configured_configs
                        .iter()
                        .find(|old| old.account.id.as_str() == id)
                        .is_some_and(|old| old.cli_path != config.cli_path)
                })
        {
            if let Err(err) = self.start_antigravity_probe(true) {
                self.model.account_notice = Some(Notice {
                    kind: NoticeKind::Error,
                    text: err,
                });
            }
            return;
        }
        let reset_observation = secret.is_some()
            || self
                .model
                .configured_configs
                .iter()
                .find(|old| old.account.id == config.account.id)
                .is_none_or(|old| {
                    old.account.provider != config.account.provider
                        || old.credential != config.credential
                        || old.harness != config.harness
                        || old.base_url != config.base_url
                        || old.cli_path != config.cli_path
                        || !old.enabled && config.enabled
                });
        if let (CredentialRef::WindowsCredential { target }, Some(raw_secret)) =
            (&config.credential, secret)
        {
            let secret = credentials::SecretString::new(raw_secret);
            if let Err(code) = credentials::write_windows_credential(target, &secret) {
                self.model.account_notice = Some(Notice {
                    kind: NoticeKind::Error,
                    text: format!("写入 Windows 凭据管理器失败 ({code})。"),
                });
                return;
            }
        }
        let saved = if reset_observation {
            self.scheduler = None;
            self.storage.save_account_config_and_clear_snapshot(&config)
        } else {
            self.storage.save_account_config(&config)
        };
        if let Err(err) = saved {
            if reset_observation {
                self.sync_scheduler();
            }
            self.model.account_notice = Some(Notice {
                kind: NoticeKind::Error,
                text: format!("保存账号配置失败：{err}"),
            });
            return;
        }
        if reset_observation {
            self.model.configured_snapshots.remove(&config.account.id);
            self.model.previous_snapshots.remove(&config.account.id);
            self.model.heat.remove(&config.account.id);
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
        self.model.account_selection = Some(config.account.id.clone());
        self.model.account_selection_expanded = true;
        self.model.provider_filter = None;
        self.model.account_form.open = false;
        self.model.account_form.cred_secret_input.clear();
        if self.model.is_demo() {
            self.set_demo(false);
        } else {
            self.sync_scheduler();
        }
        if config.enabled && !self.model.is_demo() {
            if let Some(scheduler) = &self.scheduler {
                scheduler.refresh_one(config.account.id.clone(), true);
            }
        }
        self.model.account_notice = Some(Notice {
            kind: NoticeKind::Success,
            text: if config.enabled && reset_observation {
                format!("已保存「{}」，正在读取用量。", config.account.alias)
            } else {
                format!("已保存「{}」。", config.account.alias)
            },
        });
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
                    text: format!("删除账号失败：{error}"),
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
            if self.model.selected.as_deref() == Some(id) {
                self.model.selected = None;
            }
            self.sync_scheduler();
            self.model.account_notice = Some(Notice {
                kind: NoticeKind::Info,
                text: format!("已删除账号「{}」。", removed.account.alias),
            });
        }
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
        .map_err(|_| "无法打开本机登录程序。".into())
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
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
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
                if let Some(previous) = previous {
                    self.model
                        .previous_snapshots
                        .insert(account_id.clone(), previous);
                }
                self.model.configured_snapshots.insert(account_id, snapshot);
                self.sync_display();
                self.model.audit_events = self.storage.audit_events().unwrap_or_default();
                self.redraw();
            }
            Event::SnapshotUpdated(_, _) => {}
            Event::AntigravityProbe { token, outcome } => {
                self.finish_antigravity_probe(token, outcome)
            }
            Event::ReleaseChecked(result) => {
                self.model.updates.status = match result {
                    Ok(release) => updates::Status::Checked(release),
                    Err(message) => updates::Status::Error(message),
                };
                self.redraw();
            }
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
            _ => {}
        }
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
            && active.view == View::Widget
            && active.renderer.docked_edge().is_none()
            && !self.model.click_through
        {
            if let Some((point, client)) = active.pointer.zip(window.inner_position().ok()) {
                let scale = window.scale_factor();
                let logical = point.to_logical::<f32>(scale);
                let width = window.inner_size().to_logical::<f32>(scale).width;
                if ui::widget_drag_area(width).contains(egui::pos2(logical.x, logical.y)) {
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
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                self.close(event_loop);
                self.process_requests(event_loop);
            }
            WindowEvent::RedrawRequested => self.paint(event_loop),
            WindowEvent::Occluded(true) => {
                active.burn_visible = false;
                if !active.renderer.dock_animating() {
                    self.repaint_at = None;
                }
            }
            WindowEvent::Occluded(false) => self.redraw(),
            _ => {
                if active.view == View::Widget
                    && matches!(event, WindowEvent::Resized(_))
                    && self.widget_resize_at.is_some()
                {
                    self.widget_resize_at = Some(Instant::now() + Duration::from_millis(220));
                }
                let renderer = &mut active.renderer;
                let response = renderer.input.on_window_event(&renderer.window, &event);
                let suppress_focus_repaint =
                    matches!(event, WindowEvent::Focused(_)) && !renderer.wants_keyboard_input();
                if !renderer.dock_animating()
                    && ((!suppress_focus_repaint && response.repaint)
                        || matches!(
                            event,
                            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
                        ))
                {
                    renderer.window.request_redraw();
                }
            }
        }
        if released {
            self.finish_widget_drag();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let next = [self.repaint_at, self.widget_resize_at]
            .into_iter()
            .flatten()
            .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

fn view_from_pref(pref: &str) -> View {
    match pref {
        "widget" => View::Widget,
        "theme" => View::Theme,
        "accounts" => View::Accounts,
        _ => View::Dashboard,
    }
}

fn view_pref_str(view: View) -> &'static str {
    match view {
        View::Widget => "widget",
        View::Dashboard => "dashboard",
        View::Theme => "theme",
        View::Accounts => "accounts",
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
