//! Shared, bounded desktop unlock prompts. No password crosses the MCP boundary.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::watch;

pub(crate) const WAIT: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Pending,
    Unlocked,
    Cancelled,
    TimedOut,
    AccessChanged,
    Unavailable,
}

struct Pending {
    id: u64,
    sender: watch::Sender<Outcome>,
}

#[derive(Default)]
struct State {
    next_id: u64,
    pending: Option<Pending>,
}

#[derive(Default)]
pub(crate) struct UnlockPrompt(Mutex<State>);

pub(crate) trait PromptUi: Send + Sync {
    fn show(&self, id: u64) -> Result<(), &'static str>;
    fn close(&self, id: u64);
}

pub(crate) struct DesktopUi(pub AppHandle);

fn label(id: u64) -> String {
    format!("vault-unlock-{id}")
}

pub(crate) fn window_id(window: &tauri::WebviewWindow) -> Option<u64> {
    window.label().strip_prefix("vault-unlock-")?.parse().ok()
}

impl PromptUi for DesktopUi {
    fn show(&self, id: u64) -> Result<(), &'static str> {
        if !crate::vault::vault_exists() {
            return Err("Create a vault in the Hitr desktop app before requesting an unlock.");
        }
        let window = tauri::WebviewWindowBuilder::new(
            &self.0,
            label(id),
            tauri::WebviewUrl::App("index.html?unlock=1".into()),
        )
        .title("Hitr — Unlock for MCP")
        .inner_size(480.0, 380.0)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .center()
        .visible(false)
        .focused(false)
        .build()
        .map_err(|_| "Could not open Hitr's unlock window. Unlock in the desktop app instead.")?;
        let prompts = self.0.state::<Arc<UnlockPrompt>>().inner().clone();
        window.on_window_event(move |event| {
            if matches!(
                event,
                tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
            ) {
                prompts.finish(id, Outcome::Cancelled);
            }
        });
        #[cfg(target_os = "macos")]
        {
            if crate::utility_panel::show_unlock(&window).is_err() {
                let _ = window.close();
                return Err("Could not show Hitr's unlock window.");
            }
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            window
                .show()
                .map_err(|_| "Could not show Hitr's unlock window.")?;
            window
                .set_focus()
                .map_err(|_| "Could not focus Hitr's unlock window.")
        }
    }

    fn close(&self, id: u64) {
        if let Some(window) = self.0.get_webview_window(&label(id)) {
            let _ = window.close();
        }
    }
}

impl UnlockPrompt {
    pub(crate) fn begin(self: &Arc<Self>, ui: Arc<dyn PromptUi>) -> Request {
        let mut state = self.0.lock().unwrap();
        let fresh = state.pending.is_none();
        if fresh {
            state.next_id += 1;
            state.pending = Some(Pending {
                id: state.next_id,
                sender: watch::channel(Outcome::Pending).0,
            });
        }
        let pending = state.pending.as_ref().unwrap();
        Request {
            prompts: self.clone(),
            id: pending.id,
            fresh,
            receiver: Some(pending.sender.subscribe()),
            ui,
        }
    }

    pub(crate) fn active(&self, id: u64) -> bool {
        self.0
            .lock()
            .unwrap()
            .pending
            .as_ref()
            .is_some_and(|p| p.id == id)
    }

    pub(crate) fn finish(&self, id: u64, outcome: Outcome) {
        let mut state = self.0.lock().unwrap();
        if state.pending.as_ref().is_some_and(|p| p.id == id) {
            state.pending.take().unwrap().sender.send_replace(outcome);
        }
    }

    /// Serialize cancellation with committing decrypted credentials. A late
    /// scrypt result from a dismissed window must never unlock the vault.
    pub(crate) fn commit_unlock(
        &self,
        id: Option<u64>,
        commit: impl FnOnce(),
    ) -> Result<(), String> {
        let mut state = self.0.lock().unwrap();
        if id.is_some_and(|id| !state.pending.as_ref().is_some_and(|p| p.id == id)) {
            return Err("This unlock request has ended. The vault remains locked.".into());
        }
        commit();
        if let Some(pending) = state.pending.take() {
            pending.sender.send_replace(Outcome::Unlocked);
        }
        Ok(())
    }

    pub(crate) fn finish_current(&self, outcome: Outcome) {
        self.cancel_if(outcome, || true);
    }

    /// Locking and unlocking share this mutex so a concurrent unlock cannot
    /// commit between clearing credentials and invalidating its prompt.
    pub(crate) fn cancel_if(&self, outcome: Outcome, action: impl FnOnce() -> bool) -> bool {
        let mut state = self.0.lock().unwrap();
        if !action() {
            return false;
        }
        if let Some(pending) = state.pending.take() {
            pending.sender.send_replace(outcome);
        }
        true
    }
}

pub(crate) struct Request {
    prompts: Arc<UnlockPrompt>,
    pub(crate) id: u64,
    fresh: bool,
    receiver: Option<watch::Receiver<Outcome>>,
    ui: Arc<dyn PromptUi>,
}

impl Request {
    pub(crate) fn show(&self) -> Result<(), &'static str> {
        if self.fresh {
            self.ui.show(self.id)?;
        }
        Ok(())
    }

    pub(crate) async fn wait(&mut self, duration: Duration) -> Outcome {
        let receiver = self.receiver.as_mut().unwrap();
        let result = tokio::time::timeout(duration, async {
            loop {
                let outcome = *receiver.borrow_and_update();
                if outcome != Outcome::Pending {
                    return outcome;
                }
                if receiver.changed().await.is_err() {
                    return Outcome::Cancelled;
                }
            }
        })
        .await;
        match result {
            Ok(outcome) => outcome,
            Err(_) => {
                self.prompts.finish(self.id, Outcome::TimedOut);
                // Completion and expiry race for the same state mutex. Report
                // the winner instead of claiming a successful unlock timed out.
                *receiver.borrow()
            }
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // One disconnected caller must not dismiss another caller's prompt.
        self.receiver.take();
        let close = {
            let mut state = self.prompts.0.lock().unwrap();
            match state.pending.as_ref() {
                Some(pending) if pending.id == self.id => {
                    if pending.sender.receiver_count() == 0 {
                        state.pending.take();
                        true
                    } else {
                        false
                    }
                }
                _ => true,
            }
        };
        if close {
            self.ui.close(self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ui;
    impl PromptUi for Ui {
        fn show(&self, _: u64) -> Result<(), &'static str> {
            Ok(())
        }
        fn close(&self, _: u64) {}
    }

    #[test]
    fn cancellation_during_decryption_prevents_a_late_unlock() {
        for outcome in [
            Outcome::Cancelled,
            Outcome::TimedOut,
            Outcome::AccessChanged,
        ] {
            let prompts = Arc::new(UnlockPrompt::default());
            let request = prompts.begin(Arc::new(Ui));
            prompts.finish(request.id, outcome);
            let mut committed = false;
            assert!(prompts
                .commit_unlock(Some(request.id), || committed = true)
                .is_err());
            assert!(!committed);
        }
    }

    #[test]
    fn idle_check_preserves_pending_prompts_and_explicit_lock_invalidates_them() {
        let prompts = Arc::new(UnlockPrompt::default());
        let request = prompts.begin(Arc::new(Ui));
        assert!(!prompts.cancel_if(Outcome::AccessChanged, || false));
        assert!(prompts.active(request.id));
        assert!(prompts.cancel_if(Outcome::AccessChanged, || true));
        assert!(!prompts.active(request.id));
        assert!(prompts
            .commit_unlock(Some(request.id), || panic!("late unlock"))
            .is_err());
    }

    #[tokio::test]
    async fn unlocking_from_the_main_window_completes_all_waiters() {
        let prompts = Arc::new(UnlockPrompt::default());
        let mut first = prompts.begin(Arc::new(Ui));
        let mut second = prompts.begin(Arc::new(Ui));
        prompts.commit_unlock(None, || {}).unwrap();
        assert_eq!(first.wait(Duration::ZERO).await, Outcome::Unlocked);
        assert_eq!(second.wait(Duration::ZERO).await, Outcome::Unlocked);
    }
}
