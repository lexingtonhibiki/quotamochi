//! Tokio-backed standalone dashboard runtime shared by the macOS and Linux
//! WebView hosts (and compiled under `#[cfg(test)]` for cross-platform verification).

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use chrono::Utc;
use quota_adapters::{harness, releases, scheduler::Scheduler};
use quota_core::dashboard::{Reply, Startup};
use quota_storage::Storage;
use tokio::{runtime::Runtime, task::JoinHandle};

use crate::standalone_core::{
    release_repository, DeferredWork, OsSystemEffects, StandaloneCore, SystemEffects, VERSION,
};

#[derive(Default)]
struct SchedulerSlot {
    scheduler: Option<Scheduler>,
    task: Option<JoinHandle<()>>,
}

impl SchedulerSlot {
    fn stop(&mut self) {
        if let Some(handle) = self.task.take() {
            handle.abort();
        }
        self.scheduler = None;
    }
}

pub struct UnixBackend {
    core: Arc<Mutex<StandaloneCore>>,
    scheduler: Arc<Mutex<SchedulerSlot>>,
    runtime: Runtime,
}

impl UnixBackend {
    #[cfg_attr(windows, allow(dead_code))]
    pub fn start() -> Result<Self, String> {
        let dir = quota_storage::profile_dir()?;
        let auto_discover = std::env::var_os("AI_QUOTA_PROFILE_DIR").is_none();
        Self::start_in(dir, Box::new(OsSystemEffects), auto_discover)
    }

    pub fn start_in(
        profile_dir: PathBuf,
        effects: Box<dyn SystemEffects>,
        auto_discover: bool,
    ) -> Result<Self, String> {
        let core = StandaloneCore::open_with_options(profile_dir, effects, auto_discover)?;
        let check_on_startup = core.check_updates_on_startup();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("quotamochi-unix-backend")
            .enable_all()
            .build()
            .map_err(|err| format!("Could not start async runtime: {err}"))?;

        let backend = Self {
            core: Arc::new(Mutex::new(core)),
            scheduler: Arc::new(Mutex::new(SchedulerSlot::default())),
            runtime,
        };
        backend.start_scheduler()?;

        if check_on_startup {
            let core_arc = Arc::clone(&backend.core);
            backend.runtime.spawn(async move {
                let result = releases::latest_checked(&release_repository(), VERSION).await;
                if let Ok(mut guard) = core_arc.lock() {
                    guard.apply_release_check(result);
                }
            });
        }
        Ok(backend)
    }

    pub fn startup(&self) -> Startup {
        self.core
            .lock()
            .expect("standalone core lock poisoned")
            .startup()
    }

    pub fn save_window_size(&self, width: u32, height: u32) {
        if let Ok(mut guard) = self.core.lock() {
            guard.save_window_size(width, height);
        }
    }

    pub fn dispatch<F>(&self, raw_body: String, respond: F)
    where
        F: FnOnce(Reply) + Send + 'static,
    {
        let core_arc = Arc::clone(&self.core);
        let scheduler_arc = Arc::clone(&self.scheduler);
        let handle = self.runtime.handle().clone();

        self.runtime.spawn_blocking(move || {
            let outcome = {
                let Ok(mut guard) = core_arc.lock() else {
                    return;
                };
                guard.handle_raw_request(&raw_body)
            };
            let Some((reply, deferred)) = outcome else {
                return;
            };
            respond(reply);
            if let Some(work) = deferred {
                handle.spawn(execute_deferred(core_arc, scheduler_arc, work));
            }
        });
    }

    pub fn shutdown(&self) {
        if let Ok(mut slot) = self.scheduler.lock() {
            slot.stop();
        }
    }

    fn start_scheduler(&self) -> Result<(), String> {
        let (profile_dir, configs, sample_interval) = {
            let guard = self
                .core
                .lock()
                .map_err(|_| "Backend state unavailable.".to_owned())?;
            (
                guard.profile_dir().to_path_buf(),
                guard.configured_configs().to_vec(),
                guard.sample_interval_seconds(),
            )
        };
        let storage = Storage::open(&profile_dir)?;
        let core_for_updates = Arc::clone(&self.core);
        let scheduler = Scheduler::new(storage, configs, None, move |snapshot| {
            if let Ok(mut guard) = core_for_updates.lock() {
                guard.on_snapshot_updated(snapshot);
            }
        })?;
        scheduler.set_shared_interval(sample_interval);
        let _guard = self.runtime.enter();
        let task = scheduler.start();
        if let Ok(mut slot) = self.scheduler.lock() {
            slot.stop();
            slot.scheduler = Some(scheduler);
            slot.task = Some(task);
        }
        Ok(())
    }
}

impl Drop for UnixBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn execute_deferred(
    core: Arc<Mutex<StandaloneCore>>,
    scheduler_slot: Arc<Mutex<SchedulerSlot>>,
    work: DeferredWork,
) {
    match work {
        DeferredWork::Refresh { account_id } => {
            let scheduler = scheduler_slot
                .lock()
                .ok()
                .and_then(|slot| slot.scheduler.clone());
            let Some(scheduler) = scheduler else {
                return;
            };
            if let Some(id) = account_id {
                let _ = scheduler.refresh_now(&id, true).await;
            } else {
                let ids: Vec<String> = core
                    .lock()
                    .ok()
                    .map(|g| {
                        g.configured_configs()
                            .iter()
                            .filter(|c| c.enabled)
                            .map(|c| c.account.id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                for id in ids {
                    let _ = scheduler.refresh_now(&id, true).await;
                }
            }
        }
        DeferredWork::ReloadScheduler { refresh_account } => {
            let snapshot_cfg = core.lock().ok().map(|g| {
                (
                    g.profile_dir().to_path_buf(),
                    g.configured_configs().to_vec(),
                    g.sample_interval_seconds(),
                )
            });
            let Some((profile_dir, configs, interval)) = snapshot_cfg else {
                return;
            };
            let core_for_cb = Arc::clone(&core);
            let built = tokio::task::spawn_blocking(move || {
                let storage = Storage::open(&profile_dir)?;
                Scheduler::new(storage, configs, None, move |snapshot| {
                    if let Ok(mut guard) = core_for_cb.lock() {
                        guard.on_snapshot_updated(snapshot);
                    }
                })
            })
            .await;
            let Ok(Ok(new_scheduler)) = built else {
                return;
            };
            new_scheduler.set_shared_interval(interval);
            let task = new_scheduler.start();
            if let Ok(mut slot) = scheduler_slot.lock() {
                slot.stop();
                slot.scheduler = Some(new_scheduler.clone());
                slot.task = Some(task);
            }
            if let Some(id) = refresh_account {
                let _ = new_scheduler.refresh_now(&id, true).await;
            }
        }
        DeferredWork::SetAccountEnabled {
            account_id,
            enabled,
        } => {
            let scheduler = scheduler_slot
                .lock()
                .ok()
                .and_then(|slot| slot.scheduler.clone());
            if let Some(scheduler) = scheduler {
                let _ = scheduler.set_enabled(&account_id, enabled).await;
            }
        }
        DeferredWork::SetSampleInterval { seconds } => {
            let scheduler = scheduler_slot
                .lock()
                .ok()
                .and_then(|slot| slot.scheduler.clone());
            if let Some(scheduler) = scheduler {
                scheduler.set_shared_interval(seconds);
            }
        }
        DeferredWork::CheckRelease { repo, current } => {
            let result = releases::latest_checked(&repo, &current).await;
            if let Ok(mut guard) = core.lock() {
                guard.apply_release_check(result);
            }
        }
        DeferredWork::SyncCreditPoolHarness {
            pool_id,
            spec,
            harness: harness_cfg,
        } => {
            let result = harness::fetch_credit_pool(&spec, &harness_cfg, Utc::now()).await;
            if let Ok(mut guard) = core.lock() {
                guard.apply_credit_pool_harness_result(&pool_id, result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::mpsc, time::Duration};

    use quota_core::{
        dashboard::{Action, Preference, Reply, Request, API_VERSION},
        config::Language,
    };

    use super::*;

    struct NoopEffects;
    impl SystemEffects for NoopEffects {
        fn open_https_url(&self, _url: &str) -> Result<(), String> {
            Ok(())
        }
        fn open_directory(&self, _dir: &Path) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn backend_dispatches_state_and_preferences_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let backend =
            UnixBackend::start_in(dir.path().to_path_buf(), Box::new(NoopEffects), false).unwrap();

        let startup = backend.startup();
        assert_eq!(startup.api_version, API_VERSION);

        let send = |id: u32, action: Action| -> Reply {
            let (tx, rx) = mpsc::channel();
            let raw = serde_json::to_string(&Request {
                api_version: API_VERSION,
                id,
                action,
            })
            .unwrap();
            backend.dispatch(raw, move |reply| {
                let _ = tx.send(reply);
            });
            rx.recv_timeout(Duration::from_secs(5)).unwrap()
        };

        let Reply::Response { id, result } = send(1, Action::State) else {
            panic!("expected Reply::Response");
        };
        assert_eq!(id, 1);
        let state = result.unwrap();
        assert_eq!(state["apiVersion"], API_VERSION);

        let Reply::Response { id: id2, result: r2 } = send(
            2,
            Action::SetPreference {
                preference: Preference::Language(Language::En),
            },
        ) else {
            panic!("expected Reply::Response");
        };
        assert_eq!(id2, 2);
        assert!(r2.is_ok());

        let Reply::Response { result: r3, .. } = send(
            3,
            Action::SetPreference {
                preference: Preference::SampleIntervalSeconds(30),
            },
        ) else {
            panic!("expected Reply::Response");
        };
        assert!(r3.is_ok());

        backend.save_window_size(1200, 800);
        assert_eq!(backend.startup().language, "en");
        assert_eq!(backend.startup().width, 1200);
        backend.shutdown();
    }
}
