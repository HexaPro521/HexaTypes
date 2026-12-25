//! macOS: files opened from the Finder or dropped on the Dock icon, and Quit.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use eframe::egui;
use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::{NSArray, NSURL};
use winit::event_loop::EventLoop;
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;

static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
static WAKE: OnceLock<egui::Context> = OnceLock::new();

extern "C-unwind" fn open_urls(_: &AnyObject, _: Sel, _: &NSApplication, urls: &NSArray<NSURL>) {
    let paths = urls.iter().filter(|u| u.isFileURL()).filter_map(|u| u.path());
    OPENED.lock().unwrap().extend(paths.map(|p| PathBuf::from(p.to_string())));
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
    }
}

/// Quitting closes the window instead, which stores unsaved text first.
extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, app: &NSApplication) -> NSApplicationTerminateReply {
    let windows = app.windows();
    if windows.is_empty() {
        return NSApplicationTerminateReply::TerminateNow;
    }
    for w in windows.iter() {
        w.performClose(None);
    }
    NSApplicationTerminateReply::TerminateCancel
}

/// Paths handed over since the last call.
pub fn opened(ctx: &egui::Context) -> Vec<PathBuf> {
    WAKE.get_or_init(|| ctx.clone());
    std::mem::take(&mut *OPENED.lock().unwrap())
}

/// Winit insists on its own application delegate, so ours are methods added to that one.
fn extend_delegate(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else { return };
    let object: &AnyObject = delegate.as_ref();
    let class = (object.class() as *const AnyClass).cast_mut();
    // SAFETY: The functions have the signatures AppKit documents for these methods, which the
    // type strings repeat: v = nothing, Q = unsigned integer, @ = object, : = selector.
    unsafe {
        let open: extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>) = open_urls;
        let open = std::mem::transmute::<_, Imp>(open);
        class_addMethod(class, sel!(application:openURLs:), open, c"v@:@@".as_ptr());
        let quit: extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply = should_terminate;
        let quit = std::mem::transmute::<_, Imp>(quit);
        class_addMethod(class, sel!(applicationShouldTerminate:), quit, c"Q@:@".as_ptr());
    }
    // AppKit looks up what a delegate can do when it is set.
    app.setDelegate(Some(&delegate));
}

/// Files that started the app arrive before the window exists, so the methods have to be
/// in place between creating the event loop and running it.
pub fn events() -> eframe::Result<EventLoop<eframe::UserEvent>> {
    let events = EventLoop::with_user_event().build()?;
    extend_delegate(MainThreadMarker::new().expect("main thread"));
    Ok(events)
}

pub fn run(
    events: &mut EventLoop<eframe::UserEvent>, options: eframe::NativeOptions, app: eframe::AppCreator,
) -> eframe::Result {
    let mut app = eframe::create_native("HexaTypes", options, app, events);
    Ok(events.run_app_on_demand(&mut app)?)
}
