use super::*;
use crate::{appearance::Background, model::AccountForm};
use quota_core::{
    dashboard::{
        self as api, AccountDraft, AccountEditor, Action, Connection, Preference, ThemeAsset,
    },
    display::{DisplayMetric, DisplayScope, Placement, WindowKey},
    format::{limit_text, percentage, provider_meta},
    Limit, ValueMode,
};
use serde_json::{json, Value};

pub(super) fn page_for_view(view: View) -> api::Page {
    match view {
        View::Widget | View::Dashboard => api::Page::Overview,
        View::Accounts => api::Page::Accounts,
        View::WidgetSettings => api::Page::Settings,
        View::Theme => api::Page::Theme,
    }
}

fn state(model: &Model, web_editing: bool) -> api::State {
    let now = Utc::now();
    let snapshots = model.visible_accounts();
    let config = model.active_display_config();
    let catalog = model.display_catalog(&snapshots);
    let look = &model.appearance;
    let prefs = &model.prefs;

    let items = resolve_display_items(&snapshots, &catalog, config)
        .into_iter()
        .map(|row| {
            let snapshot = row.snapshot;
            let windows = WindowKey::ALL
                .into_iter()
                .zip(row.windows)
                .filter_map(|(key, meter)| {
                    let meter = meter?;
                    let pct = percentage(&meter.limit);
                    let status = match pct {
                        None => api::QuotaStatus::Unknown,
                        Some(0.0) => api::QuotaStatus::Exhausted,
                        Some(n) if n <= f64::from(model.theme.low_threshold) => {
                            api::QuotaStatus::Urgent
                        }
                        Some(n) if n <= f64::from(look.quota_colors.watch_at) => {
                            api::QuotaStatus::Watch
                        }
                        Some(_) => api::QuotaStatus::Good,
                    };
                    let trend = model
                        .usage_trend(snapshot, meter, now)
                        .map(|trend| api::Trend {
                            points: trend
                                .points
                                .into_iter()
                                .map(|(time, used)| (time, 100.0 - used))
                                .collect(),
                            forecast: trend
                                .forecast
                                .map(|(time, used)| vec![(time, 100.0 - used)]),
                            exhaust_at: trend.exhaust_at,
                            recent_used: trend.recent_used,
                            recent_seconds: trend.recent_seconds,
                        });
                    Some(api::QuotaWindow {
                        key,
                        label: meter.label.clone(),
                        pct,
                        reset_at: match meter.reset {
                            Reset::At { at } => Some(at),
                            _ => None,
                        },
                        remaining_text: limit_text(&meter.limit, ValueMode::Absolute, false),
                        used_text: limit_text(&meter.limit, ValueMode::Absolute, true),
                        status,
                        trend,
                    })
                })
                .collect();
            let scalar = row.scalar.map(|meter| {
                let text = limit_text(&meter.limit, ValueMode::Absolute, false);
                let (value, unit) = match &meter.limit {
                    Limit::Balance { remaining, unit } => (remaining.clone(), Some(*unit)),
                    _ => (text.clone(), None),
                };
                api::Scalar {
                    label: meter.label.clone(),
                    value,
                    unit,
                    text,
                }
            });
            api::LedgerItem {
                id: row.item.id.clone(),
                account_id: snapshot.account.id.clone(),
                kind: match row.item.metric {
                    DisplayMetric::Group { .. } => api::ItemKind::Group,
                    DisplayMetric::Balance { .. } => api::ItemKind::Balance,
                    DisplayMetric::Other { .. } => api::ItemKind::Other,
                },
                enabled: row.selection.enabled,
                widget: row.selection.widget_enabled,
                label: row.label(false).to_owned(),
                short: row.label(true).to_owned(),
                color: look
                    .account_colors
                    .get(&snapshot.account.id)
                    .map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")),
                status: snapshot.status,
                observed_at: snapshot.observed_at,
                retry_at: snapshot.retry_at,
                windows,
                scalar,
            }
        })
        .collect();

    let accounts: Vec<_> = if model.is_demo() {
        snapshots
            .iter()
            .map(|snapshot| account_status(snapshot.account.clone(), true, false, Some(snapshot)))
            .collect()
    } else {
        model
            .configured_configs
            .iter()
            .map(|entry| {
                account_status(
                    entry.account.clone(),
                    entry.enabled,
                    true,
                    model.configured_snapshots.get(&entry.account.id),
                )
            })
            .collect()
    };
    let mut provider_ids = quota_adapters::local::BUILTIN_PROVIDERS.to_vec();
    provider_ids.push(quota_adapters::local::CLAUDE_CODE_PROVIDER);
    provider_ids.push("harness");
    for row in &accounts {
        if !provider_ids.contains(&row.account.provider.as_str()) {
            provider_ids.push(&row.account.provider);
        }
    }
    let providers = provider_ids
        .into_iter()
        .map(|id| {
            let meta = provider_meta(id);
            let method = match id {
                "opendesign" => api::ProviderMethod::Auth,
                "codex" | "antigravity" | quota_adapters::local::CLAUDE_CODE_PROVIDER => {
                    api::ProviderMethod::Local
                }
                "opencode-go" | "deepseek" | "command-code" => api::ProviderMethod::Key,
                _ => api::ProviderMethod::Custom,
            };
            api::Provider {
                id: id.into(),
                name: meta.name,
                code: meta.glyph,
                color: meta.color.into(),
                method,
                help: provider_help(id).is_some(),
            }
        })
        .collect();

    let form = &model.account_form;
    let account_operation = api::AccountOperation {
        pending: web_editing && (form.probe_id.is_some() || form.antigravity_pending.is_some()),
        approval_code: web_editing
            .then(|| {
                form.browser_login
                    .as_ref()
                    .and_then(|login| login.approval.as_ref())
                    .map(|(_, code)| code.clone())
            })
            .flatten(),
        notice: model.account_notice.as_ref().map(|notice| api::Notice {
            kind: match notice.kind {
                NoticeKind::Info => api::NoticeKind::Info,
                NoticeKind::Success => api::NoticeKind::Success,
                NoticeKind::Error => api::NoticeKind::Error,
            },
            text: notice.text.clone(),
        }),
    };

    let credit_pools = model.active_credit_pools().to_vec();
    let openai_pool = credit_pools
        .iter()
        .find(|pool| pool.pool_id == quota_core::credits::OPENAI_CREDITS_POOL_ID);
    let openai_grant = if model.is_demo() {
        None
    } else {
        openai_pool
            .and_then(|pool| quota_core::credits::to_legacy_openai_grant(&pool.evaluated))
            .or(model.openai_grant)
    };
    let openai_sync = openai_pool.map_or_else(
        || api::OpenaiSync {
            enabled: false,
            pending: false,
            widget: true,
            error: None,
        },
        |pool| api::OpenaiSync {
            enabled: !model.is_demo() && pool.enabled,
            pending: !model.is_demo() && pool.pending,
            widget: pool.widget,
            error: if model.is_demo() {
                None
            } else {
                pool.error.clone()
            },
        },
    );

    api::State {
        openai_grant,
        openai_sync,
        credit_pools,
        api_version: api::API_VERSION,
        now,
        synthetic: model.is_demo(),
        display_revision: config.revision,
        items,
        accounts,
        providers,
        account_operation,
        theme: model.theme.clone(),
        appearance: api::Appearance {
            sample_interval_seconds: look.sample_interval_seconds,
            show_monthly: look.show_monthly,
            dashboard_footer: look.dashboard_footer,
            background_opacity: look.background.as_ref().map(|setting| setting.opacity),
            background_revision: model.background_revision,
            overview_sections: look.dashboard.clone(),
            recent_usage: look.recent_usage,
            burn_effect: look.burn_effect,
            effects: api::Effects {
                intensity: look.effects.intensity,
                sensitivity: look.effects.sensitivity,
                particles: look.effects.particles,
                trail_millis: look.effects.trail_millis,
                spread: look.effects.spread,
                gravity: look.effects.gravity,
                style: look.effects.style,
                colors: look.effects.colors,
            },
            quota_colors: api::QuotaColors {
                watch_at: look.quota_colors.watch_at,
                healthy: look.quota_colors.healthy,
                watch: look.quota_colors.watch,
                urgent: look.quota_colors.urgent,
            },
            widget: api::Widget {
                width: look.widget.width,
                height: look.widget.height,
                scale: look.widget.scale,
                opacity: look.widget.opacity,
                show_reset: look.widget.show_reset,
                show_balances: look.widget.show_balances,
                show_monthly: look.widget.show_monthly,
                compact_ball: look.widget.compact_ball,
            },
        },
        prefs: api::Preferences {
            language: prefs.language,
            pinned: prefs.pinned,
            snap_enabled: prefs.snap_enabled,
            edge_auto_hide: !prefs.keep_expanded_at_edge,
            widget_input_mode: prefs.widget_input_mode,
            widget_key_wake: prefs.widget_key_wake,
            widget_guide_dismissed: prefs.widget_guide_dismissed,
            theme_rotation: prefs.theme_rotation.clone(),
        },
        updates: api::Updates {
            version: updates::VERSION.into(),
            check_on_startup: model.updates.settings.check_on_startup,
            status: match &model.updates.status {
                updates::Status::Idle => api::UpdateStatus::Idle,
                updates::Status::Checking => api::UpdateStatus::Checking,
                updates::Status::Checked(release) if release.update_available => {
                    api::UpdateStatus::Available(release.tag.clone())
                }
                updates::Status::Checked(_) => api::UpdateStatus::Current,
                updates::Status::Downloading {
                    release,
                    downloaded,
                    total,
                } => api::UpdateStatus::Downloading(api::UpdateDownload {
                    tag: release.tag.clone(),
                    downloaded: *downloaded,
                    total: *total,
                }),
                updates::Status::Verifying(release) => {
                    api::UpdateStatus::Verifying(release.tag.clone())
                }
                updates::Status::Ready { release, .. } => {
                    api::UpdateStatus::Ready(release.tag.clone())
                }
                updates::Status::Installing(release) => {
                    api::UpdateStatus::Installing(release.tag.clone())
                }
                updates::Status::Error { error, .. } => {
                    api::UpdateStatus::Error(error.message(prefs.language).into())
                }
            },
        },
    }
}

fn browser_background(image: &egui::ColorImage) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let width = image.size[0];
    let height = image.size[1];
    let factor = (960.0 / width.max(height) as f64).min(1.0);
    let out_width = (width as f64 * factor).round().max(1.0) as usize;
    let out_height = (height as f64 * factor).round().max(1.0) as usize;
    let mut rgba = Vec::with_capacity(out_width * out_height * 4);
    for y in 0..out_height {
        for x in 0..out_width {
            let index = (y * height / out_height) * width + x * width / out_width;
            rgba.extend(image.pixels[index].to_srgba_unmultiplied());
        }
    }

    // Re-encode the validated image rather than forwarding its original metadata or path.
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, out_width as u32, out_height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let error = |_| {
        i18n::text(
            "无法生成背景预览。",
            "Could not prepare the background image.",
        )
        .to_owned()
    };
    {
        let mut writer = encoder.write_header().map_err(error)?;
        writer.write_image_data(&rgba).map_err(error)?;
        writer.finish().map_err(error)?;
    }
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

fn account_status(
    account: quota_core::Account,
    enabled: bool,
    editable: bool,
    snapshot: Option<&QuotaSnapshot>,
) -> api::AccountStatus {
    api::AccountStatus {
        account,
        enabled,
        editable,
        status: snapshot.map(|snapshot| snapshot.status),
        observed_at: snapshot.and_then(|snapshot| snapshot.observed_at),
        retry_at: snapshot.and_then(|snapshot| snapshot.retry_at),
    }
}

fn release_page_url(status: &updates::Status) -> String {
    status
        .available_release()
        .map(|release| release.url.clone())
        .unwrap_or_else(|| format!("https://github.com/{}/releases", updates::release_repository()))
}

fn provider_help(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "opencode-go" => "https://opencode.ai/console",
        "openai-credits" => "https://platform.openai.com/settings/organization/billing/credit-grants",
        "workbuddy" | "workbuddy-ai" => "https://www.workbuddy.ai/profile/plans-usage",
        "workbuddy-cn" => "https://www.workbuddy.cn/profile/plans-usage",
        "trae" | "trae-ai" | "trae-ai-credits" => "https://www.trae.ai/account-setting#usage",
        "trae-cn" | "trae-cn-credits" => "https://www.trae.cn/dashboard",
        "codex" => "https://developers.openai.com/codex/auth",
        "opendesign" => "https://open-design.ai/cloud/dashboard",
        "deepseek" => "https://platform.deepseek.com/api_keys",
        "command-code" => "https://commandcode.ai/studio/",
        "antigravity" => "https://antigravity.google/docs/getting-started?tab=cli",
        quota_adapters::local::CLAUDE_CODE_PROVIDER => {
            "https://docs.anthropic.com/en/docs/claude-code/statusline"
        }
        _ => return None,
    })
}

fn editor(form: &AccountForm, has_saved_credential: bool) -> AccountEditor {
    AccountEditor {
        editing_id: form.editing_id.clone(),
        id: form.id.clone(),
        alias: form.alias.clone(),
        name: form.name.clone(),
        short_name: form.short_name.clone(),
        short_name_default: form.short_name_default.clone(),
        group_short_names: form.group_short_names.clone(),
        provider: form.provider.clone(),
        custom_provider: form.custom_provider.clone(),
        enabled: form.enabled,
        poll_seconds: form.poll_seconds.clone(),
        ttl_seconds: form.ttl_seconds.clone(),
        base_url: form.base_url.clone(),
        cli_path: form.cli_path.clone(),
        credential: form.cred_kind,
        env_var: form.cred_env_var.clone(),
        profile_path: form.cred_profile_path.clone(),
        has_saved_credential,
        harness: form.harness_kind,
        executable: form.harness_executable.clone(),
        args: form.harness_args.clone(),
        url: form.harness_url.clone(),
        auth_env: form.harness_auth_env.clone(),
        file: form.harness_file.clone(),
    }
}

fn is_known_editor(provider: &str) -> bool {
    provider == "harness"
        || provider == quota_adapters::local::CLAUDE_CODE_PROVIDER
        || quota_adapters::local::BUILTIN_PROVIDERS.contains(&provider)
}

fn response(value: impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|_| "Invalid main-window response".into())
}

impl App {
    pub(super) fn end_web_account_editor(&mut self) {
        if self.web_account_editor {
            self.model.account_form = AccountForm::default();
            self.model.account_notice = None;
            self.web_account_editor = false;
        }
    }

    fn editor_from_id(&self, id: &str) -> Result<&AccountConfig, String> {
        self.model
            .configured_configs
            .iter()
            .find(|config| config.account.id == id)
            .ok_or_else(|| i18n::text("未找到此账号。", "Account not found.").into())
    }

    fn load_web_editor(
        &self,
        account_id: Option<&str>,
        provider: Option<&str>,
    ) -> Result<AccountEditor, String> {
        if let Some(id) = account_id {
            let config = self.editor_from_id(id)?;
            let mut form = AccountForm::from_config(config);
            self.model.populate_editor_short_names(&mut form, Some(id));
            return Ok(editor(
                &form,
                matches!(config.credential, CredentialRef::WindowsCredential { .. }),
            ));
        }
        let provider = provider
            .filter(|p| is_known_editor(p))
            .ok_or_else(|| "Unknown provider".to_owned())?;
        let mut form = AccountForm::for_add(provider, &self.model.configured_configs);
        if let Some(name) = quota_adapters::local::default_key_env(provider) {
            form.cred_env_var = name.into();
        }
        self.model.populate_editor_short_names(&mut form, None);
        Ok(editor(&form, false))
    }

    fn set_web_editor(&mut self, draft: AccountDraft) -> Result<(), String> {
        if self.model.account_form.probe_id.is_some()
            || self.model.account_form.antigravity_pending.is_some()
        {
            return Err(i18n::text(
                "请先完成或取消当前连接。",
                "Finish or cancel the active connection first.",
            )
            .into());
        }
        if draft.agent_source.len() > crate::agent_source::MAX_BYTES || draft.secret.len() > 8192 {
            return Err(i18n::text(
                "密钥或来源配置超出长度限制。",
                "The key or source configuration exceeds the length limit.",
            )
            .into());
        }
        let fields = draft.fields;
        let mut form = if let Some(id) = &fields.editing_id {
            let config = self.editor_from_id(id)?;
            let form = AccountForm::from_config(config);
            if form.provider != fields.provider {
                return Err("The provider of an existing account cannot change".into());
            }
            form
        } else {
            if !is_known_editor(&fields.provider) {
                return Err("Unknown provider".into());
            }
            AccountForm::for_add(&fields.provider, &self.model.configured_configs)
        };
        if form.editing_id.is_none() {
            form.id = fields.id;
            form.custom_provider = fields.custom_provider;
        }
        form.open = true;
        form.alias = fields.alias;
        form.name = fields.name;
        if !fields.group_short_names.is_empty() {
            for group in &fields.group_short_names {
                crate::model::validate_short_name(&group.short_name)?;
                if let Some(editing_id) = form.editing_id.as_deref() {
                    if !group.id.is_valid() || group.id.account_id() != editing_id {
                        return Err(i18n::text(
                            "短名对应的分组无效。",
                            "Invalid group identifier for short name.",
                        )
                        .into());
                    }
                }
            }
        } else {
            crate::model::validate_short_name(&fields.short_name)?;
        }
        form.short_name = fields.short_name;
        form.short_name_default = fields.short_name_default;
        form.group_short_names = fields.group_short_names;
        form.enabled = fields.enabled;
        form.poll_seconds = fields.poll_seconds;
        form.ttl_seconds = fields.ttl_seconds;
        form.base_url = fields.base_url;
        form.cli_path = fields.cli_path;
        form.cred_kind = fields.credential;
        form.cred_env_var = fields.env_var;
        form.cred_profile_path = fields.profile_path;
        form.cred_secret_input = draft.secret;
        form.harness_kind = fields.harness;
        form.harness_executable = fields.executable;
        form.harness_args = fields.args;
        form.harness_url = fields.url;
        form.harness_auth_env = fields.auth_env;
        form.harness_file = fields.file;
        form.agent_source = draft.agent_source;
        form.manual_source = form.agent_source.trim().is_empty();
        self.model.account_notice = None;
        self.model.account_form = form;
        self.web_account_editor = true;
        Ok(())
    }

    fn account_result(&self) -> Result<(), String> {
        match &self.model.account_notice {
            Some(notice) if notice.kind == NoticeKind::Error => Err(notice.text.clone()),
            _ => Ok(()),
        }
    }

    fn web_preferences(&mut self, preference: Preference) -> Result<(), String> {
        let mut prefs = self.model.prefs.clone();
        let mut look = self.model.appearance.clone();
        match preference {
            Preference::SampleIntervalSeconds(value) => look.sample_interval_seconds = value,
            Preference::ShowMonthly(value) => look.show_monthly = value,
            Preference::WidgetShowMonthly(value) => look.widget.show_monthly = value,
            Preference::WidgetShowReset(value) => look.widget.show_reset = value,
            Preference::WidgetShowBalances(value) => look.widget.show_balances = value,
            Preference::WidgetOpacity(value) => look.widget.opacity = value,
            Preference::WidgetLayout(layout) => {
                use api::WidgetLayout::*;
                let w = &mut look.widget;
                w.compact_ball = layout == Ball;
                if !w.compact_ball {
                    w.show_monthly = layout == Monthly;
                    w.width = if layout == Narrow { 252 } else { 344 };
                    // Store the two-column width. The host adds 84px for a real month column.
                    let snapshots = self.model.visible_accounts();
                    let catalog = self.model.display_catalog(&snapshots);
                    let rows = resolve_display_items(&snapshots, &catalog, self.model.active_display_config())
                        .into_iter().filter(|row| row.visible_in_widget()).count().min(14) as u32;
                    w.height = if layout == Narrow { 28 + rows * 22 } else { 40 + rows * 46 };
                    w.height = w.height.clamp(88, crate::appearance::WIDGET_MAX.1);
                }
            }
            Preference::WidgetScale(value) => look.widget.scale = value,
            Preference::RecentUsage(value) => look.recent_usage = value,
            Preference::BurnEffect(value) => look.burn_effect = value,
            Preference::EffectIntensity(value) => look.effects.intensity = value,
            Preference::EffectSensitivity(value) => look.effects.sensitivity = value,
            Preference::EffectParticles(value) => look.effects.particles = value,
            Preference::EffectTrailMillis(value) => look.effects.trail_millis = value,
            Preference::EffectSpread(value) => look.effects.spread = value,
            Preference::EffectGravity(value) => look.effects.gravity = value,
            Preference::EffectStyle(value) => look.effects.style = value,
            Preference::EffectColors(value) => look.effects.colors = value,
            Preference::WatchAt(value) => look.quota_colors.watch_at = value,
            Preference::HealthyColor(value) => look.quota_colors.healthy = value,
            Preference::WatchColor(value) => look.quota_colors.watch = value,
            Preference::UrgentColor(value) => look.quota_colors.urgent = value,
            Preference::DashboardFooter(value) => look.dashboard_footer = value,
            Preference::BackgroundOpacity(value) => {
                let background = look
                    .background
                    .as_mut()
                    .ok_or_else(|| "No background configured".to_owned())?;
                background.opacity = value;
            }
            Preference::Language(lang) => return self.set_language(lang),
            Preference::Pinned(value) => prefs.pinned = value,
            Preference::SnapEnabled(value) => prefs.snap_enabled = value,
            Preference::EdgeAutoHide(value) => prefs.keep_expanded_at_edge = !value,
            Preference::WidgetInputMode(value) => {
                return self.set_widget_input(value, prefs.widget_key_wake)
            }
            Preference::WidgetKeyWake(value) => {
                return self.set_widget_input(prefs.widget_input_mode, value)
            }
            Preference::CheckUpdatesOnStartup(value) => {
                let settings = updates::Settings {
                    check_on_startup: value,
                };
                settings
                    .save(&self.profile_dir)
                    .map_err(|err| err.message(self.model.prefs.language).to_owned())?;
                self.model.updates.settings = settings;
                return Ok(());
            }
            Preference::ReduceMotion(value) => {
                prefs.theme_rotation.reduce_motion = value;
                return self.set_theme_rotation(prefs.theme_rotation);
            }
            Preference::RotateEnabled(value) => {
                prefs.theme_rotation.enabled = value;
                return self.set_theme_rotation(prefs.theme_rotation);
            }
            Preference::RotateDays(value) => {
                if !ThemeRotation::INTERVALS.contains(&value) {
                    return Err("Unsupported rotation interval".into());
                }
                prefs.theme_rotation.days = value;
                return self.set_theme_rotation(prefs.theme_rotation);
            }
            Preference::RotatePresets(mut value) => {
                value.sort_unstable();
                value.dedup();
                prefs.theme_rotation.included = value;
                return self.set_theme_rotation(prefs.theme_rotation);
            }
        }
        if look != self.model.appearance {
            self.apply_appearance(look, false)?;
        }
        if prefs != self.model.prefs {
            let pinned_changed = prefs.pinned != self.model.prefs.pinned;
            self.commit_theme(self.model.theme.clone(), prefs, false)?;
            if pinned_changed {
                if let Some(active) = &self.active {
                    active.renderer.set_pin(self.model.pinned);
                }
            }
        }
        Ok(())
    }

    fn patch_web_theme(&mut self, patch: api::ThemePatch) -> Result<(), String> {
        let mut theme = self.model.theme.clone();
        if let Some(value) = patch.accent {
            theme.accent = value;
        }
        if let Some(value) = patch.background {
            theme.background = value;
        }
        if let Some(value) = patch.surface {
            theme.surface = value;
        }
        if let Some(value) = patch.density {
            theme.density = value;
        }
        if let Some(value) = patch.value_mode {
            theme.value_mode = value;
        }
        if let Some(value) = patch.show_countdown {
            theme.show_countdown = value;
        }
        if let Some(value) = patch.low_threshold {
            theme.low_threshold = value;
        }
        let mut prefs = self.model.prefs.clone();
        let colors = StudioColors::from(&theme);
        if colors != StudioColors::from(&self.model.theme) {
            let rotation = &mut prefs.theme_rotation;
            let preset = rotation.active.unwrap_or(StudioPreset::Personal);
            rotation.colors.insert(preset, colors);
            rotation.active = Some(preset);
            rotation.restart(Utc::now());
        }
        self.commit_theme(theme, prefs, false)
    }

    pub(super) fn web_owner(&self) -> Option<*mut std::ffi::c_void> {
        self.web
            .as_ref()
            .and_then(|web| web.owner)
            .map(|owner| owner as usize as _)
    }

    fn web_theme_file(&mut self, asset: ThemeAsset, export: bool) -> Result<(), String> {
        let owner = self.web_owner();
        match (asset, export) {
            (ThemeAsset::Theme, true) => {
                if let Some(path) = dialog::save_json_file(owner, "quota-theme.json") {
                    self.export_theme_path(&path)?;
                }
            }
            (ThemeAsset::Effects, true) => {
                if let Some(path) = dialog::save_json_file(owner, "quota-effect.json") {
                    self.model.appearance.effects.write(&path)?;
                }
            }
            (ThemeAsset::Theme | ThemeAsset::Effects | ThemeAsset::Layout, false) => {
                if let Some(path) = dialog::open_json_file(owner) {
                    match asset {
                        ThemeAsset::Theme => self.import_theme_path(&path)?,
                        ThemeAsset::Effects => self.import_effects(&path)?,
                        ThemeAsset::Layout => self.import_layout_path(&path)?,
                        ThemeAsset::Background => unreachable!(),
                    }
                }
            }
            (ThemeAsset::Background, false) => {
                if let Some(png) = dialog::open_png_file(owner) {
                    let mut layout = self.model.appearance.clone();
                    let opacity = layout.background.as_ref().map_or(18, |bg| bg.opacity);
                    layout.background = Some(Background { png, opacity });
                    self.apply_appearance(layout, true)?;
                }
            }
            _ => return Err("Unsupported file operation".into()),
        }
        Ok(())
    }

    pub(super) fn handle_web_action(
        &mut self,
        event_loop: &ActiveEventLoop,
        action: Action,
    ) -> Result<Value, String> {
        match action {
            Action::Background => {
                let image = self
                    .model
                    .background
                    .as_ref()
                    .map(browser_background)
                    .transpose()?;
                return response(image);
            }
            Action::ClearBackground => {
                let mut look = self.model.appearance.clone();
                look.background = None;
                self.apply_appearance(look, true)?;
            }
            Action::State => {
                self.web_state_requests = self.web_state_requests.saturating_add(1);
                if self.model.usage_history.is_none() && !self.model.is_demo() {
                    self.load_usage_history();
                }
                self.refresh_credit_pools();
                let mut snapshot = state(&self.model, self.web_account_editor);
                snapshot.account_operation.pending |= self.antigravity_probe.is_some();
                return response(snapshot);
            }
            Action::Refresh {
                account_id: Some(id),
            } => {
                if !self
                    .model
                    .visible_accounts()
                    .iter()
                    .any(|snapshot| snapshot.account.id == id)
                {
                    return Err("Unknown account".into());
                }
                self.refresh_widget(Some(id));
            }
            Action::Refresh { account_id: None } => self.refresh_all(),
            Action::ShowWidget {
                ball,
                dismiss_guide,
            } => {
                if dismiss_guide && !self.model.prefs.widget_guide_dismissed {
                    let mut prefs = self.model.prefs.clone();
                    prefs.widget_guide_dismissed = true;
                    self.storage.save_window_prefs(&prefs)?;
                    self.model.prefs = prefs;
                }
                if let Some(ball) = ball {
                    self.set_widget_ball(ball)?;
                }
                self.show_widget(event_loop)?;
            }
            Action::SetDisplay {
                id,
                scope,
                enabled,
                revision,
            } => {
                let scope = match scope {
                    api::Scope::Global => DisplayScope::Global,
                    api::Scope::Widget => DisplayScope::Widget,
                };
                self.edit_display(
                    revision,
                    &DisplayEdit::SetEnabled {
                        item: id,
                        scope,
                        enabled,
                    },
                );
                if let Some(error) = &self.model.display_notice {
                    return Err(error.clone());
                }
            }
            Action::MoveDisplay {
                id,
                anchor,
                before,
                revision,
            } => {
                let placement = if before {
                    Placement::Before
                } else {
                    Placement::After
                };
                self.edit_display(
                    revision,
                    &DisplayEdit::Move {
                        item: id,
                        anchor,
                        placement,
                    },
                );
                if let Some(error) = &self.model.display_notice {
                    return Err(error.clone());
                }
            }
            Action::MoveAccount {
                account_id,
                anchor_account_id,
                before,
                revision,
            } => {
                let placement = if before {
                    Placement::Before
                } else {
                    Placement::After
                };
                self.edit_display(
                    revision,
                    &DisplayEdit::MoveAccount {
                        account_id,
                        anchor_account_id,
                        placement,
                    },
                );
                if let Some(error) = &self.model.display_notice {
                    return Err(error.clone());
                }
            }
            Action::SetPreference { preference } => self.web_preferences(preference)?,
            Action::ApplyTheme { preset } => self.apply_theme_preset(preset)?,
            Action::SetTheme { patch } => self.patch_web_theme(patch)?,
            Action::SetAccountColor { account_id, color } => {
                if !self
                    .model
                    .visible_accounts()
                    .iter()
                    .any(|snapshot| snapshot.account.id == account_id)
                {
                    return Err("Unknown account".into());
                }
                let mut look = self.model.appearance.clone();
                if let Some(color) = color {
                    look.account_colors.insert(account_id, color);
                } else {
                    look.account_colors.remove(&account_id);
                }
                self.apply_appearance(look, false)?;
            }
            Action::RotateTheme => self.rotate_theme()?,
            Action::AccountEditor {
                account_id,
                provider,
            } => {
                return response(self.load_web_editor(account_id.as_deref(), provider.as_deref())?);
            }
            Action::SaveAccount { draft } => {
                self.set_web_editor(*draft)?;
                if self.should_probe_antigravity_form() {
                    self.start_antigravity_probe(true)?;
                } else {
                    self.save_account_form();
                }
                self.model.account_form.cred_secret_input.clear();
                self.account_result()?;
            }
            Action::BrowseAccount { mut draft, field } => {
                let saved = draft.fields.has_saved_credential;
                draft.secret.clear();
                self.set_web_editor(*draft)?;
                let field = match field {
                    api::AccountFile::CodexLogin => ui::AccountFile::CodexLogin,
                    api::AccountFile::ProviderCli => ui::AccountFile::ProviderCli,
                    api::AccountFile::HarnessJson => ui::AccountFile::HarnessJson,
                    api::AccountFile::HarnessCli => ui::AccountFile::HarnessCli,
                    api::AccountFile::AgentSource => ui::AccountFile::AgentSource,
                };
                let selects_source = matches!(field, ui::AccountFile::AgentSource);
                let changed = self.browse_account_file_at(field, self.web_owner());
                self.account_result()?;
                let form = &self.model.account_form;
                return Ok(json!({
                    "fields": editor(form, saved),
                    "agentSource": if changed && selects_source { Some(&form.agent_source) } else { None },
                }));
            }
            Action::StartConnection { mut draft, method } => {
                draft.secret.clear();
                self.set_web_editor(*draft)?;
                let provider = self.model.account_form.provider.as_str();
                match method {
                    Connection::Codex if provider == "codex" => self.open_codex_login()?,
                    Connection::Antigravity if provider == antigravity::PROVIDER => {
                        self.open_antigravity_login(self.model.account_form.tool_path())?;
                    }
                    Connection::OpenDesign if provider == "opendesign" => {
                        self.start_opendesign_login()
                    }
                    _ => return Err("Unsupported connection method".into()),
                }
                self.account_result()?;
            }
            Action::OpenApproval if self.web_account_editor => {
                self.model.account_notice = None;
                self.open_opendesign_approval();
                self.account_result()?;
            }
            Action::OpenApproval => return Err("No pending approval".into()),
            Action::CancelAccount => self.end_web_account_editor(),
            Action::ConnectLocal => {
                let count = self.connect_local_accounts()?;
                return Ok(json!({ "connected": count, "checkingAntigravity": self.antigravity_probe.is_some() }))
            }
            Action::SetAccountEnabled {
                account_id,
                enabled,
            } => self.change_account_enabled(&account_id, enabled)?,
            Action::RemoveAccount { account_id } => {
                self.editor_from_id(&account_id)?;
                self.delete_account(&account_id);
                self.account_result()?;
            }
            Action::SyncOpenaiGrant { interactive } => {
                self.start_pool_sync(quota_core::credits::OPENAI_CREDITS_POOL_ID, interactive)?;
            }
            Action::ConfigureOpenaiGrant { enabled, widget } => {
                self.configure_pool(quota_core::credits::OPENAI_CREDITS_POOL_ID, enabled, widget)?;
            }
            Action::SaveOpenaiGrant {
                total_cents,
                remaining_cents,
            } => {
                self.save_legacy_openai_grant(total_cents, remaining_cents)?;
            }
            Action::SyncCreditPool {
                pool_id,
                interactive,
            } => self.start_pool_sync(&pool_id, interactive)?,
            Action::CancelCreditPoolSync { pool_id } => self.cancel_pool_sync(&pool_id)?,
            Action::ConfigureCreditPool {
                pool_id,
                enabled,
                widget,
            } => self.configure_pool(&pool_id, enabled, widget)?,
            Action::SaveManualCreditPool {
                pool_id,
                total_minor,
                remaining_minor,
                lots,
                clear,
            } => self.save_manual_pool(&pool_id, total_minor, remaining_minor, lots, clear)?,
            Action::DisconnectCreditPool {
                pool_id,
                clear_record,
            } => self.disconnect_pool(&pool_id, clear_record)?,
            Action::OpenProviderHelp { provider } => {
                let url =
                    provider_help(&provider).ok_or_else(|| "No provider help page".to_owned())?;
                self.open_dashboard_link(url)?;
            }
            Action::SetDemo { enabled } => self.set_demo(enabled),
            Action::CheckRelease => self.check_release(),
            Action::DownloadUpdate => self.download_update(event_loop)?,
            Action::CancelUpdate => self.cancel_update(),
            Action::InstallUpdate => self.install_update(event_loop)?,
            Action::OpenProject => self.open_dashboard_link(&format!(
                "https://github.com/{}",
                updates::release_repository()
            ))?,
            Action::OpenDataDir => self.open_data_dir()?,
            Action::OpenRelease => {
                let url = release_page_url(&self.model.updates.status);
                self.open_dashboard_link(&url)?;
            }
            Action::ThemeFile { asset, export } => self.web_theme_file(asset, export)?,
        }
        self.redraw();
        Ok(Value::Null)
    }

    fn open_data_dir(&self) -> Result<(), String> {
        dialog::open_directory(self.web_owner(), &self.profile_dir)
            .then_some(())
            .ok_or_else(|| {
                i18n::text(
                    "无法打开本机配置目录。",
                    "Could not open the local profile folder.",
                )
                .into()
            })
    }

    fn open_dashboard_link(&self, url: &str) -> Result<(), String> {
        dialog::open_https_page(self.web_owner(), url)
            .then_some(())
            .ok_or_else(|| {
                i18n::text(
                    "无法打开默认浏览器。",
                    "Could not open the default browser.",
                )
                .into()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quota_adapters::local::local_account;

    #[test]
    fn browser_background_reencodes_a_bounded_image() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};

        let image = egui::ColorImage::new([1000, 10], egui::Color32::LIGHT_BLUE);
        let uri = browser_background(&image).unwrap();
        let bytes = STANDARD
            .decode(uri.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        let reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().width, 960);
        assert_eq!(reader.info().height, 10);
    }

    #[test]
    fn ledger_projection_keeps_credit_windows_and_balances_distinct() {
        let mut model = Model::for_test();
        let first = &mut model.mock_batch.accounts[0];
        first.account.id = "projection-fixture".into();
        first.account.provider = "opendesign".into();
        let mut week = first.meters[0].clone();
        week.id = "1w".into();
        week.label = "Weekly".into();
        week.kind = quota_core::MeterKind::Periodic;
        week.limit = Limit::Amount {
            unit: quota_core::Unit::Credit,
            remaining: "80".into(),
            used: "20".into(),
            total: "100".into(),
        };
        let mut balance = week.clone();
        balance.id = "balance".into();
        balance.kind = quota_core::MeterKind::Balance;
        balance.limit = Limit::Balance {
            unit: quota_core::Unit::Credit,
            remaining: "0".into(),
        };
        first.meters = vec![week, balance];
        model
            .demo_display
            .reconcile(&model.display_catalog(&model.mock_batch.accounts));
        let projected = state(&model, false);
        let rows: Vec<_> = projected
            .items
            .iter()
            .filter(|row| row.account_id == "projection-fixture")
            .collect();
        assert!(rows.iter().any(|row| {
            row.scalar.is_none()
                && row.windows.len() == 1
                && row.windows[0].key == WindowKey::Week
                && row.windows[0].pct == Some(80.0)
        }));
        assert!(rows.iter().any(|row| {
            row.windows.is_empty()
                && row
                    .scalar
                    .as_ref()
                    .is_some_and(|scalar| scalar.value == "0")
        }));
    }

    #[test]
    fn view_state_does_not_serialize_credential_refs_or_adapter_details() {
        let mut model = Model::for_test();
        model.demo_open = false;
        let config = local_account(
            "deepseek",
            "projection-fixture",
            "Example",
            60,
            CredentialRef::WindowsCredential {
                target: "private-fixture-target".into(),
            },
        );
        model.configured_configs = vec![config.clone()];
        let mut snapshot = model.mock_batch.accounts[0].clone();
        snapshot.account = config.account;
        snapshot.problem = Some("private-adapter-diagnostic".into());
        model
            .configured_snapshots
            .insert(snapshot.account.id.clone(), snapshot);
        model.account_form.cred_secret_input = "private-form-value".into();

        let value = serde_json::to_string(&state(&model, false)).unwrap();
        assert!(value.contains("projection-fixture"));
        assert!(!value.contains("private-"));
        assert!(!value.contains("openaiKeyPresent"));
    }

    #[test]
    fn state_projects_credit_pools_and_provider_help_urls() {
        let model = Model::for_test();
        let projected = state(&model, false);
        assert_eq!(projected.credit_pools.len(), 3);
        assert!(projected.openai_grant.is_none());
        assert!(!projected.openai_sync.enabled);
        assert_eq!(
            provider_help("openai-credits"),
            Some("https://platform.openai.com/settings/organization/billing/credit-grants")
        );
        assert_eq!(
            provider_help("workbuddy"),
            Some("https://www.workbuddy.ai/profile/plans-usage")
        );
        assert_eq!(
            provider_help("workbuddy-ai"),
            Some("https://www.workbuddy.ai/profile/plans-usage")
        );
        assert_eq!(
            provider_help("workbuddy-cn"),
            Some("https://www.workbuddy.cn/profile/plans-usage")
        );
        assert_eq!(
            provider_help("trae"),
            Some("https://www.trae.ai/account-setting#usage")
        );
        assert_eq!(
            provider_help("trae-ai"),
            Some("https://www.trae.ai/account-setting#usage")
        );
        assert_eq!(
            provider_help("trae-ai-credits"),
            Some("https://www.trae.ai/account-setting#usage")
        );
        assert_eq!(
            provider_help("trae-cn"),
            Some("https://www.trae.cn/dashboard")
        );
        assert_eq!(
            provider_help("trae-cn-credits"),
            Some("https://www.trae.cn/dashboard")
        );
    }

    #[test]
    fn state_projects_all_updater_status_variants_cleanly() {
        let mut model = Model::for_test();
        let release = quota_adapters::releases::Release {
            tag: "v1.4.1".into(),
            url: "https://github.com/example/QuotaMochi/releases/tag/v1.4.1".into(),
            update_available: true,
        };

        model.updates.status = updates::Status::Downloading {
            release: release.clone(),
            downloaded: 1_048_576,
            total: Some(3_670_016),
        };
        let v = serde_json::to_value(state(&model, false).updates.status).unwrap();
        assert_eq!(
            v,
            json!({"kind": "downloading", "value": {"tag": "v1.4.1", "downloaded": 1_048_576, "total": 3_670_016}})
        );

        model.updates.status = updates::Status::Verifying(release.clone());
        assert_eq!(
            serde_json::to_value(state(&model, false).updates.status).unwrap(),
            json!({"kind": "verifying", "value": "v1.4.1"})
        );

        model.updates.status = updates::Status::Ready {
            release: release.clone(),
            installer: PathBuf::from(r"C:\Temp\setup.exe"),
        };
        assert_eq!(
            serde_json::to_value(state(&model, false).updates.status).unwrap(),
            json!({"kind": "ready", "value": "v1.4.1"})
        );

        model.updates.status = updates::Status::Installing(release.clone());
        assert_eq!(
            serde_json::to_value(state(&model, false).updates.status).unwrap(),
            json!({"kind": "installing", "value": "v1.4.1"})
        );

        model.updates.status = updates::Status::Error {
            release: Some(release.clone()),
            error: updates::UpdateError::Check(quota_adapters::releases::CheckError::Network),
        };
        let err_val = serde_json::to_value(state(&model, false).updates.status).unwrap();
        assert_eq!(err_val["kind"], "error");
        assert!(!err_val["value"].as_str().unwrap().is_empty());
        assert_eq!(release_page_url(&model.updates.status), release.url);

        // OpenRelease falls back to the repository Releases page when release is None.
        let offline_err = updates::Status::Error {
            release: None,
            error: updates::UpdateError::Check(quota_adapters::releases::CheckError::Network),
        };
        assert_eq!(
            release_page_url(&offline_err),
            format!(
                "https://github.com/{}/releases",
                updates::release_repository()
            )
        );

        // Dynamic 10-language switch translates CheckError, DownloadError, and UpdateError cleanly.
        use quota_adapters::releases::{CheckError, DownloadError};
        for lang in Language::ALL {
            model.prefs.language = lang;
            model.updates.status = updates::Status::Error {
                release: None,
                error: updates::UpdateError::Download(DownloadError::ChecksumMismatch),
            };
            let projected = serde_json::to_value(state(&model, false).updates.status).unwrap();
            assert_eq!(
                projected,
                json!({"kind": "error", "value": DownloadError::ChecksumMismatch.message_lang(lang)})
            );

            model.updates.status = updates::Status::Error {
                release: None,
                error: updates::UpdateError::Check(CheckError::RateLimited),
            };
            let projected_check = serde_json::to_value(state(&model, false).updates.status).unwrap();
            assert_eq!(
                projected_check,
                json!({"kind": "error", "value": CheckError::RateLimited.message_lang(lang)})
            );
        }
        let mut idle_updates = updates::Updates::default();
        assert_eq!(
            idle_updates.begin_download().unwrap_err(),
            updates::UpdateError::NoAvailableUpdate
        );
        idle_updates.status = updates::Status::Checking;
        assert_eq!(
            idle_updates.begin_download().unwrap_err(),
            updates::UpdateError::Busy
        );
    }

    #[test]
    fn state_providers_include_colors_and_claude_code_editor_defaults() {
        let model = Model::for_test();
        let projected = state(&model, false);
        assert!(projected.providers.iter().all(|p| p.color.starts_with('#') && p.color.len() == 7));

        let claude = projected
            .providers
            .iter()
            .find(|p| p.id == quota_adapters::local::CLAUDE_CODE_PROVIDER)
            .expect("claude-code in State.providers");
        assert_eq!(claude.name, "Claude Code");
        assert_eq!(claude.color, "#D97757");
        assert!(matches!(claude.method, api::ProviderMethod::Local));
        assert!(claude.help);
        assert_eq!(
            provider_help(quota_adapters::local::CLAUDE_CODE_PROVIDER),
            Some("https://docs.anthropic.com/en/docs/claude-code/statusline")
        );
        assert!(is_known_editor(quota_adapters::local::CLAUDE_CODE_PROVIDER));

        let form = AccountForm::for_add(quota_adapters::local::CLAUDE_CODE_PROVIDER, &[]);
        assert_eq!(form.cred_kind, crate::model::CredentialKind::None);
        assert_eq!(form.harness_kind, crate::model::HarnessKind::File);
        assert_eq!(form.poll_seconds, "10");
        assert!(!form.supports_base_url());
    }

    #[test]
    fn move_account_and_custom_harness_pool_view_project_cleanly() {
        use quota_core::{
            config::HarnessConfig,
            credits::{self, CustomCreditPoolDefinition, PoolSyncConfig, PoolSyncState, ResolvedPoolSpec},
            dashboard::CreditPoolView,
            display::Placement,
            Unit,
        };

        let mut model = Model::for_test();
        let before: Vec<String> = state(&model, false)
            .items
            .iter()
            .map(|item| item.account_id.clone())
            .collect();
        let first_acc = before[0].clone();
        let second_acc = before.iter().find(|id| *id != &first_acc).unwrap().clone();
        model
            .demo_display
            .apply(&DisplayEdit::MoveAccount {
                account_id: second_acc.clone(),
                anchor_account_id: first_acc.clone(),
                placement: Placement::Before,
            })
            .unwrap();
        let after = state(&model, false);
        assert_eq!(after.items[0].account_id, second_acc);

        model.demo_open = false;
        let def = CustomCreditPoolDefinition {
            pool_id: "acme-credits".into(),
            provider: "acme".into(),
            label: "Acme Credits".into(),
            short_label: "AC".into(),
            unit: Unit::Credit,
            scale: 0,
            console_url: None,
            deduction_order: None,
            harness: Some(HarnessConfig::File {
                path: PathBuf::from(r"C:\Temp\acme.json"),
            }),
            poll_seconds: 60,
            ttl_seconds: 600,
        };
        let spec = ResolvedPoolSpec::from(&def);
        let now = Utc::now();
        let today = chrono::Local::now().date_naive();
        let sync_state = PoolSyncState::default();
        let cfg = PoolSyncConfig {
            enabled: true,
            widget: true,
            region: None,
        };
        let evaluated = credits::evaluate_pool_with_spec(&spec, None, Some(&sync_state), now, today);
        model.set_credit_pools(vec![CreditPoolView::from_spec(&spec, evaluated, &cfg, &sync_state)]);
        let wire = serde_json::to_value(state(&model, false)).unwrap();
        assert_eq!(wire["creditPools"][0]["poolId"], "acme-credits");
        assert_eq!(wire["creditPools"][0]["custom"], true);
        assert_eq!(wire["creditPools"][0]["hasHarness"], true);
    }

    #[test]
    fn editor_and_state_project_custom_short_names_without_altering_full_label() {
        use quota_core::display::DisplayItemId;

        let mut model = Model::for_test();
        model.demo_open = false;
        let codex = local_account(
            "codex",
            "codex-main",
            "Work Codex",
            60,
            CredentialRef::LocalCodex,
        );
        let snap = codex.display_snapshot(None, Utc::now());
        let catalog = quota_adapters::display::catalog(&[snap], &model.display_config);
        model.display_config.reconcile(&catalog);
        model
            .display_config
            .apply(&DisplayEdit::SetShortAlias {
                item: DisplayItemId::group("codex-main", "main"),
                short_alias: Some("WCX".into()),
            })
            .unwrap();
        model.configured_configs = vec![codex.clone()];

        let mut form = AccountForm::from_config(&codex);
        model.populate_editor_short_names(&mut form, Some(&codex.account.id));
        let wire = serde_json::to_value(editor(&form, false)).unwrap();
        assert_eq!(wire["shortName"], "WCX");
        assert_eq!(wire["shortNameDefault"], "Work Codex");
        assert!(wire.get("groupShortNames").is_none());

        let projected = state(&model, false);
        assert_eq!(projected.items.len(), 1);
        assert_eq!(projected.items[0].label, "Work Codex");
        assert_eq!(projected.items[0].short, "WCX");
    }
}
