use std::{
    collections::{HashMap, HashSet},
    env,
    io::{self, stdout},
    time::Duration,
};

use chrono::{DateTime, Local, Utc};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use quota_adapters::{display::catalog, fetch_account};
use quota_core::{
    config::{AccountConfig, DataMode},
    display::{resolve_display_items, DisplayCatalog, DisplayConfig, ResolvedDisplayItem},
    format::{amount_text, countdown, percentage, provider_meta, remaining_text, status_text},
    state_machine::apply_outcome,
    Batch, Limit, QuotaSnapshot, Reset, Source, Status, Theme, Unit,
};
use quota_storage::{AuditKind, Storage};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState},
    Terminal,
};

struct AppState {
    storage: Storage,
    mock_batch: Batch,
    configs: Vec<AccountConfig>,
    snapshots: HashMap<String, QuotaSnapshot>,
    display: DisplayConfig,
    theme: Theme,
    mode: DataMode,
    selected: usize,
    provider_filter: Option<String>,
    last_refresh: DateTime<Utc>,
}

impl AppState {
    fn open(mode: DataMode) -> Result<Self, String> {
        let dir = quota_storage::profile_dir()?;
        let storage = Storage::open(&dir)?;
        let theme = storage.theme()?.unwrap_or_default();
        let configs = storage.account_configs()?;
        let snapshots = storage
            .snapshots()?
            .into_iter()
            .map(|s| (s.account.id.clone(), s))
            .collect();
        let now = Utc::now();
        let mut state = Self {
            storage,
            mock_batch: Batch::demo_at(now),
            configs,
            snapshots,
            display: DisplayConfig::default(),
            theme,
            mode,
            selected: 0,
            provider_filter: None,
            last_refresh: now,
        };
        state.sync_display()?;
        Ok(state)
    }

    fn visible_accounts(&self) -> Vec<QuotaSnapshot> {
        let list = match self.mode {
            DataMode::Mock => self.mock_batch.accounts.clone(),
            DataMode::Configured | DataMode::Mixed => self.configured_accounts(),
        };
        match &self.provider_filter {
            None => list,
            Some(filter) => list
                .into_iter()
                .filter(|s| &s.account.provider == filter)
                .collect(),
        }
    }

    fn configured_accounts(&self) -> Vec<QuotaSnapshot> {
        let now = Utc::now();
        self.configs
            .iter()
            .map(|config| config.display_snapshot(self.snapshots.get(&config.account.id), now))
            .collect()
    }

    fn sync_display(&mut self) -> Result<(), String> {
        if self.mode == DataMode::Mock {
            self.display
                .reconcile(&catalog(&self.mock_batch.accounts, &self.display));
        } else {
            let current = self.storage.display_config()?.unwrap_or_default();
            let definitions = catalog(&self.configured_accounts(), &current);
            self.display = self.storage.reconcile_display(&definitions)?;
        }
        Ok(())
    }

    fn rows<'a>(
        &'a self,
        accounts: &'a [QuotaSnapshot],
        definitions: &'a DisplayCatalog,
    ) -> Vec<ResolvedDisplayItem<'a>> {
        resolve_display_items(accounts, definitions, &self.display)
            .into_iter()
            .filter(|row| row.selection.enabled)
            .collect()
    }

    fn refresh(&mut self) -> Result<(), String> {
        let now = Utc::now();
        if self.mode == DataMode::Mock {
            self.mock_batch.refresh_demo(now);
        } else {
            self.configs = self.storage.account_configs()?;
            self.snapshots = self
                .storage
                .snapshots()?
                .into_iter()
                .map(|snapshot| (snapshot.account.id.clone(), snapshot))
                .collect();
        }
        if self.mode != DataMode::Mock && self.configs.iter().any(|c| c.enabled) {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            let configs = self.configs.clone();
            let prev = self.snapshots.clone();
            let updates = rt.block_on(async {
                let mut out = Vec::new();
                for cfg in configs.iter().filter(|c| c.enabled) {
                    let outcome = fetch_account(cfg, &configs, None).await;
                    let src = if cfg.harness.is_some() {
                        Source::Harness
                    } else {
                        Source::Live
                    };
                    if let Ok(snap) =
                        apply_outcome(prev.get(&cfg.account.id), &cfg.account, src, outcome)
                    {
                        out.push(snap);
                    }
                }
                out
            });
            for snap in updates {
                let kind = if snap.status == Status::Healthy {
                    AuditKind::Collected
                } else {
                    AuditKind::Failed
                };
                let _ = self.storage.save_poll_update(&snap, kind, now);
                self.snapshots.insert(snap.account.id.clone(), snap);
            }
        }
        self.last_refresh = now;
        self.sync_display()
    }
}

fn format_mode_tag(mode: DataMode) -> &'static str {
    match mode {
        DataMode::Mock => "Mock",
        DataMode::Configured | DataMode::Mixed => "Configured",
    }
}

fn format_sample(snapshot: &QuotaSnapshot) -> String {
    if snapshot.source == Source::Mock {
        return "Mock".into();
    }
    snapshot.observed_at.map_or_else(
        || "—".into(),
        |at| at.with_timezone(&Local).format("%H:%M").to_string(),
    )
}

fn format_meter_brief(row: &ResolvedDisplayItem<'_>, theme: &Theme, now: DateTime<Utc>) -> String {
    if row.meters().next().is_none() {
        return row
            .snapshot
            .problem
            .as_deref()
            .map_or_else(|| "—".into(), |p| format!("problem:{p}"));
    }
    row.meters()
        .map(|m| {
            let val = match &m.limit {
                Limit::Amount {
                    remaining,
                    total,
                    unit,
                    ..
                } if *unit != Unit::Credit => {
                    format!("{remaining}/{}", amount_text(total, *unit))
                }
                _ => remaining_text(&m.limit, theme.value_mode),
            };
            match m.reset {
                Reset::At { at } => {
                    let cd = if theme.show_countdown {
                        countdown(at, now)
                    } else {
                        at.with_timezone(&Local).format("%m/%d %H:%M").to_string()
                    };
                    format!("{}: {} ({})", m.label, val, cd)
                }
                Reset::Unknown => format!("{}: {} (时间未知)", m.label, val),
                Reset::None => format!("{}: {}", m.label, val),
            }
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn format_once_report(
    rows: &[ResolvedDisplayItem<'_>],
    theme: &Theme,
    mode: DataMode,
    now: DateTime<Utc>,
) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "QuotaMochi TUI [{}] ({} accounts, last observation {})",
        format_mode_tag(mode),
        rows.iter()
            .map(|row| &row.snapshot.account.id)
            .collect::<HashSet<_>>()
            .len(),
        rows.iter()
            .filter_map(|row| row.snapshot.observed_at)
            .max()
            .map(|at| at.with_timezone(&Local).format("%H:%M:%S").to_string())
            .unwrap_or_else(|| "—".into())
    ));
    for row in rows {
        let account = row.snapshot;
        let meta = provider_meta(&account.account.provider);
        let label = if account.source == Source::Mock {
            meta.name.as_str()
        } else {
            row.label(false)
        };
        lines.push(format!(
            "{} | {} | {} | {} | {}",
            account.account.id,
            label,
            status_text(account.status),
            format_sample(account),
            format_meter_brief(row, theme, now)
        ));
    }
    lines.join("\n")
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Terminal<CrosstermBackend<io::Stdout>>> {
        enable_raw_mode()?;
        execute!(stdout(), EnterAlternateScreen)?;
        Terminal::new(CrosstermBackend::new(stdout()))
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(stdout(), LeaveAlternateScreen);
    }
}

fn run_interactive(state: &mut AppState) -> Result<(), String> {
    let mut terminal = TerminalGuard::enter().map_err(|e| e.to_string())?;
    let _guard = TerminalGuard;

    loop {
        if state.mode != DataMode::Mock {
            state.display = state.storage.display_config()?.unwrap_or_default();
        }
        let accounts = state.visible_accounts();
        let definitions = catalog(&accounts, &state.display);
        let row_count = state.rows(&accounts, &definitions).len();
        if state.selected >= row_count {
            state.selected = row_count.saturating_sub(1);
        }
        let rows = state.rows(&accounts, &definitions);
        terminal
            .draw(|frame| draw_tui(frame, state, &rows))
            .map_err(|e| e.to_string())?;

        if event::poll(Duration::from_millis(500)).map_err(|e| e.to_string())? {
            if let Event::Key(key) = event::read().map_err(|e| e.to_string())? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('r') | KeyCode::Char('R') => {
                        let _ = state.refresh();
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        state.selected = state.selected.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        if state.selected + 1 < row_count {
                            state.selected += 1;
                        }
                    }
                    KeyCode::Char('0') => state.provider_filter = None,
                    KeyCode::Char('1') => state.provider_filter = Some("opencode-go".into()),
                    KeyCode::Char('2') => state.provider_filter = Some("codex".into()),
                    KeyCode::Char('3') => state.provider_filter = Some("opendesign".into()),
                    KeyCode::Char('4') => state.provider_filter = Some("deepseek".into()),
                    KeyCode::Char('5') => {
                        state.provider_filter = Some(quota_adapters::antigravity::PROVIDER.into())
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn draw_tui(frame: &mut ratatui::Frame, state: &AppState, items: &[ResolvedDisplayItem<'_>]) {
    let now = Utc::now();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(5),
        ])
        .split(frame.area());

    let attention = items
        .iter()
        .filter(|item| item.snapshot.status != Status::Healthy)
        .count();
    let low_windows = items
        .iter()
        .flat_map(ResolvedDisplayItem::meters)
        .filter_map(|m| percentage(&m.limit))
        .filter(|p| *p <= f64::from(state.theme.low_threshold))
        .count();

    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            "QuotaMochi TUI ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("[{}]  ", format_mode_tag(state.mode)),
            Style::default().fg(Color::Yellow),
        ),
        Span::raw(format!(
            "显示项: {}  需查看: {}  低额度: {}  |  r:刷新 ↑↓:选择 0-5:过滤 q:退出",
            items.len(),
            attention,
            low_windows
        )),
    ]))
    .block(Block::default().borders(Borders::ALL).title("QuotaMochi"));
    frame.render_widget(header, chunks[0]);

    let rows: Vec<Row> = items
        .iter()
        .map(|item| {
            let account = item.snapshot;
            let status_fg = match account.status {
                Status::Healthy => Color::Green,
                Status::StaleCache => Color::Gray,
                Status::RateLimited => Color::Yellow,
                Status::AuthExpired | Status::AdapterError => Color::Red,
            };
            Row::new(vec![
                Cell::from(item.label(false)),
                Cell::from(provider_meta(&account.account.provider).name),
                Cell::from(format_sample(account)),
                Cell::from(status_text(account.status)).style(Style::default().fg(status_fg)),
                Cell::from(format_meter_brief(item, &state.theme, now)),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(12),
            Constraint::Length(14),
            Constraint::Length(8),
            Constraint::Length(10),
            Constraint::Min(28),
        ],
    )
    .header(
        Row::new(["显示项", "数据源", "采样", "状态", "额度摘要"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(Block::default().borders(Borders::ALL).title("账号列表"))
    .row_highlight_style(Style::default().bg(Color::DarkGray));
    let mut table_state = TableState::default();
    if !items.is_empty() {
        table_state.select(Some(state.selected));
    }
    frame.render_stateful_widget(table, chunks[1], &mut table_state);

    let detail_text = items.get(state.selected).map_or_else(
        || "无选中账号".to_owned(),
        |item| {
            let s = item.snapshot;
            format!(
                "{} ({}) | id={} | source={} | status={} | problem={}",
                item.label(false),
                s.account.name,
                item.item.id,
                format_sample(s),
                status_text(s.status),
                s.problem.as_deref().unwrap_or("none")
            )
        },
    );
    let footer =
        Paragraph::new(detail_text).block(Block::default().borders(Borders::ALL).title("选中详情"));
    frame.render_widget(footer, chunks[2]);
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args == ["--version"] {
        println!("QuotaMochi TUI {}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    let once = args.iter().any(|a| a == "--once");
    let refresh = args.iter().any(|a| a == "--refresh");
    let mode = if args.iter().any(|arg| arg == "--demo") {
        DataMode::Mock
    } else {
        DataMode::Configured
    };
    for arg in &args {
        if !matches!(arg.as_str(), "--once" | "--refresh" | "--demo") {
            eprintln!("Unknown option: {arg}");
            return std::process::ExitCode::FAILURE;
        }
    }

    let mut state = match AppState::open(mode) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to open profile storage: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    if refresh {
        if let Err(err) = state.refresh() {
            eprintln!("Refresh failed: {err}");
            return std::process::ExitCode::FAILURE;
        }
    }
    if once {
        let accounts = state.visible_accounts();
        let descriptions = catalog(&accounts, &state.display);
        let rows = state.rows(&accounts, &descriptions);
        println!(
            "{}",
            format_once_report(&rows, &state.theme, state.mode, Utc::now())
        );
        return std::process::ExitCode::SUCCESS;
    }
    match run_interactive(&mut state) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("TUI error: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_report_renders_all_mock_accounts_with_honest_source_badge() {
        let now = Utc::now();
        let batch = Batch::demo_at(now);
        let theme = Theme::default();
        let mut display = DisplayConfig::default();
        let descriptions = catalog(&batch.accounts, &display);
        display.reconcile(&descriptions);
        let items: Vec<_> = resolve_display_items(&batch.accounts, &descriptions, &display)
            .into_iter()
            .filter(|item| item.selection.enabled)
            .collect();
        let report = format_once_report(&items, &theme, DataMode::Mock, now);
        assert!(report.contains("QuotaMochi TUI [Mock] (8 accounts"));
        assert!(report.contains("oc-1 | OpenCode Go | 正常 | Mock"));
        assert!(report.contains("ds-1 | DeepSeek API | 正常 | Mock | USD: $18.42"));
        let open_design = report.lines().find(|line| line.starts_with("od-1 |"));
        assert!(open_design.is_some_and(|row| row.contains("1m: 52%")));
    }
}
