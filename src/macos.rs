//! macOS: files opened from the Finder or dropped on the Dock icon, and Quit.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSApplicationTerminateReply};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSURL};
use winit::event_loop::EventLoop;

static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
static WAKE: OnceLock<egui::Context> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and we don't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HexaTypesDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            let paths = urls.iter().filter(|u| u.isFileURL()).filter_map(|u| u.path());
            OPENED.lock().unwrap().extend(paths.map(|p| PathBuf::from(p.to_string())));
            if let Some(ctx) = WAKE.get() {
                ctx.request_repaint();
            }
        }

        /// Quitting closes the window instead, which stores unsaved text first.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, app: &NSApplication) -> NSApplicationTerminateReply {
            let windows = app.windows();
            if windows.is_empty() {
                return NSApplicationTerminateReply::TerminateNow;
            }
            for w in windows.iter() {
                w.performClose(None);
            }
            NSApplicationTerminateReply::TerminateCancel
        }
    }
);

/// Paths handed over since the last call.
pub fn opened(ctx: &egui::Context) -> Vec<PathBuf> {
    WAKE.get_or_init(|| ctx.clone());
    std::mem::take(&mut *OPENED.lock().unwrap())
}

/// Files that started the app arrive before the window exists, so the delegate has to be
/// in place between creating the event loop and running it.
pub fn run(options: eframe::NativeOptions, app: eframe::AppCreator) -> eframe::Result {
    let events = EventLoop::<eframe::UserEvent>::with_user_event().build()?;
    let mtm = MainThreadMarker::new().expect("main thread");
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    // The application keeps only a weak reference; ours lives until the end of this function.
    NSApplication::sharedApplication(mtm).setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let mut app = eframe::create_native("HexaTypes", options, app, &events);
    Ok(events.run_app(&mut app)?)
}
