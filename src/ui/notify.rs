use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_arch = "wasm32")]
use std::time::Duration;

use leptos::*;

use crate::ui::{icon, styles};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

const MAX_VISIBLE_NOTICES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Update,
    Error,
}

#[derive(Clone)]
pub struct NoticeAction {
    pub label: String,
    pub on_click: Rc<dyn Fn()>,
}

impl PartialEq for NoticeAction {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && Rc::ptr_eq(&self.on_click, &other.on_click)
    }
}

#[derive(Clone, PartialEq)]
pub struct Notice {
    pub id: u64,
    pub kind: NoticeKind,
    pub message: String,
    pub action: Option<NoticeAction>,
}

pub type Notifications = RwSignal<Vec<Notice>>;

fn timeout_secs(kind: NoticeKind, has_action: bool) -> u64 {
    if has_action {
        12
    } else {
        match kind {
            NoticeKind::Error => 6,
            NoticeKind::Update => 8,
            NoticeKind::Info | NoticeKind::Success => 4,
        }
    }
}

fn push_notice(
    notifications: Notifications,
    kind: NoticeKind,
    message: impl Into<String>,
    action: Option<NoticeAction>,
) -> u64 {
    let message = message.into();
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let duration_secs = timeout_secs(kind, action.is_some());

    notifications.update(|list| {
        list.retain(|notice| notice.message != message);
        list.push(Notice {
            id,
            kind,
            message,
            action,
        });
        if list.len() > MAX_VISIBLE_NOTICES {
            list.remove(0);
        }
    });

    #[cfg(target_arch = "wasm32")]
    set_timeout(
        move || dismiss(notifications, id),
        Duration::from_secs(duration_secs),
    );
    #[cfg(not(target_arch = "wasm32"))]
    let _ = duration_secs;

    id
}

/// Remove a specific notification from the stack.
pub fn dismiss(notifications: Notifications, id: u64) {
    notifications.update(|list| list.retain(|notice| notice.id != id));
}

/// Show a transient message in the bottom-centre notice stack.
pub fn notify(notifications: Notifications, kind: NoticeKind, message: impl Into<String>) {
    let _ = push_notice(notifications, kind, message, None);
}

/// Show a transient message and return its notice ID so callers can dismiss it early.
pub fn push(notifications: Notifications, kind: NoticeKind, message: impl Into<String>) -> u64 {
    push_notice(notifications, kind, message, None)
}

/// Show a notification with an inline action button (dismissed automatically on click).
pub fn with_action(
    notifications: Notifications,
    kind: NoticeKind,
    message: impl Into<String>,
    action_label: impl Into<String>,
    on_click: Rc<dyn Fn()>,
) {
    let _ = push_notice(
        notifications,
        kind,
        message,
        Some(NoticeAction {
            label: action_label.into(),
            on_click,
        }),
    );
}

pub fn info(notifications: Notifications, message: impl Into<String>) {
    notify(notifications, NoticeKind::Info, message);
}

pub fn success(notifications: Notifications, message: impl Into<String>) {
    notify(notifications, NoticeKind::Success, message);
}

pub fn error(notifications: Notifications, message: impl Into<String>) {
    notify(notifications, NoticeKind::Error, message);
}

#[component]
pub fn Toasts(notifications: Notifications) -> impl IntoView {
    view! {
        <div class=styles::TOAST_STACK role="status" aria-live="polite">
            <For each=move || notifications.get() key=|notice| notice.id let:notice>
                {
                    let id = notice.id;
                    let container_class = match notice.kind {
                        NoticeKind::Info => styles::TOAST_INFO,
                        NoticeKind::Success => styles::TOAST_SUCCESS,
                        NoticeKind::Update => styles::TOAST_UPDATE,
                        NoticeKind::Error => styles::TOAST_ERROR,
                    };
                    let icon_view = match notice.kind {
                        NoticeKind::Info => {
                            view! { <span class="text-subtle shrink-0">{icon::info_small()}</span> }
                                .into_view()
                        }
                        NoticeKind::Success => {
                            view! {
                                <span class="text-green shrink-0">{icon::check_circle_small()}</span>
                            }
                            .into_view()
                        }
                        NoticeKind::Update => {
                            view! {
                                <span class="text-accent shrink-0">{icon::download_small()}</span>
                            }
                            .into_view()
                        }
                        NoticeKind::Error => {
                            view! {
                                <span class="text-red shrink-0">{icon::alert_circle_small()}</span>
                            }
                            .into_view()
                        }
                    };
                    let show_dismiss = notice.action.is_some()
                        || matches!(notice.kind, NoticeKind::Error | NoticeKind::Update);
                    let action_view = notice.action.map(|action| {
                        let label = action.label;
                        let on_click = action.on_click;
                        view! {
                            <button
                                type="button"
                                class=styles::TOAST_ACTION_BTN
                                on:click=move |_| {
                                    dismiss(notifications, id);
                                    (on_click)();
                                }
                            >
                                {label}
                            </button>
                        }
                    });
                    let dismiss_view = show_dismiss.then(|| {
                        view! {
                            <button
                                type="button"
                                class=styles::TOAST_DISMISS_BTN
                                title="Dismiss"
                                aria-label="Dismiss notification"
                                on:click=move |_| dismiss(notifications, id)
                            >
                                {icon::close_small()}
                            </button>
                        }
                    });
                    view! {
                        <div class=container_class>
                            {icon_view}
                            <span class="leading-snug">{notice.message}</span>
                            {action_view}
                            {dismiss_view}
                        </div>
                    }
                }
            </For>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_scales_by_notice_kind_and_action() {
        assert!(timeout_secs(NoticeKind::Info, true) > timeout_secs(NoticeKind::Error, false));
        assert!(timeout_secs(NoticeKind::Error, false) > timeout_secs(NoticeKind::Info, false));
        assert_eq!(
            timeout_secs(NoticeKind::Info, false),
            timeout_secs(NoticeKind::Success, false)
        );
    }

    #[test]
    fn notices_deduplicate_cap_at_four_and_dismiss_by_id() {
        let rt = create_runtime();
        let notices: Notifications = create_rw_signal(Vec::new());

        let id1 = push(notices, NoticeKind::Info, "Saved");
        let id2 = push(notices, NoticeKind::Success, "Saved");
        assert_ne!(id1, id2);
        assert_eq!(notices.get_untracked().len(), 1);
        assert_eq!(notices.get_untracked()[0].kind, NoticeKind::Success);

        for i in 0..5 {
            info(notices, format!("Notice {i}"));
        }
        assert_eq!(notices.get_untracked().len(), MAX_VISIBLE_NOTICES);

        with_action(
            notices,
            NoticeKind::Update,
            "Inskea v3.6.0 is available",
            "Install",
            Rc::new(|| {}),
        );
        assert_eq!(notices.get_untracked().len(), MAX_VISIBLE_NOTICES);
        let last = notices.get_untracked().last().cloned().unwrap();
        assert_eq!(last.kind, NoticeKind::Update);
        assert_eq!(
            last.action.as_ref().map(|a| a.label.as_str()),
            Some("Install")
        );

        dismiss(notices, last.id);
        assert!(notices.get_untracked().iter().all(|n| n.id != last.id));
        rt.dispose();
    }
}
