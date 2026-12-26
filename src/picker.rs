// The Open, Save and Select folder windows inside other programs. The helper (takeover.rs) hides the one from Windows and starts
// "DeskFiles.exe --pick <window>": this shows Desk Files with a file name, a type and two buttons at the bottom, and puts the choice into
// the hidden window, as if it had been typed there. So the program gets its answer from Windows, with all of Windows' checks.
//
// Whatever it does not fully understand stays with Windows: windows with extra options, and programs that run as administrator. If anything
// goes wrong, the window from Windows comes back.
use crate::{app, folder, late, shell::{Pidl, THIS_PC}, takeover::{show, to_front, visible}, win::*};
use std::{path::Path, ptr::null_mut, time::{Duration, Instant}};

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Kind { Open, Save, Folder }
pub const NAME: usize = 50; pub const TYPE: usize = 51; pub const OK: usize = 52; pub const CANCEL: usize = 53; pub const TICK: usize = 5;
pub struct Ask {
    pub dlg: H, pub kind: Kind, field: H, combo: H, accept: H, pub at: String, pub name: String, pub types: Vec<String>, pub kind_at: usize, pub title: String, pub button: String, pub label: String,
    /// Our own controls
    pub edit: H, pub list: H, pub ok: H, pub cancel: H,
    waiting: Option<Instant>, question: bool, before: Vec<H>,
    /// The program's own window, to go back to.
    pub back: H,
}

/// Asks a window of another program, which may hang or may not let us.
unsafe fn send(h: H, m: u32, w: usize, l: isize) -> Option<isize> { let mut r = 0; (late!("user32.dll", SendMessageTimeoutW(H, u32, usize, isize, u32, u32, *mut isize) -> isize)?(h, m, w, l, 2, 1000, &mut r) != 0).then_some(r) }
unsafe fn text(h: H) -> Option<String> { let n = send(h, 0xE, 0, 0)? as usize; let mut b = vec![0u16; n + 1]; send(h, 0xD, b.len(), b.as_mut_ptr() as isize)?; Some(narrow(&b)) }
unsafe fn exists(h: H) -> bool { late!("user32.dll", IsWindow(H) -> i32).is_some_and(|f| f(h) != 0) }
unsafe fn window(h: H, which: u32) -> H { late!("user32.dll", GetWindow(H, u32) -> H).map_or(0, |f| f(h, which)) }
unsafe fn parent(h: H) -> H { late!("user32.dll", GetAncestor(H, u32) -> H).map_or(0, |f| f(h, 1)) }
unsafe fn id(h: H) -> i32 { late!("user32.dll", GetDlgCtrlID(H) -> i32).map_or(0, |f| f(h)) }
unsafe fn owner(dlg: H) -> H { window(dlg, 4) }

unsafe fn children(dlg: H) -> Vec<H> {
    unsafe extern "system" fn one(h: H, v: isize) -> i32 { (*(v as *mut Vec<H>)).push(h); 1 }
    let mut v: Vec<H> = vec![];
    late!("user32.dll", EnumChildWindows(H, unsafe extern "system" fn(H, isize) -> i32, isize) -> i32).map(|f| f(dlg, one, &mut v as *mut _ as isize));
    v
}
/// The dialog boxes of the same part of the program that can be seen.
unsafe fn boxes(dlg: H) -> Vec<H> {
    unsafe extern "system" fn one(h: H, v: isize) -> i32 { if visible(h) && crate::takeover::class(h) == "#32770" { (*(v as *mut Vec<H>)).push(h); } 1 }
    let mut v: Vec<H> = vec![];
    let thread = late!("user32.dll", GetWindowThreadProcessId(H, *mut u32) -> u32).map_or(0, |f| f(dlg, null_mut()));
    late!("user32.dll", EnumThreadWindows(u32, unsafe extern "system" fn(H, isize) -> i32, isize) -> i32).map(|f| f(thread, one, &mut v as *mut _ as isize));
    v
}
/// Whether it is one of the file windows of Windows: only those have this kind of list in a dialog box.
pub unsafe fn is_one(dlg: H) -> bool { children(dlg).iter().any(|h| crate::takeover::class(*h) == "DUIViewWndClassName") }

/// Reads what the program wants. None if it is still opening or not for us.
pub unsafe fn read(dlg: H) -> Option<Ask> {
    // Its own look counts and that of what it is in, but not the window itself: that is hidden by now.
    let shown = |mut h: H| { while h != dlg && h != 0 { if GetWindowLongPtrW(h, -16) & 0x1000_0000 == 0 { return false; } h = parent(h); } h != 0 };
    let inside = |mut h: H, class: &str| { while h != dlg && h != 0 { if crate::takeover::class(h) == class { return true; } h = parent(h); } false };
    let (mut field, mut combo, mut accept, mut at, mut kind, mut label, mut view) = (0, 0, 0, None, None, String::new(), false);
    for h in children(dlg) {
        let (class, id) = (crate::takeover::class(h), id(h));
        if class == "ToolbarWindow32" && id == 1001 && inside(h, "Breadcrumb Parent") { at = Some(text(h)?); }
        if class == "SHELLDLL_DefView" { view = true; }
        if !shown(h) || inside(h, "WorkerW") { continue; }
        match (class.as_str(), id) {
            ("Button", 1) => accept = h,
            ("Button", 2 | 1038) => {} // Cancel, Help
            ("Edit", 1152) if kind.is_none() => (field, kind) = (h, Some(Kind::Folder)),
            ("Edit", 1148) => (field, kind) = (h, Some(Kind::Open)),
            ("Edit", 1001) => (field, kind) = (h, Some(Kind::Save)),
            ("ComboBox", 1136) => combo = h,
            ("ComboBox", 1148) => {}
            ("ComboBox", _) if inside(h, "FloatNotifySink") => { if children(h).is_empty() { if combo != 0 { return None; } combo = h; } }
            ("Static", 1090) => label = text(h)?.replace('&', ""),
            // Something the program has added, such as the encoding in Notepad: only Windows' window can show that.
            ("Button" | "ComboBox" | "Edit" | "SysListView32" | "RichEdit20W" | "RICHEDIT50W", _) => return None,
            _ => {}
        }
    }
    let (kind, at) = (kind?, at?);
    if accept == 0 || !view { return None; }
    let mut types = vec![];
    if combo != 0 { for i in 0..send(combo, 0x146, 0, 0)?.clamp(0, 500) as usize { let mut b = vec![0u16; send(combo, 0x149, i, 0)?.max(0) as usize + 1]; send(combo, 0x148, i, b.as_mut_ptr() as isize)?; types.push(narrow(&b)); } }
    let kind_at = if combo != 0 { send(combo, 0x147, 0, 0)?.max(0) as usize } else { 0 };
    if label.is_empty() { label = "File name:".into(); }
    Some(Ask { dlg, kind, field, combo, accept, at: place(&at), name: text(field)?, types, kind_at, title: text(dlg)?, button: text(accept)?.replace('&', ""), label, edit: 0, list: 0, ok: 0, cancel: 0, waiting: None, question: false, before: vec![], back: owner(dlg) })
}
/// "Address: C:\Users" as a place. Known folders only show their name there.
fn place(address: &str) -> String {
    let a = address.split_once(": ").map_or(address, |a| a.1).trim();
    if a.contains('\\') && Path::new(a).is_dir() { return a.into(); }
    let known = |s: &str| Pidl::parse(s).and_then(|p| p.item());
    ["shell:Desktop", "shell:Personal", "shell:Downloads", "shell:My Pictures", "shell:My Music", "shell:My Video", "shell:Profile"].iter().filter_map(|s| known(s)).find(|i| i.name(0).as_deref() == Some(a)).and_then(|i| i.name(0x8005_8000)).unwrap_or(THIS_PC.into())
}

/// The patterns in "Pictures (*.jpg;*.png)". Empty: everything.
fn patterns(kind: &str) -> Vec<String> {
    let Some(p) = kind.rfind('(').and_then(|i| kind[i + 1..].split(')').next()) else { return vec![] };
    let v: Vec<String> = p.split([';', ',']).map(|p| p.trim().to_lowercase()).filter(|p| p.contains('*')).collect();
    if v.iter().any(|p| p == "*" || p == "*.*") { vec![] } else { v }
}
/// What was typed or selected: one name, or several in quotes.
fn names(t: &str) -> Vec<String> { let t = t.trim(); if t.matches('"').count() > 2 { t.split('"').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect() } else { let t = t.trim_matches('"').trim(); if t.is_empty() { vec![] } else { vec![t.into()] } } }

impl Ask {
    /// Whether it is shown in the list.
    pub fn fits(&self) -> impl Fn(&folder::Item) -> bool {
        let (kind, p) = (self.kind, self.types.get(self.kind_at).map_or(vec![], |t| patterns(t)));
        move |i| i.dir || kind != Kind::Folder && (i.pidl.is_some() || p.is_empty() || p.iter().any(|p| folder::matches(&i.name, p)))
    }
    pub unsafe fn choose_type(&mut self, i: usize) {
        self.kind_at = i;
        let up = parent(self.combo);
        send(self.combo, 0x14E, i, 0);
        for code in [9, 1] { send(up, 0x111, code << 16 | id(self.combo) as usize & 0xFFFF, self.combo); }
        // Windows changes ".txt" to ".html" with the type.
        if self.kind == Kind::Save {
            let now = crate::get_text(self.edit);
            if let (Some(e), Some(p)) = (Path::new(&now).extension().map(|e| e.len()), patterns(&self.types[i]).first().and_then(|p| p.strip_prefix("*.")).filter(|p| !p.contains(['*', '?']))) { SetWindowTextW(self.edit, wide(&format!("{}{p}", &now[..now.len() - e])).as_ptr()); }
        }
    }
    /// The name follows what is selected in the list.
    pub unsafe fn selected(&self, files: &[&folder::Item], found: bool) {
        // What was found further down needs its whole path.
        let v: Vec<String> = files.iter().filter(|i| i.dir == (self.kind == Kind::Folder)).map(|i| if found { i.path() } else { i.name.clone() }).collect();
        let t = match &v[..] { [] if self.kind == Kind::Folder => String::new(), [] => return, [one] => one.clone(), _ if self.kind != Kind::Open => return, _ => v.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(" ") };
        if crate::get_text(self.edit) != t { SetWindowTextW(self.edit, wide(&t).as_ptr()); }
    }
    /// Hands the choice over. Returns a folder to go to instead, if that is what was typed.
    pub unsafe fn accept(&mut self, here: &str) -> Option<String> {
        if self.waiting.is_some() { return None; }
        let typed = names(&crate::get_text(self.edit));
        let full: Vec<String> = typed.iter().map(|n| folder::tidy(n, here)).collect();
        let is_dir = |p: &String| p.starts_with("::") || Path::new(p).is_dir();
        let give = match (self.kind, &full[..]) {
            (Kind::Folder, []) if crate::real(here) => here.to_string(),
            (Kind::Folder, [one]) if is_dir(one) => one.clone(),
            (Kind::Folder, [_]) => { crate::say(app().h, "This folder was not found."); return None; }
            (_, []) => return None,
            (_, [one]) if is_dir(one) => return Some(one.clone()),
            (_, [_]) if !crate::real(here) && !typed[0].contains('\\') => { crate::say(app().h, "Files here have no place on a disk. Choose another folder."); return None; }
            (_, [one]) => one.clone(),
            (Kind::Open, all) => all.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(" "),
            _ => return None,
        };
        if send(self.field, 0xC, 0, wide(&give).as_ptr() as isize).is_none() { self.give_up(); return None; }
        self.before = boxes(self.dlg);
        PostMessageW(self.accept, 0xF5, 0, 0); // a click: telling the window "OK" only goes to the folder above the chosen one
        self.wait();
        None
    }
    unsafe fn wait(&mut self) { self.waiting = Some(Instant::now()); SetTimer(app().h, TICK, 30, null_mut()); }
    pub unsafe fn cancel(&mut self) { PostMessageW(self.dlg, 0x111, 2, 0); if self.waiting.is_none() { self.wait(); } }
    /// Back to the window from Windows.
    pub unsafe fn give_up(&mut self) {
        show(self.dlg, 5);
        to_front(self.dlg);
        DestroyWindow(app().h);
    }
    /// Now and then: is the program's window gone, or does it ask something, such as whether to replace a file?
    pub unsafe fn tick(&mut self) {
        let h = app().h;
        if !exists(self.dlg) {
            let o = self.back;
            if exists(o) { to_front(o); }
            DestroyWindow(h);
            return;
        }
        if visible(self.dlg) { show(self.dlg, 0); if self.waiting.is_none() { to_front(h); } } // it can show itself again while it opens
        let Some(since) = self.waiting else { return };
        if let Some(ask) = boxes(self.dlg).into_iter().find(|b| *b != self.dlg && !self.before.contains(b)) {
            if !self.question { self.question = true; ShowWindow(h, 0); to_front(ask); }
            self.waiting = Some(Instant::now());
        } else if self.question {
            if since.elapsed() > Duration::from_millis(400) { (self.question, self.waiting) = (false, None); SetTimer(h, TICK, 300, null_mut()); ShowWindow(h, 5); to_front(h); }
        } else if since.elapsed() > Duration::from_secs(6) { self.give_up(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn understands_types_and_names() {
        assert_eq!(patterns("Pictures (*.JPG;*.png)"), ["*.jpg", "*.png"]);
        for all in ["All files (*.*)", "All", "Text (plain)", "Any (*)"] { assert!(patterns(all).is_empty(), "{all}"); }
        assert_eq!(names(r#" "a b.txt" "c.txt" "#), ["a b.txt", "c.txt"]);
        assert_eq!((names("a b.txt"), names("\"a b.txt\""), names(" ")), (vec!["a b.txt".to_string()], vec!["a b.txt".to_string()], vec![]));
        unsafe { OleInitialize(null_mut()); }
        let w = std::env::var("SystemRoot").unwrap();
        assert_eq!((place(&format!("Address: {w}")), place("Address: no such place")), (w, THIS_PC.to_string()));
        let desktop = Pidl::parse("shell:Desktop").unwrap().item().unwrap();
        assert_eq!(place(&format!("Address: {}", desktop.name(0).unwrap())), desktop.name(0x8005_8000).unwrap());
    }
}
