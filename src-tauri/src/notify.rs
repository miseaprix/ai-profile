//! Notifications. On macOS through the current notification system: it asks the user once,
//! and lists the app in System Settings. The plugin's older one does neither, and macOS
//! files its notifications away without ever showing them.
use tauri::AppHandle;

// `access()`: "allowed", "denied", "ask" (never asked), or "none" where there is
// nothing to set (Windows, or no app bundle).
pub use imp::{access, ask, open_settings, send, setup};

#[cfg(target_os = "macos")]
mod imp {
    use super::AppHandle;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{MainThreadOnly, define_class, msg_send};
    use objc2_foundation::{MainThreadMarker, NSBundle, NSError, NSString};
    use objc2_user_notifications::*;
    use std::ptr::NonNull;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Only an app bundle has a notification center: tests and `cargo run` get none.
    fn center() -> Option<Retained<UNUserNotificationCenter>> {
        NSBundle::mainBundle().bundleIdentifier()?;
        Some(UNUserNotificationCenter::currentNotificationCenter())
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "ClaudeProfileNotifications"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            // Without this, macOS hides notifications while one of the app's windows is in front.
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(&self, _: &UNUserNotificationCenter, _: &UNNotification, done: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
                done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
            }
        }
    );

    /// At start: shows notifications even with a window in front, and asks once.
    pub fn setup() {
        let (Some(c), Some(mtm)) = (center(), MainThreadMarker::new()) else { return };
        let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
        c.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The center keeps a weak reference: the delegate lives as long as the app.
        std::mem::forget(delegate);
        if access() == "ask" {
            std::thread::spawn(ask);
        }
    }

    pub fn access() -> &'static str {
        let Some(c) = center() else { return "none" };
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |s: NonNull<UNNotificationSettings>| {
            let _ = tx.send(unsafe { s.as_ref() }.authorizationStatus());
        });
        c.getNotificationSettingsWithCompletionHandler(&block);
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(UNAuthorizationStatus::Denied) => "denied",
            Ok(UNAuthorizationStatus::NotDetermined) => "ask",
            Ok(_) => "allowed",
            Err(_) => "none",
        }
    }

    /// Shows macOS's own question, then returns the answer. Only asks once: after that,
    /// the choice is made in System Settings.
    pub fn ask() -> &'static str {
        let Some(c) = center() else { return "none" };
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |_: Bool, _: *mut NSError| {
            let _ = tx.send(());
        });
        c.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &block);
        let _ = rx.recv_timeout(Duration::from_secs(600));
        access()
    }

    pub fn send(_: &AppHandle, body: &str) {
        let Some(c) = center() else { return };
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str("claude-profile"));
        content.setBody(&NSString::from_str(body));
        let id = NSString::from_str(&uuid::Uuid::new_v4().to_string());
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
        c.addNotificationRequest_withCompletionHandler(&request, None);
    }

    pub fn open_settings(app_id: &str) {
        let url = format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={app_id}");
        let _ = std::process::Command::new("/usr/bin/open").arg(url).status();
    }
}

#[cfg(windows)]
mod imp {
    use super::AppHandle;
    use tauri_plugin_notification::NotificationExt;

    pub fn setup() {}
    pub fn access() -> &'static str {
        "none"
    }
    pub fn ask() -> &'static str {
        "none"
    }
    pub fn send(app: &AppHandle, body: &str) {
        let _ = app.notification().builder().title("claude-profile").body(body).show();
    }
    pub fn open_settings(_: &str) {}
}
