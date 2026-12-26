// Makes Windows open folders with Desk Files, and undoes it. Only for the current user, so no administrator rights are needed.
//
// Two documented places: the default action for folders and drives, and the command behind Win+E and the taskbar icon. What still opens
// in File Explorer is taken over by takeover.rs, which starts at sign-in.
use crate::{takeover, win::*};

const CLASSES: &str = r"Software\Classes";
const WIN_E: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
const US: &str = "DeskFiles";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn me() -> String { std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default() }
/// A copy that was only downloaded could be deleted or moved, and then no folder would open any more.
pub fn installed() -> bool { std::env::current_exe().is_ok_and(|p| p.with_file_name("unins000.exe").exists()) }
pub fn is_on() -> bool { on(HKCU, CLASSES) }
pub fn turn_on() -> Result<(), String> {
    if !installed() { return Err("This copy of Desk Files is not installed.\n\nRun DeskFilesSetup.exe, then turn this on in the installed Desk Files.".into()); }
    let r = set(HKCU, CLASSES, &me());
    if r.is_err() { clear(HKCU, CLASSES); }
    tell();
    if r.is_ok() {
        if let Some(k) = Key::create(HKCU, RUN) { k.set_text("Desk Files", &format!("\"{}\" --watch", me())); }
        takeover::start();
    }
    r
}
/// For everyone who is signed in: the uninstaller may run as another user than the one who turned it on.
// ponytail: someone who is signed out keeps the setting until they turn it off in Settings > Default apps; load their hive if that ever matters
pub fn turn_off() {
    takeover::stop();
    clear(HKCU, CLASSES);
    no_start(HKCU, RUN);
    if let Some(k) = Key::open(HKU, "", false) { for sid in k.keys() { if sid.starts_with("S-1-5-21-") && !sid.ends_with("_Classes") { clear(HKU, &format!(r"{sid}\{CLASSES}")); no_start(HKU, &format!(r"{sid}\{RUN}")); } } }
    tell();
}
fn no_start(root: H, run: &str) { if let Some(k) = Key::open(root, run, true).filter(|k| k.text("Desk Files").is_some_and(|c| c.to_lowercase().contains("deskfiles.exe"))) { k.delete("Desk Files"); } }
fn tell() { unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null_mut(), std::ptr::null_mut()); } }

fn on(root: H, base: &str) -> bool { Key::open(root, &format!(r"{base}\Directory\shell"), false).and_then(|k| k.text("")).as_deref() == Some(US) }

fn set(root: H, base: &str, exe: &str) -> Result<(), String> {
    let no = || "Windows did not allow the change.".to_string();
    let command = format!(r"{base}\{WIN_E}\shell\opennewwindow\command");
    if let Some(c) = Key::open(root, &command, false).and_then(|k| k.text("")).filter(|c| !c.is_empty() && !c.to_lowercase().contains("deskfiles.exe")) { return Err(format!("Another program already opens folders instead of File Explorer:\n{c}\n\nTurn it off there first.")); }
    for kind in ["Directory", "Drive"] {
        let shell = Key::create(root, &format!(r"{base}\{kind}\shell")).ok_or_else(no)?;
        let verb = Key::create(root, &format!(r"{base}\{kind}\shell\{US}")).ok_or_else(no)?;
        if let Some(b) = shell.text("").filter(|b| !b.is_empty() && b != US) { verb.set_text("Before", &b); }
        verb.set_text("", "Open in Desk Files"); verb.set_text("Icon", exe);
        let c = Key::create(root, &format!(r"{base}\{kind}\shell\{US}\command")).ok_or_else(no)?;
        if !c.set_text("", &format!("\"{exe}\" \"%1\"")) || !shell.set_text("", US) { return Err(no()); }
    }
    let c = Key::create(root, &command).ok_or_else(no)?;
    if c.set_text("DelegateExecute", "") && c.set_text("", &format!("\"{exe}\"")) { Ok(()) } else { Err(no()) }
}

fn clear(root: H, base: &str) {
    for kind in ["Directory", "Drive"] {
        let (path, verb) = (format!(r"{base}\{kind}\shell"), format!(r"{base}\{kind}\shell\{US}"));
        if let Some(k) = Key::open(root, &path, true).filter(|k| k.text("").as_deref() == Some(US)) {
            match Key::open(root, &verb, false).and_then(|v| v.text("Before")) { Some(b) => { k.set_text("", &b); } None => { k.delete(""); } }
        }
        remove(root, &verb, true);
        remove(root, &path, false);
        remove(root, &format!(r"{base}\{kind}"), false);
    }
    let ours = Key::open(root, &format!(r"{base}\{WIN_E}\shell\opennewwindow\command"), false).and_then(|k| k.text("")).is_some_and(|c| c.to_lowercase().contains("deskfiles.exe"));
    if ours { remove(root, &format!(r"{base}\{WIN_E}\shell\opennewwindow"), true); remove(root, &format!(r"{base}\{WIN_E}\shell"), false); remove(root, &format!(r"{base}\{WIN_E}"), false); }
}
/// With `all` the key and everything below it, otherwise only a key that is empty.
fn remove(root: H, path: &str, all: bool) {
    unsafe {
        if all { RegDeleteTreeW(root, wide(path).as_ptr()); }
        else if Key::open(root, path, false).is_some_and(|k| k.is_empty()) { RegDeleteKeyExW(root, wide(path).as_ptr(), VIEW64, 0); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn on_and_off_leave_everything_as_it_was() {
        let b = r"Software\DeskFilesTest\Classes";
        let folder = format!(r"{b}\Directory\shell");
        let read = |p: &str, v: &str| Key::open(HKCU, p, false).and_then(|k| k.text(v));
        Key::create(HKCU, &folder).unwrap().set_text("", "other");
        Key::create(HKCU, &format!(r"{folder}\git")).unwrap().set_text("", "Git");
        set(HKCU, b, r"C:\Program Files\Desk Files\DeskFiles.exe").unwrap();
        set(HKCU, b, r"C:\Program Files\Desk Files\DeskFiles.exe").unwrap(); // twice must not lose what was there
        assert!(on(HKCU, b));
        assert_eq!(read(&format!(r"{folder}\DeskFiles\command"), "").unwrap(), "\"C:\\Program Files\\Desk Files\\DeskFiles.exe\" \"%1\"");
        clear(HKCU, b);
        assert!(!on(HKCU, b));
        assert_eq!((read(&folder, "").as_deref(), read(&format!(r"{folder}\git"), "").as_deref()), (Some("other"), Some("Git")));
        for gone in [format!(r"{folder}\DeskFiles"), format!(r"{b}\Drive"), format!(r"{b}\{WIN_E}")] { assert!(Key::open(HKCU, &gone, false).is_none(), "{gone}"); }
        // Another file manager is left alone.
        let c = format!(r"{b}\{WIN_E}\shell\opennewwindow\command");
        Key::create(HKCU, &c).unwrap().set_text("", "other.exe");
        assert!(set(HKCU, b, "x").is_err());
        clear(HKCU, b);
        assert_eq!(read(&c, "").as_deref(), Some("other.exe"));
        unsafe { RegDeleteTreeW(HKCU, wide(r"Software\DeskFilesTest").as_ptr()); }
    }
}
