// Turns every folder window of File Explorer into a Desk Files window, also the ones other programs open: "Show in folder", a pinned
// File Explorer icon, explorer.exe with a path. Runs as "DeskFiles.exe --watch" from sign-in while the replacement is on.
//
// Also the Open and Save windows inside other programs: picker.rs shows Desk Files for them.
//
// explorer.exe itself is also the desktop and the taskbar, so it is never stopped. Windows tells whoever asks about each new window
// (the "shell hook"), so waiting takes no processor time. If anything goes wrong, the window is shown again as it was.
use crate::{late, picker, replace, shell::{self, NETWORK, RECYCLE_BIN, THIS_PC}, win::*};
use std::{process::Command, ptr::{null, null_mut}, sync::{Mutex, atomic::{AtomicU32, Ordering::Relaxed}}, time::{Duration, Instant}};

const CLASS: &str = "DeskFilesWatch";
static HOOK: AtomicU32 = AtomicU32::new(0);
/// Windows being dealt with, and those that stay with File Explorer. Showing one again counts as a new window.
static SEEN: Mutex<Vec<H>> = Mutex::new(vec![]);

pub fn start() { if let Ok(me) = std::env::current_exe() { let _ = Command::new(me).arg("--watch").spawn(); } }
/// Starts it if it should run but does not.
pub fn ensure() { if replace::installed() && replace::is_on() && find() == 0 { start(); } }
fn find() -> H { unsafe { FindWindowW(wide(CLASS).as_ptr(), null()) } }
pub fn stop() {
    for _ in 0..60 {
        let h = find();
        if h == 0 { return; }
        unsafe { PostMessageW(h, 0x10, 0, 0); }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub unsafe fn run() {
    let once = late!("kernel32.dll", CreateMutexW(Ptr, i32, *const u16) -> H).map(|f| f(null_mut(), 0, wide(CLASS).as_ptr()));
    if once.is_none() || std::io::Error::last_os_error().raw_os_error() == Some(183) || !replace::is_on() { return; }
    let (inst, name) = (GetModuleHandleW(null()), wide(CLASS));
    RegisterClassW(&WNDCLASS { style: 0, wndproc: proc, cls: 0, wnd: 0, inst, icon: 0, cursor: 0, back: 0, menu: null(), name: name.as_ptr() });
    let h = CreateWindowExW(0x80, name.as_ptr(), name.as_ptr(), 0x8000_0000, 0, 0, 0, 0, 0, 0, inst, null_mut()); // never shown
    if let Some(f) = late!("user32.dll", RegisterWindowMessageW(*const u16) -> u32) { HOOK.store(f(wide("SHELLHOOK").as_ptr()), Relaxed); }
    if h == 0 || !late!("user32.dll", RegisterShellHookWindow(H) -> i32).is_some_and(|f| f(h) != 0) { return; }
    // The shell hook does not tell about windows that belong to another one, such as dialog boxes. This tells when one comes to the front.
    if let Some(f) = late!("user32.dll", SetWinEventHook(u32, u32, H, Event, u32, u32, u32) -> H) { f(3, 3, 0, front, 0, 0, 2); }
    // The ones that are open already.
    if let Some(next) = late!("user32.dll", FindWindowExW(H, H, *const u16, *const u16) -> H) {
        let (class, mut w, mut all) = (wide("CabinetWClass"), 0, vec![]);
        loop { w = next(0, w, class.as_ptr(), null()); if w == 0 { break; } all.push(w); }
        for w in all { if visible(w) { new_window(w); } }
    }
    let mut m = MSG::default();
    while GetMessageW(&mut m, 0, 0, 0) > 0 { DispatchMessageW(&m); }
}

unsafe extern "system" fn proc(h: H, m: u32, w: usize, l: isize) -> isize {
    match m {
        m if m != 0 && m == HOOK.load(Relaxed) => { if w & 0x7FFF == 1 { new_window(l); } 0 }
        0x16 if w != 0 => { PostQuitMessage(0); 0 } // signing out, or an update that needs the file
        2 => { PostQuitMessage(0); 0 }
        _ => DefWindowProcW(h, m, w, l),
    }
}

type Event = unsafe extern "system" fn(H, u32, H, i32, i32, u32, u32);
unsafe extern "system" fn front(_: H, _: u32, h: H, _: i32, _: i32, _: u32, _: u32) {
    if class(h) != "#32770" || !first(h) { return; }
    std::thread::spawn(move || {
        // The first one of a program can take a second or more to fill. Any other dialog box is looked at a few times and left alone.
        let start = Instant::now();
        OleInitialize(null_mut());
        while !picker::is_one(h) || picker::read(h).is_none() {
            if start.elapsed() > Duration::from_secs(6) || !exists(h) { return; }
            std::thread::sleep(Duration::from_millis(15) + start.elapsed() / 20);
        }
        while !visible(h) && exists(h) && start.elapsed() < Duration::from_secs(8) { std::thread::sleep(Duration::from_millis(5)); }
        show(h, 0);
        let ok = std::env::current_exe().and_then(|me| Command::new(me).arg("--pick").arg(h.to_string()).status()).is_ok_and(|s| s.success());
        if !ok && exists(h) { show(h, 5); to_front(h); }
    });
}

pub unsafe fn visible(h: H) -> bool { late!("user32.dll", IsWindowVisible(H) -> i32).is_some_and(|f| f(h) != 0) }
unsafe fn exists(h: H) -> bool { late!("user32.dll", IsWindow(H) -> i32).is_some_and(|f| f(h) != 0) }
/// Windows only lets a program come to the front that has just had input, so this gives it some that does nothing.
pub unsafe fn to_front(h: H) { late!("user32.dll", SendInput(u32, *const [u64; 5], i32) -> u32).map(|f| f(1, &[0; 5], 40)); SetForegroundWindow(h); }
pub unsafe fn show(h: H, how: i32) { if let Some(f) = late!("user32.dll", ShowWindowAsync(H, i32) -> i32) { f(h, how); } }

pub unsafe fn class(h: H) -> String { let mut b = [0u16; 32]; late!("user32.dll", GetClassNameW(H, *mut u16, i32) -> i32).map(|f| f(h, b.as_mut_ptr(), 32)); narrow(&b) }
/// Whether this window has not come up before.
unsafe fn first(h: H) -> bool {
    let mut seen = SEEN.lock().unwrap();
    seen.retain(|w| exists(*w));
    !seen.contains(&h) && { seen.push(h); true }
}
unsafe fn new_window(h: H) {
    if class(h) != "CabinetWClass" { return; }
    if !first(h) { return; }
    show(h, 0);
    std::thread::spawn(move || {
        OleInitialize(null_mut());
        if take(h) { PostMessageW(h, 0x10, 0, 0); } else { show(h, 5); SetForegroundWindow(h); }
    });
}

/// Opens what a File Explorer window shows. False if that is not something for Desk Files.
unsafe fn take(h: H) -> bool {
    let start = Instant::now();
    let mut tabs = vec![];
    while start.elapsed() < Duration::from_secs(4) && exists(h) {
        tabs = shell::explorer_tabs(h);
        if !tabs.is_empty() { break; }
        std::thread::sleep(Duration::from_millis(25));
    }
    let Some(places) = tabs.iter().map(|t| place(&t.0)).collect::<Option<Vec<_>>>().filter(|p| !p.is_empty()) else { return false };
    // "Show in folder" selects the file a moment after the window opens.
    let found = Instant::now();
    while tabs.iter().all(|t| t.1.is_none()) && found.elapsed() < Duration::from_millis(250) {
        std::thread::sleep(Duration::from_millis(25));
        let now = shell::explorer_tabs(h);
        if now.len() == tabs.len() { tabs = now; }
    }
    let Ok(me) = std::env::current_exe() else { return false };
    places.iter().zip(&tabs).all(|(p, t)| {
        let mut c = Command::new(&me);
        if let Some(f) = t.1.as_ref().filter(|_| !p.starts_with("::")) { c.arg("--select").arg(f); } else { c.arg(p); }
        c.spawn().is_ok()
    })
}

/// Where Desk Files goes for a place in File Explorer. Control Panel, search results and the like stay there.
fn place(loc: &str) -> Option<String> {
    const HOME: [&str; 4] = ["::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}", "::{679F85CB-0220-4080-B29B-5540CC05AAB6}", "::{E88865EA-0E1C-4E20-9AA6-EDCD0212C87C}", "::{031E4825-7B94-4DC3-B131-E946B44C8DD5}"];
    let up = loc.to_uppercase();
    if HOME.contains(&up.as_str()) { return Some(THIS_PC.into()); }
    let disk = loc.as_bytes().get(1..3) == Some(b":\\") || loc.starts_with(r"\\");
    (disk || [THIS_PC, RECYCLE_BIN, NETWORK].iter().any(|p| up.starts_with(p))).then(|| loc.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn only_takes_what_it_can_show() {
        for same in [r"C:\Users", r"C:\", r"\\server\share", RECYCLE_BIN, THIS_PC, &format!(r"{THIS_PC}\\\?\usb#phone")] { assert_eq!(place(same).as_deref(), Some(same)); }
        assert_eq!(place("::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}").as_deref(), Some(THIS_PC));
        for other in ["::{26EE0668-A00A-44D7-9371-BEB064C98683}\\0", "::{21EC2020-3AEA-1069-A2DD-08002B30309D}", "search-ms:query=x", "", "x"] { assert_eq!(place(other), None, "{other}"); }
    }
}
