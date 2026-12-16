//! Telling the person a chat finished or needs their OK while they're in another app: a system
//! notification, which opens the chat when clicked. The dock icon or taskbar button also asks for
//! attention, and the dock icon counts the chats waiting. Macs post through Apple's notification
//! center; Windows and Linux through Tauri's notification plugin (toasts, and the desktop's
//! notification service).

use tauri::{AppHandle, Manager, UserAttentionType};

/// Notification ids are this plus the chat's id, so a chat has one notification at a time.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const PREFIX: &str = "chat:";

#[tauri::command]
pub fn notify(app: AppHandle, title: String, body: String, chat: String) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.request_user_attention(Some(UserAttentionType::Informational));
    }
    #[cfg(target_os = "macos")]
    mac::post(&title, &body, &chat);
    #[cfg(any(windows, target_os = "linux"))]
    others::post(&app, title, body, chat);
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    let _ = (title, body, chat);
}

/// The number on the dock icon: chats with a new answer or waiting for an OK.
#[tauri::command]
pub fn notify_badge(app: AppHandle, count: u32) {
    if let Some(win) = app.get_webview_window("main") {
        // Windows has no badge; the taskbar button lights up instead.
        let _ = win.set_badge_count((count > 0).then_some(i64::from(count)));
    }
}

/// Shows the main window with this chat open.
#[cfg_attr(not(any(target_os = "macos", windows, target_os = "linux")), allow(dead_code))]
fn open_chat(app: &AppHandle, chat: &str) {
    use tauri::Emitter;
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    let _ = app.emit_to("main", "open-chat", chat);
}

/// Listens for clicks on notifications. Call once, when the app starts.
pub fn setup(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    mac::setup(app);
    #[cfg(any(windows, target_os = "linux"))]
    others::setup(app);
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    let _ = app;
}

#[cfg(any(windows, target_os = "linux"))]
mod others {
    use tauri::AppHandle;
    use tauri_plugin_notification::NotificationExt;

    use super::open_chat;

    /// The key in a notification's extra data that holds its chat's id.
    const CHAT: &str = "chat";

    pub fn setup(app: &AppHandle) {
        let handle = app.clone();
        // A click on the notification itself is a "tap"; on Windows only while the toast is on
        // screen, not once it has moved to the Action Center.
        let _ = app.notification().on_action(move |done| {
            if done.action_id() != "tap" {
                return;
            }
            let chat = done.notification().and_then(|n| n.extra().get(CHAT)).and_then(|v| v.as_str());
            if let Some(chat) = chat {
                open_chat(&handle, chat);
            }
        });
    }

    pub fn post(app: &AppHandle, title: String, body: String, chat: String) {
        // Shown from a background task; without a notification service (some Linux desktops)
        // nothing appears, and the taskbar button still asks for attention.
        let _ = app.notification().builder().title(title).body(body).extra(CHAT, chat).show();
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use block2::{DynBlock, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions,
        UNNotificationRequest, UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };
    use tauri::AppHandle;

    use super::{PREFIX, open_chat};

    /// The notification center, when there is one: only an app bundle has one (a development
    /// build run straight from its binary doesn't, and asking would crash it).
    fn center() -> Option<Retained<UNUserNotificationCenter>> {
        let bundle = NSBundle::mainBundle();
        let in_app = bundle.bundlePath().to_string().ends_with(".app") && bundle.bundleIdentifier().is_some();
        in_app.then(UNUserNotificationCenter::currentNotificationCenter)
    }

    pub struct Ivars {
        app: AppHandle,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "AlmanacNotificationDelegate"]
        #[ivars = Ivars]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            /// A notification was clicked: open its chat.
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                done: &DynBlock<dyn Fn()>,
            ) {
                let id = response.notification().request().identifier().to_string();
                if let Some(chat) = id.strip_prefix(PREFIX) {
                    open_chat(&self.ivars().app, chat);
                }
                done.call(());
            }

            /// Almanac is in front but the person is in another of its windows (a document):
            /// show the notification anyway.
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
            }
        }
    );

    pub fn setup(app: &AppHandle) {
        let Some(center) = center() else { return };
        let this = Delegate::alloc().set_ivars(Ivars { app: app.clone() });
        let delegate: Retained<Delegate> = unsafe { msg_send![super(this), init] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The center keeps only a weak reference: the delegate lives as long as the app.
        std::mem::forget(delegate);
    }

    pub fn post(title: &str, body: &str, chat: &str) {
        let Some(center) = center() else { return };
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        let id = NSString::from_str(&format!("{PREFIX}{chat}"));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
        // The first time, macOS asks the person whether Almanac may notify them; after that this
        // answers at once with what they chose.
        let to = center.clone();
        let then = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
            if granted.as_bool() {
                to.addNotificationRequest_withCompletionHandler(&request, None);
            }
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Badge,
            &then,
        );
    }
}
