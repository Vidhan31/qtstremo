use std::sync::Arc;

use core_env::DesktopEnv;
use stremio_core::{
    models::common::Loadable,
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCtx},
    },
    types::api::GetModalResponse,
};

use crate::{
    app_model::{AppModel, AppModelField},
    navigation::Tab,
    ui::{UiEvent, UiHandle},
    ui_state::AppUiState,
};

pub fn dismiss(runtime: &Runtime<DesktopEnv, AppModel>, event_id: &str) {
    if event_id.is_empty() {
        return;
    }
    runtime.dispatch(RuntimeAction {
        field: Some(AppModelField::Ctx),
        action: Action::Ctx(ActionCtx::DismissEvent(event_id.to_owned())),
    });
}

/// What a verified modal click may do, after the dismissal.
#[derive(Clone, Debug, PartialEq, Eq)]
enum VerifiedEventAction {
    /// Dismiss only (close button / empty CTA url).
    DismissOnly,
    /// Open the add-on details drawer for this manifest url.
    OpenAddonDetails(String),
    /// Open this external url in the system browser.
    OpenExternal(String),
}

/// Verifies a modal click against the modal the server actually
/// issued. The click carries `(event_id, url)` from the rendered
/// view; a stale view (modal already replaced/dismissed, or a
/// mismatched id/url pair) must neither dismiss an unrelated event
/// nor open an arbitrary URL — the previous wiring dismissed any id
/// and opened any non-empty url, including with an empty event id.
///
/// The addon-manifest and external urls must match the issued modal
/// exactly, and external opens are restricted to http(s) so a
/// server-supplied `file:`/`javascript:`-style url cannot reach the
/// OS handler.
fn classify_event_action(
    modal: Option<&GetModalResponse>,
    event_id: &str,
    url: &str,
) -> Option<VerifiedEventAction> {
    let modal = modal?;
    if event_id.is_empty() || modal.id != event_id {
        return None;
    }
    if url.is_empty() {
        return Some(VerifiedEventAction::DismissOnly);
    }
    if let Some(addon) = &modal.addon
        && addon.manifest_url.to_string() == url
    {
        return Some(VerifiedEventAction::OpenAddonDetails(url.to_owned()));
    }
    if let Some(external) = &modal.external_url
        && external.to_string() == url
        && matches!(external.scheme(), "http" | "https")
    {
        return Some(VerifiedEventAction::OpenExternal(url.to_owned()));
    }
    None
}

pub fn trigger_action(
    runtime: &Runtime<DesktopEnv, AppModel>,
    ui: &UiHandle,
    _ui_state: &AppUiState,
    event_id: &str,
    url: &str,
) {
    let modal = runtime
        .model()
        .ok()
        .and_then(|model| match &model.ctx.events.modal {
            Loadable::Ready(Some(modal)) => Some(modal.clone()),
            _ => None,
        });
    let Some(action) = classify_event_action(modal.as_ref(), event_id, url) else {
        tracing::warn!(
            event_id,
            url = %core_env::sanitized_url_for_log(url),
            "ignoring stale or mismatched event action"
        );
        return;
    };
    dismiss(runtime, event_id);
    match action {
        VerifiedEventAction::DismissOnly => {}
        VerifiedEventAction::OpenAddonDetails(url) => {
            ui.emit(UiEvent::SelectTab(Tab::Addons));
            ui.emit(UiEvent::OpenAddonDetails(url));
        }
        VerifiedEventAction::OpenExternal(url) => {
            if let Err(error) = open::that(&url) {
                tracing::warn!(error_kind = ?error.kind(), url = %core_env::sanitized_url_for_log(&url), "failed to open event URL");
            }
        }
    }
}

pub fn fetch_events(runtime: &Arc<Runtime<DesktopEnv, AppModel>>) {
    runtime.dispatch(RuntimeAction {
        field: Some(AppModelField::Ctx),
        action: Action::Ctx(ActionCtx::GetEvents),
    });
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use core_env::DesktopEnv;

    use stremio_core::{
        models::common::Loadable,
        runtime::Runtime,
        types::{
            api::{GetModalResponse, ModalAddon},
            content_settings::ContentSettingsBucket,
            profile::Profile,
        },
    };

    use super::{VerifiedEventAction, classify_event_action, trigger_action};
    use crate::{
        ui::{UiEvent, UiHandle, UiSink},
        ui_state::AppUiState,
    };

    fn modal(external: Option<&str>) -> GetModalResponse {
        GetModalResponse {
            id: "modal-1".to_owned(),
            title: "Title".to_owned(),
            message: "Message".to_owned(),
            image_url: "https://example.com/img.png".parse().expect("valid url"),
            addon: Some(ModalAddon {
                name: "Addon".to_owned(),
                manifest_url: "https://addon.example/manifest.json"
                    .parse()
                    .expect("valid url"),
            }),
            external_url: external.map(|url| url.parse().expect("valid url")),
        }
    }

    #[test]
    fn classify_requires_the_issued_modal_id_and_url() {
        let issued = modal(Some("https://example.com/promo"));
        let addon_url = "https://addon.example/manifest.json";

        assert_eq!(
            classify_event_action(Some(&issued), "modal-1", ""),
            Some(VerifiedEventAction::DismissOnly),
            "close button dismisses"
        );
        assert_eq!(
            classify_event_action(Some(&issued), "modal-1", addon_url),
            Some(VerifiedEventAction::OpenAddonDetails(addon_url.to_owned()))
        );
        assert_eq!(
            classify_event_action(Some(&issued), "modal-1", "https://example.com/promo"),
            Some(VerifiedEventAction::OpenExternal(
                "https://example.com/promo".to_owned()
            ))
        );

        // Stale/mismatched clicks verify against nothing.
        assert_eq!(classify_event_action(None, "modal-1", addon_url), None);
        assert_eq!(classify_event_action(Some(&issued), "", addon_url), None);
        assert_eq!(
            classify_event_action(Some(&issued), "other-modal", addon_url),
            None
        );
        assert_eq!(
            classify_event_action(Some(&issued), "modal-1", "https://evil.example/phish"),
            None,
            "a url the modal never issued is not opened"
        );

        // Non-http(s) external urls never reach the OS handler, even
        // when the server issued them.
        let file_modal = modal(Some("file:///etc/passwd"));
        assert_eq!(
            classify_event_action(Some(&file_modal), "modal-1", "file:///etc/passwd"),
            None
        );
    }

    struct RecordingSink(Arc<Mutex<Vec<UiEvent>>>);
    impl UiSink for RecordingSink {
        fn send(&self, event: UiEvent) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
        }
        fn quit(&self) {}
    }

    #[test]
    fn trigger_action_ignores_stale_clicks_without_dismissing() {
        let mut model =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::default());
        model.ctx.events.modal = Loadable::Ready(Some(modal(Some("https://example.com/promo"))));
        let (runtime, rx) =
            Runtime::<DesktopEnv, crate::app_model::AppModel>::new(model, vec![], 16);
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);
        let events = Arc::new(Mutex::new(Vec::new()));
        let ui = UiHandle::new(RecordingSink(Arc::clone(&events)));
        let ui_state = AppUiState::new();

        // Stale id + addon url from a previous modal: no dismissal
        // recorded, no UI navigation emitted.
        trigger_action(
            &runtime,
            &ui,
            &ui_state,
            "stale-modal",
            "https://addon.example/manifest.json",
        );
        let model = runtime.model().expect("model read");
        assert!(
            model.ctx.dismissed_events.items.is_empty(),
            "stale click must not pollute the dismissed-events bucket"
        );
        drop(model);
        assert!(
            events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty(),
            "stale click emits no navigation"
        );

        // The issued modal's addon action dismisses and navigates.
        trigger_action(
            &runtime,
            &ui,
            &ui_state,
            "modal-1",
            "https://addon.example/manifest.json",
        );
        let model = runtime.model().expect("model read");
        assert!(
            model.ctx.dismissed_events.items.contains_key("modal-1"),
            "verified click dismisses the issued event"
        );
        drop(model);
        let events = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, UiEvent::OpenAddonDetails(_))),
            "verified addon click opens addon details, got {events:?}"
        );
    }
}
