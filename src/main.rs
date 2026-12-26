#![windows_subsystem = "windows"]
// Desk Files: a file manager for Windows. This file is the window; view.rs draws the list, folder.rs reads folders and
// shell.rs asks Windows to do the actual copying, moving and deleting.
mod answer; mod draw; mod fast; mod folder; mod picker; mod replace; mod shell; mod takeover; mod unpack; mod view; mod win;

use draw::*;
use folder::{crumbs, Item};
use shell::{Com, Pidl, Place, THIS_PC};
use std::{collections::HashSet, ptr::{null, null_mut}, sync::atomic::{AtomicIsize, AtomicUsize, Ordering::Relaxed}, time::Instant};
use win::*;

const NAME: &str = "Desk Files";
const SETTINGS: &str = r"Software\DeskFiles";
const BTN: usize = 10; const LIST: usize = 40; const SIDE: usize = 41; const ADDR: usize = 42; const FIND: usize = 43;
const WM_LOADED: u32 = 0x8001; pub const WM_IMAGE: u32 = 0x8002; const WM_FOUND: u32 = 0x8003; const WM_SIDE: u32 = 0x8004; const WM_CHANGED: u32 = 0x8005; const WM_SEL: u32 = 0x8006; pub const WM_RENAME: u32 = 0x8007; const WM_DONE: u32 = 0x8008;
const HOVER: usize = 1; const RELOAD: usize = 2; const LOOK: usize = 3; const ANSWER: usize = 4;
const BACK: usize = 0; const FORWARD: usize = 1; const UP: usize = 2; const REFRESH: usize = 3; const NEW: usize = 4; const CUT: usize = 5; const COPY: usize = 6; const PASTE: usize = 7; const RENAME: usize = 8; const DELETE: usize = 9; const VIEW: usize = 10; const MORE: usize = 11;
const BUTTONS: [(&str, u16, &str); 12] = [
    ("Back", 0xE72B, "Alt+Left"), ("Forward", 0xE72A, "Alt+Right"), ("Up", 0xE74A, "Alt+Up"), ("Refresh", 0xE72C, "F5"), ("New", 0xE710, "Ctrl+Shift+N for a folder"), ("Cut", 0xE8C6, "Ctrl+X"),
    ("Copy", 0xE8C8, "Ctrl+C"), ("Paste", 0xE77F, "Ctrl+V"), ("Rename", 0xE8AC, "F2"), ("Delete", 0xE74D, "Del"), ("Pictures", 0xE8A9, "Ctrl+Shift+2, back with Ctrl+Shift+6"), ("More", 0xE712, "Tabs, sorting and settings")];

pub struct Tab { pub loc: String, title: String, back: Vec<String>, forward: Vec<String> }
/// A line of the sidebar. Without a place it is a heading.
struct Spot { name: String, loc: String, glyph: u16, pinned: bool, free: u64, total: u64 }
#[derive(Clone, Copy, PartialEq)] enum Hit { None, Tab(usize), Close(usize), Plus, Crumb(usize), Address, Find }

pub struct App {
    pub h: H, pub theme: Theme, pub dpi: i32, pub list: H, side: H, addr: H, find: H, tip: H, btn: [H; 12],
    pub font: H, bold: H, pub small: H, glyph: H, tiny: H, pub card: H, plain: H,
    pub tabs: Vec<Tab>, pub tab: usize, pub items: Vec<Item>, pub rows: Vec<u32>, pub error: Option<String>, pub busy: bool, pub deep: bool, pub find_text: String,
    pub sort: usize, pub down: bool, pub grid: bool, hidden: bool, pub cols: [i32; 4], pub pics: view::Pictures, pub cut: HashSet<String>, undo: Vec<Vec<(String, String)>>, pub dragging: bool, pub boxed: Option<(POINT, POINT)>, pub drop_row: Option<usize>,
    pick: Vec<String>, pub new: Option<(Instant, HashSet<String>, bool)>, fresh: bool, stale: bool, took: u32, stamp: u64, room: (u64, u64), sel: (usize, u64, bool), sel_asked: bool, watch: u32, last: H, pub quiet: bool, pub naming: bool,
    pins: Vec<String>, spots: Vec<Spot>, side_at: usize, side_hot: Option<usize>, crumbs: Vec<(RECT, String, String)>, pub ask: Option<picker::Ask>, hot: H, over: Hit, pub keys: bool,
}

static APP: AtomicIsize = AtomicIsize::new(0);
/// The one window's state. Only the window's own thread calls this.
#[allow(clippy::mut_from_ref)]
pub fn app() -> &'static mut App { unsafe { &mut *(APP.load(Relaxed) as *mut App) } }
/// Counts places visited, so that answers for an earlier place are thrown away.
static TURN: AtomicUsize = AtomicUsize::new(0);

pub fn px(v: i32) -> i32 { v * app().dpi / 96 }
/// A folder on a disk or a share, where files can be made and pasted.
pub fn real(loc: &str) -> bool { !loc.starts_with("::") }

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));
    unsafe {
        if let Some(f) = late!("user32.dll", SetProcessDpiAwarenessContext(isize) -> i32) { f(-4); }
        if has("--restore") { replace::turn_off(); return; }
        if has("--replace") {
            let r = replace::turn_on();
            if let Err(e) = &r { if !has("--quiet") { say(0, e); } }
            std::process::exit(r.is_err() as i32);
        }
        if has("--watch") { takeover::run(); return; }
        if has("--pick") {
            OleInitialize(null_mut());
            // The helper shows the window from Windows again if this does not end well.
            let Some(ask) = args.last().and_then(|a| a.parse().ok()).and_then(|h| picker::read(h)) else { std::process::exit(3) };
            return run(ask.at.clone(), None, Some(ask));
        }
        takeover::ensure();
        OleInitialize(null_mut());
        // "--select <file>" or Explorer's own "/select,<file>" opens the folder with that file selected.
        let all = args.join(" ");
        let select = all.strip_prefix("--select ").or(all.strip_prefix("/select,")).map(|p| folder::tidy(p, THIS_PC));
        let loc = select.as_ref().and_then(|p| folder::parent(p)).or_else(|| args.first().filter(|a| !a.starts_with("--")).map(|_| folder::tidy(&all, THIS_PC)).filter(|p| !p.is_empty())).unwrap_or(THIS_PC.into());
        run(loc, select, None);
    }
}

pub fn say(h: H, t: &str) { unsafe { MessageBoxW(h, wide(t).as_ptr(), wide(NAME).as_ptr(), 0x30); } }

unsafe fn run(loc: String, select: Option<String>, ask: Option<picker::Ask>) {
    InitCommonControlsEx(&[8, 0x1 | 0x4]);
    if let Some(f) = late_ordinal("uxtheme.dll", 135) { std::mem::transmute::<Ptr, unsafe extern "system" fn(i32) -> i32>(f)(1); }
    let busy = shell::busy();
    let inst = GetModuleHandleW(null());
    let c = WNDCLASS { style: 0, wndproc: proc, cls: 0, wnd: 0, inst, icon: LoadIconW(inst, 1), cursor: LoadCursorW(0, 32512), back: 0, menu: null(), name: wide("DeskFiles").leak().as_ptr() };
    let other = FindWindowW(c.name, null());
    RegisterClassW(&c);

    let set = Key::open(HKCU, SETTINGS, false);
    let num = |n: &str| set.as_ref().and_then(|k| k.number(n));
    let ints = |n: &str| set.as_ref().and_then(|k| k.raw(n)).map(|v| v.1.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>()).unwrap_or_default();
    // Hidden files start out as they are in File Explorer.
    let explorer = Key::open(HKCU, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", false).and_then(|k| k.number("Hidden")) == Some(1);
    let cols = <[i32; 4]>::try_from(ints("Columns")).ok().filter(|c| c.iter().all(|w| (40..2000).contains(w))).unwrap_or(view::COLUMNS);
    let a = Box::leak(Box::new(App {
        h: 0, theme: Theme::now(), dpi: GetDpiForSystem() as i32, list: 0, side: 0, addr: 0, find: 0, tip: 0, btn: [0; 12], font: 0, bold: 0, small: 0, glyph: 0, tiny: 0, card: 0, plain: 0,
        tabs: vec![Tab::new(loc)], tab: 0, items: vec![], rows: vec![], error: None, busy: false, deep: false, find_text: String::new(),
        sort: num("Sort").unwrap_or(0).min(3) as usize, down: num("Down") == Some(1), grid: num("Grid") == Some(1), hidden: num("Hidden").map_or(explorer, |v| v == 1), cols,
        pics: Default::default(), cut: HashSet::new(), undo: vec![], dragging: false, boxed: None, drop_row: None, pick: select.into_iter().collect(), new: None, fresh: true, stale: false, took: 0, stamp: 0, room: (0, 0), sel: (0, 0, false), sel_asked: false, watch: 0, last: 0, quiet: false, naming: false,
        pins: set.as_ref().and_then(|k| k.text("Pinned")).map(|p| p.split('|').filter(|p| !p.is_empty()).map(String::from).collect()).unwrap_or_default(),
        spots: vec![], side_at: usize::MAX, side_hot: None, crumbs: vec![], ask, hot: 0, over: Hit::None, keys: false,
    }));
    APP.store(a as *mut App as isize, Relaxed);
    let h = CreateWindowExW(0, c.name, wide(NAME).as_ptr(), 0x02CF_0000, -0x8000_0000, 0, px(1120), px(720), 0, 0, inst, null_mut());
    if h == 0 { say(0, "The window could not be opened."); return; }

    // Back where it was, as long as that place is still on a screen. A second window goes beside the first.
    let mut show = 1;
    if let Some(ask) = &a.ask {
        // Over the program that asked
        let (mut o, mut c) = (RECT::default(), RECT::default());
        if ask.back == 0 || GetWindowRect(ask.back, &mut o) == 0 || o.r - o.l < px(300) { GetWindowRect(ask.dlg, &mut o); }
        let (w, hh) = (px(980), px(640));
        c.l = (o.l + o.r - w) / 2; c.t = ((o.t + o.b - hh) / 2).max(0);
        SetWindowPos(h, 0, c.l, c.t, w, hh, 0x14);
        SetTimer(h, picker::TICK, 100, null_mut());
    } else if let [l, t, r, b, s] = ints("Window")[..] {
        let n = if other != 0 { px(28) } else { 0 };
        let p = WINDOWPLACEMENT { len: 44, rc: RECT { l: l + n, t: t + n, r: r + n, b: b + n }, ..Default::default() };
        if r - l >= 300 && b - t >= 200 && MonitorFromRect(&p.rc, 0) != 0 { SetWindowPlacement(h, &p); if s == 3 { show = 3; } }
    }
    drop(set);
    spots();
    load(true);
    SetTimer(h, LOOK, 1000, null_mut());
    ShowWindow(h, show);
    if a.ask.is_some() { takeover::to_front(h); } else { SetForegroundWindow(h); }
    SetFocus(match &a.ask { Some(k) if k.kind == picker::Kind::Save => { let n = get_text(k.edit); let stem = n.rfind('.').map_or(n.as_str(), |i| &n[..i]).encode_utf16().count(); SendMessageW(k.edit, 0xB1, 0, stem as isize); k.edit } _ => a.list });
    if a.ask.is_none() && a.pick.is_empty() && real(&here().loc) { answer::start(h, &here().loc); SetTimer(h, ANSWER, 10_000, null_mut()); }

    let mut m = MSG::default();
    while GetMessageW(&mut m, 0, 0, 0) > 0 {
        if matches!(m.msg, 0x100 | 0x104) && shortcut(m.w as i32, m.hwnd) { continue; }
        if IsDialogMessageW(h, &mut m) != 0 { continue; }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    if let Some(f) = late!("ole32.dll", OleFlushClipboard() -> i32) { f(); } // what was copied can still be pasted afterwards
    busy.finish();
}

impl Tab { fn new(loc: String) -> Tab { Tab { title: crumbs(&loc, "").pop().map(|c| c.0).unwrap_or_default(), loc, back: vec![], forward: vec![] } } }
fn here() -> &'static mut Tab { let a = app(); &mut a.tabs[a.tab] }

// ---- going to places

struct Loaded { turn: usize, items: Result<Vec<Item>, String>, title: String, room: (u64, u64), took: u32, stamp: u64, id: Option<Pidl> }

/// Reads the open place on another thread, so that a slow network drive never freezes the window.
/// `fresh` is a new place; otherwise the selection and the scroll position stay.
unsafe fn load(fresh: bool) {
    let a = app();
    let turn = TURN.fetch_add(1, Relaxed) + 1;
    KillTimer(a.h, RELOAD);
    (a.busy, a.fresh, a.stale) = (true, a.fresh && a.busy || fresh, false);
    if fresh {
        (a.deep, a.find_text, a.error, a.new) = (false, String::new(), None, None);
        shell::unwatch(std::mem::take(&mut a.watch));
        SetWindowTextW(a.find, wide("").as_ptr());
        ShowWindow(a.addr, 0);
        label();
        side_select();
    }
    let (h, loc, hidden, by, down) = (a.h, here().loc.clone(), a.hidden, a.sort, a.down);
    std::thread::spawn(move || {
        OleInitialize(null_mut());
        let start = Instant::now();
        let stamp = changed(&loc);
        let items = folder::read(&loc, hidden).map(|mut v| { folder::sort(&mut v, by, down); v });
        let took = start.elapsed().as_millis() as u32;
        let last = crumbs(&loc, "").pop().map(|c| c.0).unwrap_or_default();
        let title = if last.is_empty() || last.ends_with(':') { shell::title(&loc).unwrap_or(last) } else { last };
        let l = Box::new(Loaded { turn, items, title, room: if real(&loc) { shell::space(&loc) } else { (0, 0) }, took, stamp, id: Pidl::parse(&loc) });
        PostMessageW(h, WM_LOADED, 0, Box::into_raw(l) as isize);
    });
    InvalidateRect(a.h, null(), 0);
}

/// When something was last added to, removed from or renamed in a folder. 0 for places where asking could take long.
fn changed(loc: &str) -> u64 {
    use std::os::windows::fs::MetadataExt;
    if !real(loc) || loc.starts_with(r"\\") || unsafe { late!("kernel32.dll", GetDriveTypeW(*const u16) -> u32).map_or(4, |f| f(wide(&loc.chars().take(3).collect::<String>()).as_ptr())) } == 4 { return 0; }
    std::fs::metadata(loc).map_or(0, |m| m.last_write_time())
}
/// Windows tells us about changes, but sometimes late or not at all when another program made them. So the open folder's own
/// date is looked at too, once a second while the window can be seen. Keeping the folder open instead would lock it.
unsafe fn look() { let a = app(); if !a.busy && !a.stale && !a.deep && !a.naming && !a.dragging && IsIconic(a.h) == 0 && changed(&here().loc) != a.stamp { load(false); } }

/// Reads the folder again in a moment, to show the result of a command.
unsafe fn soon() { let a = app(); if !a.deep { a.stale = true; SetTimer(a.h, RELOAD, 150, null_mut()); } }

unsafe fn loaded(l: Loaded) {
    let a = app();
    if l.turn != TURN.load(Relaxed) { return; }
    let fresh = std::mem::take(&mut a.fresh);
    let mut pick = std::mem::take(&mut a.pick);
    let had = a.items.len();
    let asked = !pick.is_empty();
    if !fresh { pick.extend(view::selected().iter().map(|i| a.items[*i].path())); }
    (a.busy, a.took, a.room, a.stamp) = (false, l.took, l.room, l.stamp);
    match l.items { Ok(v) => { a.items = v; a.error = None; } Err(e) => { a.items = vec![]; a.error = Some(e); } }
    here().title = l.title;
    if fresh { a.pics.clear(false); view::titles(); if let Some(p) = &l.id { a.watch = shell::watch(a.h, WM_CHANGED, p); } }
    // After "New folder" or a paste, what has appeared is selected.
    let mut rename = false;
    if let Some((since, old, edit)) = a.new.take() {
        let more: Vec<String> = a.items.iter().map(|i| i.path()).filter(|p| !old.contains(p)).collect();
        // Once, and not at all in another folder or after the user has selected something: see `load` and `view::notify`.
        // Changing the selection at any other time could make the next command hit the wrong files.
        if !more.is_empty() { rename = edit; pick = more; }
        else if since.elapsed().as_secs() < 5 { a.new = Some((since, old, edit)); }
    }
    filter(fresh || had == 0, &pick);
    if let Some(r) = view::first_selected().filter(|_| asked) { SendMessageW(a.list, 0x1013, r, 0); }
    label();
    if rename { SetFocus(a.list); start_rename(); }
}

/// Another program wants a file here selected: "Show in folder".
pub unsafe fn asked_to_select(item: Ptr, only: bool) {
    let Some(p) = Pidl::parse(&here().loc).and_then(|f| f.child(item)).and_then(|p| p.item()).and_then(|i| i.name(0x8002_8000)) else { return };
    ask_select(p, only);
}
unsafe fn ask_select(p: String, only: bool) {
    let a = app();
    if only { a.pick.clear(); view::state(usize::MAX, 0, 3); }
    a.pick.push(p);
    if !a.busy { load(false); }
}

/// Applies the search box to what is in the folder.
unsafe fn filter(fresh: bool, pick: &[String]) {
    let a = app();
    let f = if a.deep { "" } else { a.find_text.as_str() };
    let fits = a.ask.as_ref().map(|k| k.fits());
    a.rows = a.items.iter().enumerate().filter(|(_, i)| fits.as_ref().is_none_or(|k| k(i))).filter(|(_, i)| f.is_empty() || folder::matches(&i.name, f)).map(|(n, _)| n as u32).collect();
    view::show(fresh, pick);
    selection_changed();
}

/// The buttons, the title and the address follow the place.
unsafe fn label() {
    let a = app();
    let t = here();
    SetWindowTextW(a.h, wide(&match &a.ask { Some(k) => format!("{} - {NAME}", k.title), None => format!("{} - {NAME}", t.title) }).as_ptr());
    let (some, one, disk) = (a.sel.0 > 0, a.sel.0 == 1, real(&t.loc));
    let bin = t.loc == shell::RECYCLE_BIN;
    for (b, on) in [(BACK, !t.back.is_empty()), (FORWARD, !t.forward.is_empty()), (UP, folder::parent(&t.loc).is_some()), (NEW, disk && a.error.is_none()), (CUT, some && !a.sel.2), (COPY, some), (PASTE, disk && a.error.is_none()), (RENAME, one && !bin), (DELETE, some && !a.sel.2)] {
        if (GetWindowLongPtrW(a.btn[b], -16) & 0x0800_0000 == 0) != on { if !on && GetFocus() == a.btn[b] { SetFocus(a.list); } EnableWindow(a.btn[b], on as i32); InvalidateRect(a.btn[b], null(), 0); }
    }
    InvalidateRect(a.h, null(), 0);
}

unsafe fn go(loc: &str) {
    let t = here();
    if t.loc == loc { return load(false); }
    let old = std::mem::replace(&mut t.loc, loc.into());
    leave(&old);
    t.back.push(old);
    t.forward.clear();
    enter();
}
unsafe fn enter() { here().title = crumbs(&here().loc, &here().title).pop().map(|c| c.0).unwrap_or_default(); load(true); }
/// Going up selects the folder you came from.
fn leave(old: &str) { let a = app(); a.pick.clear(); if folder::parent(old).as_deref() == Some(&here().loc) { a.pick.push(old.into()); } }
unsafe fn step(back: bool) {
    let t = here();
    let Some(to) = (if back { t.back.pop() } else { t.forward.pop() }) else { return };
    let old = std::mem::replace(&mut t.loc, to);
    leave(&old);
    if back { t.forward.push(old); } else { t.back.push(old); }
    enter();
}
unsafe fn up() { if let Some(p) = folder::parent(&here().loc) { go(&p); } }

pub unsafe fn new_tab(loc: &str, front: bool) {
    let a = app();
    a.tabs.insert(a.tab + 1, Tab::new(loc.into()));
    if front { a.tab += 1; load(true); }
    layout();
}
unsafe fn close_tab(i: usize) {
    let a = app();
    if a.tabs.len() == 1 { DestroyWindow(a.h); return; }
    a.tabs.remove(i);
    let was = a.tab;
    if a.tab > i || a.tab == a.tabs.len() { a.tab -= 1; }
    if was == i { load(true); }
    layout();
}
unsafe fn show_tab(i: usize) { let a = app(); if i < a.tabs.len() && i != a.tab { a.tab = i; load(true); } }

/// Where the typed text leads: a folder opens here, a file opens in its program.
unsafe fn typed() {
    let a = app();
    let s = get_text(a.addr);
    if s.trim().is_empty() { return; }
    let p = folder::tidy(&s, &here().loc);
    ShowWindow(a.addr, 0);
    SetFocus(a.list);
    if std::path::Path::new(&p).is_file() { run_file(&p); return; }
    // "shell:downloads" and the like have a real place behind them.
    let p = if p.to_lowercase().starts_with("shell:") { Pidl::parse(&p).and_then(|p| p.item()).and_then(|i| i.name(0x8002_8000)).unwrap_or(p) } else { p };
    go(&p);
}
unsafe fn edit_address() {
    let a = app();
    let t = here();
    SetWindowTextW(a.addr, wide(if real(&t.loc) { &t.loc } else { &t.title }).as_ptr());
    ShowWindow(a.addr, 5);
    SetFocus(a.addr);
    SendMessageW(a.addr, 0xB1, 0, -1);
}

unsafe fn search_below() {
    let a = app();
    let f = a.find_text.clone();
    let loc = here().loc.clone();
    if f.is_empty() { return; }
    if !real(&loc) || a.error.is_some() { SetFocus(a.list); return; }
    let turn = TURN.fetch_add(1, Relaxed) + 1;
    (a.deep, a.busy, a.items, a.rows) = (true, true, vec![], vec![]);
    view::titles();
    view::show(true, &[]);
    selection_changed();
    let (h, hidden) = (a.h, a.hidden);
    std::thread::spawn(move || {
        let top = folder::join(&loc, "");
        let send = |v: Vec<Item>, end: usize| unsafe { PostMessageW(h, WM_FOUND, end, Box::into_raw(Box::new((turn, v))) as isize); };
        folder::search(&loc, &f, hidden, &TURN, turn, |mut v| { for i in &mut v { i.note = match i.at.strip_prefix(top.as_str()) { Some(n) => n.into(), None => ".".into() }; } send(v, 0) });
        send(vec![], 1);
    });
}
unsafe fn found(turn: usize, v: Vec<Item>, end: bool) {
    let a = app();
    if turn != TURN.load(Relaxed) { return; }
    let first = a.items.is_empty();
    a.items.extend(v);
    a.rows = (0..a.items.len() as u32).collect();
    if end { a.busy = false; }
    SendMessageW(a.list, 0x102F, a.rows.len(), 2);
    if !a.grid { view::fit(a.list); }
    if first && !a.rows.is_empty() { view::state(0, 1, 1); }
    InvalidateRect(a.list, null(), 0);
    InvalidateRect(a.h, null(), 0);
}

pub unsafe fn sort_by(col: usize) {
    let a = app();
    // Dates and sizes are mostly wanted newest and largest first.
    if a.sort == col { a.down = !a.down; } else { a.sort = col; a.down = col == 1 || col == 3; }
    let pick: Vec<String> = view::selected().iter().map(|i| a.items[*i].path()).collect();
    folder::sort(&mut a.items, a.sort, a.down);
    filter(false, &pick);
    InvalidateRect(SendMessageW(a.list, 0x101F, 0, 0), null(), 0);
}

// ---- doing things with files

/// The selected files as one thing the shell can work with.
pub fn selection() -> Option<Com> { let a = app(); shell::group(&view::selected().iter().filter_map(|i| a.items[*i].id()).collect::<Vec<_>>()) }
fn folder_item() -> Option<Com> { Pidl::parse(&here().loc)?.item() }

pub fn selection_changed() { let a = app(); if !std::mem::replace(&mut a.sel_asked, true) { unsafe { PostMessageW(a.h, WM_SEL, 0, 0); } } }

/// Whatever appears in the folder next gets selected.
pub fn expect_new(edit: bool) { let a = app(); a.new = Some((Instant::now(), a.items.iter().map(|i| i.path()).collect(), edit)); }

unsafe fn run_file(p: &str) {
    let (f, d) = (wide(p), wide(&folder::parent(p).filter(|d| real(d)).unwrap_or_default()));
    let mut i: SHELLEXECUTEINFO = std::mem::zeroed();
    (i.size, i.hwnd, i.file, i.dir, i.show) = (size_of::<SHELLEXECUTEINFO>() as u32, app().h, f.as_ptr(), d.as_ptr(), 1);
    ShellExecuteExW(&mut i); // Windows itself says what went wrong
}
unsafe fn run_program(file: &str, params: &str, dir: &str) -> bool {
    let (f, p, d) = (wide(file), wide(params), wide(dir));
    let mut i: SHELLEXECUTEINFO = std::mem::zeroed();
    (i.size, i.mask, i.hwnd, i.file, i.params, i.dir, i.show) = (size_of::<SHELLEXECUTEINFO>() as u32, 0x400, app().h, f.as_ptr(), p.as_ptr(), d.as_ptr(), 1);
    ShellExecuteExW(&mut i) != 0
}
unsafe fn new_window(loc: &str) { if let Ok(me) = std::env::current_exe() { run_program(&me.display().to_string(), &format!("\"{loc}\""), ""); } }

/// Whether Windows itself would open this archive, in File Explorer. Then it is shown here.
unsafe fn archive(ext: &str) -> bool {
    if !matches!(ext, ".zip" | ".cab") { return false; }
    let (mut b, mut n) = ([0u16; 512], 512);
    late!("shlwapi.dll", AssocQueryStringW(u32, u32, *const u16, *const u16, *mut u16, *mut u32) -> i32).is_some_and(|f| f(0, 2, wide(ext).as_ptr(), null(), b.as_mut_ptr(), &mut n) != 0 || narrow(&b).to_lowercase().ends_with("explorer.exe"))
}

pub unsafe fn open_selected() {
    let a = app();
    let sel = view::selected();
    if let Some(k) = &a.ask {
        // Folders are opened, files are the answer.
        if let [one] = sel[..] { let i = &a.items[one]; if i.dir { let p = i.path(); go(&p); if k.kind == picker::Kind::Folder { SetWindowTextW(k.edit, wide("").as_ptr()); } return; } }
        return picked();
    }
    if sel.len() > 15 { say(a.h, "Too many files are selected to open them all at once. Select 15 or fewer."); return; }
    let (mut folders, mut files) = (vec![], vec![]);
    for i in sel {
        let i = &a.items[i];
        let p = i.path();
        if i.dir || archive(&i.ext()) { folders.push(p); continue; }
        if i.pidl.is_some() { if here().loc != shell::RECYCLE_BIN { files.push((p, i.id())); } continue; }
        // A shortcut to a folder opens that folder here.
        match (i.ext() == ".lnk").then(|| shell::link(&p)).flatten().filter(|t| t.starts_with("::") || std::path::Path::new(t).is_dir()) { Some(t) => folders.push(t), None => files.push((p, None)) }
    }
    for (p, id) in files { match id.and_then(|i| shell::group(&[i])) { Some(g) => { shell::open_default(&g, a.h); } None => run_file(&p) } }
    for f in folders.iter().skip(1) { new_tab(f, false); }
    if let Some(f) = folders.first() { go(f); }
}

/// With a folder selected and no name typed, the button opens the folder, as in Windows.
unsafe fn picked_or_open() {
    let a = app();
    if a.ask.as_ref().is_some_and(|k| k.kind != picker::Kind::Folder && get_text(k.edit).trim().is_empty()) { open_selected(); } else { picked(); }
}
/// The button at the bottom when another program asks for a file.
unsafe fn picked() {
    let (Some(k), at) = (&mut app().ask, here().loc.clone()) else { return };
    if let Some(folder) = k.accept(&at) { SetWindowTextW(k.edit, wide("").as_ptr()); go(&folder); }
}

unsafe fn command(b: usize) {
    let a = app();
    let shift = GetKeyState(0x10) < 0;
    match b {
        BACK => step(true), FORWARD => step(false), UP => up(),
        REFRESH => { if a.deep { search_below(); } else { load(false); } spots(); }
        NEW => { let r = below(a.btn[NEW]); match popup(&[(1, "Folder\tCtrl+Shift+N", 0), (2, "Text document", 0)], r) { 1 => make("New folder", true), 2 => make("New text document.txt", false), _ => {} } }
        CUT | COPY => if let Some(g) = selection() {
            if shell::verb(&g, a.h, if b == CUT { "cut" } else { "copy" }, false) { a.cut = if b == CUT { view::selected().iter().map(|i| a.items[*i].path()).collect() } else { HashSet::new() }; InvalidateRect(a.list, null(), 0); }
        },
        PASTE => if real(&here().loc) { if let Some(f) = folder_item() { expect_new(false); moving(a.cut.drain(), &here().loc); if !shell::paste(&here().loc) { shell::verb(&f, a.h, "paste", false); } soon(); } },
        RENAME => start_rename(),
        DELETE => if let Some(g) = selection() { shell::verb(&g, a.h, "delete", shift); soon(); },
        VIEW => { a.grid = !a.grid; a.pics.clear(true); let p: Vec<String> = view::selected().iter().map(|i| a.items[*i].path()).collect(); view::scale(); view::show(false, &p); name_view(); if let Some(r) = view::focused() { SendMessageW(a.list, 0x1013, r, 0); } }
        MORE => more(),
        _ => {}
    }
}
unsafe fn make(name: &str, dir: bool) { let a = app(); if let Some(p) = Pidl::parse(&here().loc).filter(|_| real(&here().loc)) { expect_new(true); if !shell::create(&p, a.h, name, dir) { a.new = None; } load(false); } }
unsafe fn start_rename() { let a = app(); if let Some(r) = view::first_selected().or_else(view::focused) { SetFocus(a.list); SendMessageW(a.list, 0x1076, r, 0); } }
/// By path: the list can have been read again since the name was typed.
unsafe fn rename(from: &str, to: &str) {
    let a = app();
    let (Some(i), to) = (a.items.iter().find(|i| i.path() == from), to.trim()) else { return };
    if to.is_empty() || to == i.name { return; }
    let now = folder::join(&i.at, to);
    if !i.id().is_some_and(|p| shell::rename(&p, a.h, to)) { return; }
    a.undo.push(vec![(from.into(), now.clone())]);
    a.pick = vec![now];
    if a.deep { search_below(); } else { load(false); }
}
/// Remembers files that are about to move to a folder, for undo.
pub fn moving(files: impl Iterator<Item = String>, to: &str) { app().undo.push(files.map(|f| { let t = folder::join(to, f.rsplit('\\').next().unwrap_or("")); (f, t) }).collect()); }
/// Takes the last rename or move back. Only files that are at the new place and no longer at the old one: a copy, a skipped
/// file or a name that is taken again is left alone, so this can never overwrite anything.
unsafe fn undo() {
    let a = app();
    while let Some(step) = a.undo.pop() {
        let step: Vec<_> = step.into_iter().filter(|(from, to)| std::fs::symlink_metadata(from).is_err() && std::fs::symlink_metadata(to).is_ok()).collect();
        if step.is_empty() { continue; }
        for (from, to) in &step { if let Err(e) = std::fs::rename(to, from) { say(a.h, &format!("This could not be undone:\n{to}\n\n{e}")); break; } }
        a.pick = step.into_iter().map(|s| s.0).collect();
        load(false);
        return;
    }
}
unsafe fn properties() { let a = app(); if let Some(g) = selection().or_else(folder_item) { shell::verb(&g, a.h, "properties", false); } }
unsafe fn terminal() {
    let d = here().loc.clone();
    // Windows Terminal if it is there, otherwise PowerShell.
    if real(&d) && !run_program("wt.exe", &format!("-d \"{}\"", d.trim_end_matches('\\').to_string() + if d.len() == 3 { "\\." } else { "" }), &d) { run_program("powershell.exe", "", &d); }
}
unsafe fn copy_text(s: &str) {
    let w = wide(s);
    if OpenClipboard(app().h) == 0 { return; }
    EmptyClipboard();
    let m = GlobalAlloc(2, w.len() * 2);
    let p = GlobalLock(m).cast::<u16>();
    if !p.is_null() { p.copy_from_nonoverlapping(w.as_ptr(), w.len()); GlobalUnlock(m); SetClipboardData(13, m); }
    CloseClipboard();
}
fn paths() -> String { let a = app(); let v: Vec<String> = view::selected().iter().map(|i| a.items[*i].path()).collect(); if v.is_empty() { here().loc.clone() } else { v.join("\r\n") } }

// ---- menus

unsafe fn below(h: H) -> POINT { let mut r = RECT::default(); GetWindowRect(h, &mut r); POINT { x: r.l, y: r.b + px(4) } }
/// Lines are (number, text, state): 8 is ticked, 1 is grey. Number 0 is a dividing line.
unsafe fn fill_menu(lines: &[(usize, &str, u32)]) -> H { let m = CreatePopupMenu(); for (id, t, s) in lines { AppendMenuW(m, if *id == 0 { 0x800 } else { *s }, *id, wide(t).as_ptr()); } m }
unsafe fn popup(lines: &[(usize, &str, u32)], at: POINT) -> usize { let m = fill_menu(lines); let id = TrackPopupMenu(m, 0x102, at.x, at.y, 0, app().h, null()); DestroyMenu(m); id as usize }

const SORTS: [&str; 4] = ["Sort by name", "Sort by date", "Sort by type", "Sort by size"];
unsafe fn more() {
    let a = app();
    let loc = here().loc.clone();
    let (disk, tick) = (real(&loc), |on: bool| if on { 8 } else { 0 });
    let grey = |on: bool| if on { 0 } else { 1 };
    let pinned = is_pinned(&loc);
    let mut l = vec![(1, "New tab\tCtrl+T", 0), (2, "New window\tCtrl+N", 0), (0, "", 0)];
    for (i, s) in SORTS.iter().enumerate() { l.push((10 + i, *s, tick(a.sort == i))); }
    l.extend([(0, "", 0), (3, "Show hidden files\tCtrl+H", tick(a.hidden)), (4, if pinned { UNPIN } else { PIN }, grey(loc != THIS_PC)), (5, "Open in Terminal", grey(disk)), (6, "Copy path", 0), (7, "Properties\tAlt+Enter", 0), (9, "Undo rename or move\tCtrl+Z", grey(!a.undo.is_empty())), (0, "", 0),
        (8, "Use Desk Files instead of File Explorer", tick(replace::is_on()))]);
    if a.ask.is_some() { l.push((14, "Use the window from Windows this time", 0)); }
    match popup(&l, below(a.btn[MORE])) {
        1 => new_tab(THIS_PC, true), 2 => new_window(&loc), 3 => toggle_hidden(), 4 => pin(&loc), 5 => terminal(), 6 => copy_text(&paths()), 7 => properties(), 9 => undo(),
        8 => if replace::is_on() { replace::turn_off(); } else if let Err(e) = replace::turn_on() { say(a.h, &e); },
        i @ 10..=13 => sort_by(i - 10),
        14 => if let Some(k) = &mut a.ask { k.give_up(); },
        _ => {}
    }
}
unsafe fn toggle_hidden() { let a = app(); a.hidden = !a.hidden; if a.deep { search_below(); } else { load(false); } }

unsafe fn context(mut at: POINT) {
    let a = app();
    let shift = GetKeyState(0x10) < 0;
    let sel = view::selected();
    if at.x == -1 { // from the keyboard
        let mut r = RECT::default();
        if let Some(f) = view::focused().filter(|_| !sel.is_empty()) { r.l = 1; SendMessageW(a.list, 0x100E, f, &mut r as *mut RECT as isize); } else { (r.l, r.b) = (px(20), px(60)); }
        at = POINT { x: r.l + px(20), y: r.b };
        ClientToScreen(a.list, &mut at);
    }
    let loc = here().loc.clone();
    if sel.is_empty() {
        let Some(f) = folder_item() else { return };
        let (tick, disk) = (|on: bool| if on { 8 } else { 0 }, if real(&loc) { 0 } else { 1 });
        let m = fill_menu(&[(1, "Pictures", tick(a.grid)), (2, "Refresh\tF5", 0), (0, "", 0), (3, "New folder\tCtrl+Shift+N", disk), (4, "Paste\tCtrl+V", disk), (5, "Open in Terminal", disk), (0, "", 0)]);
        let r = shell::menu(&f, true, a.h, at, m, shift);
        DestroyMenu(m);
        match r { Ok(1) => command(VIEW), Ok(2) => command(REFRESH), Ok(3) => make("New folder", true), Ok(4) => command(PASTE), Ok(5) => terminal(), Ok(_) => { expect_new(false); } Err(v) => { if v == "paste" { command(PASTE); } } }
        return;
    }
    let one = &a.items[sel[0]];
    let (dir, p) = (sel.len() == 1 && one.dir, one.path());
    let Some(g) = selection() else { return };
    let mut own = vec![];
    if dir { own.extend([(1, "Open in new tab", 0), (2, if is_pinned(&p) { UNPIN } else { PIN }, 0)]); }
    if a.deep && sel.len() == 1 { own.push((3, "Go to its folder", 0)); }
    let packed = real(&loc) && sel.iter().all(|i| !a.items[*i].dir && unpack::is_archive(&a.items[*i].name));
    if packed { own.push((5, "Extract here", 0)); }
    if real(&loc) { own.push((4, "Copy path", 0)); }
    if !own.is_empty() { own.push((0, "", 0)); }
    let m = fill_menu(&own);
    let r = shell::menu(&g, false, a.h, at, m, shift);
    DestroyMenu(m);
    match r {
        Ok(1) => new_tab(&p, false), Ok(2) => pin(&p), Ok(4) => copy_text(&paths()),
        Ok(3) => if let Some(f) = folder::parent(&p) { go(&f); a.pick = vec![p]; },
        Ok(5) => unpack::extract(a.h, sel.iter().map(|i| a.items[*i].path()).collect(), WM_DONE),
        Err(v) => match v.as_str() {
            "open" => if here().loc == shell::RECYCLE_BIN || !dir && one.pidl.is_some() { shell::open_default(&g, a.h); } else { open_selected(); },
            "opennewtab" => new_tab(&p, false), "opennewwindow" | "opennewprocess" => new_window(&p),
            "rename" => start_rename(), "cut" => command(CUT), "copy" => command(COPY), "delete" => command(DELETE),
            "paste" if shell::paste(&p) => {}
            "paste" => { if let Some(i) = one.id().and_then(|i| i.item()) { shell::verb(&i, a.h, "paste", false); } }
            _ => {}
        },
        _ => {}
    }
}

// ---- the sidebar

fn known(id: shell::GUID) -> Option<String> {
    unsafe {
        let mut s = null_mut();
        let ok = late!("shell32.dll", SHGetKnownFolderPath(*const shell::GUID, u32, H, *mut *mut u16) -> i32)?(&id, 0, 0, &mut s) >= 0;
        let t = from_ptr(s);
        CoTaskMemFree(s.cast());
        ok.then_some(t)
    }
}
/// Collects the lines on another thread: asking an unplugged network drive for its name can take a while.
unsafe fn spots() {
    // Places pinned in version 1.2 and before, when the sidebar had a list of its own.
    let old = std::mem::take(&mut app().pins);
    if !old.is_empty() { if let Some(k) = Key::create(HKCU, SETTINGS) { k.set_text("Pinned", ""); } }
    spots_after(old.into_iter().map(|p| (p, true)).collect());
}
/// Pins or unpins first.
unsafe fn spots_after(change: Vec<(String, bool)>) {
    let h = app().h;
    std::thread::spawn(move || {
        OleInitialize(null_mut());
        for (p, on) in change { shell::pin(&p, on); }
        let spot = |name: &str, loc: String, glyph: u16| Spot { name: name.into(), loc, glyph, pinned: false, free: 0, total: 0 };
        let mut v = vec![spot("This PC", THIS_PC.into(), 0xE7F4)];
        // Known folders can have been moved, for example to OneDrive, so Windows is asked where they are.
        let g = shell::GUID;
        let own: Vec<Spot> = [
            ("Desktop", 0xE8FC, g(0xB4BFCC3A, 0xDB2C, 0x424C, [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41])), ("Downloads", 0xE896, g(0x374DE290, 0x123F, 0x4565, [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B])),
            ("Documents", 0xE8A5, g(0xFDD39AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7])), ("Pictures", 0xE8B9, g(0x33E28130, 0x4E1E, 0x4676, [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB])),
            ("Music", 0xE8D6, g(0x4BD8D571, 0x6D19, 0x48D3, [0xBE, 0x97, 0x42, 0x22, 0x20, 0x08, 0x0E, 0x43])), ("Videos", 0xE8B2, g(0x18989B1D, 0x99B5, 0x455B, [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC]))]
            .into_iter().filter_map(|(n, i, id)| known(id).filter(|p| !p.is_empty()).map(|p| spot(n, p, i))).collect();
        v.push(spot("Quick access", String::new(), 0));
        let pins = shell::pinned();
        // Without a list from Windows, the usual folders.
        if pins.is_empty() { v.extend(own); } else {
            v.extend(pins.into_iter().map(|(n, p, _)| { let g = own.iter().find(|o| o.loc.eq_ignore_ascii_case(&p)).map_or(0xE8B7, |o| o.glyph); Spot { pinned: true, ..spot(&n, p, g) } }));
        }
        v.push(spot("Drives", String::new(), 0));
        let drives = late!("kernel32.dll", GetLogicalDrives() -> u32).map_or(0, |f| f());
        for l in (0..26).filter(|l| drives >> l & 1 != 0) {
            let p = format!("{}:\\", (b'A' + l) as char);
            let kind = late!("kernel32.dll", GetDriveTypeW(*const u16) -> u32).map_or(3, |f| f(wide(&p).as_ptr()));
            let (free, total) = shell::space(&p);
            v.push(Spot { free, total, ..spot(&shell::title(&p).unwrap_or(p.clone()), p, match kind { 2 => 0xE88E, 4 => 0xE968, 5 => 0xE958, _ => 0xEDA2 }) });
        }
        v.push(spot("Other places", String::new(), 0));
        v.push(spot("Network", shell::NETWORK.into(), 0xE968));
        v.push(spot("Recycle Bin", shell::RECYCLE_BIN.into(), 0xE74D));
        PostMessageW(h, WM_SIDE, 0, Box::into_raw(Box::new(v)) as isize);
    });
}
unsafe fn show_spots(v: Vec<Spot>) {
    let a = app();
    let top = SendMessageW(a.side, 0x18E, 0, 0);
    SendMessageW(a.side, 0xB, 0, 0);
    SendMessageW(a.side, 0x184, 0, 0);
    for s in &v { SendMessageW(a.side, 0x180, 0, wide(&if s.total > 0 { format!("{}, {} free", s.name, size(s.free as f64)) } else { s.name.clone() }).as_ptr() as isize); }
    a.spots = v;
    (a.side_at, a.side_hot) = (usize::MAX, None);
    side_select();
    SendMessageW(a.side, 0x197, top as usize, 0);
    SendMessageW(a.side, 0xB, 1, 0);
    InvalidateRect(a.side, null(), 1);
}
/// Marks the line of the open place, if it has one.
unsafe fn side_select() {
    let a = app();
    let at = a.spots.iter().position(|s| s.loc.eq_ignore_ascii_case(&here().loc)).unwrap_or(usize::MAX);
    if a.side_at != at { InvalidateRect(a.side, null(), 0); } // the list has already drawn the old line as it was
    a.side_at = at;
    SendMessageW(a.side, 0x186, at, 0);
}
unsafe fn side_chosen() {
    let a = app();
    let at = SendMessageW(a.side, 0x188, 0, 0);
    match a.spots.get(at as usize) { Some(s) if !s.loc.is_empty() => { if a.side_at != at as usize { let l = s.loc.clone(); go(&l); } } _ => { SendMessageW(a.side, 0x186, a.side_at, 0); } }
}
const PIN: &str = "Pin to Quick access"; const UNPIN: &str = "Unpin from Quick access";
fn is_pinned(loc: &str) -> bool { app().spots.iter().any(|s| s.pinned && s.loc.eq_ignore_ascii_case(loc)) }
unsafe fn pin(loc: &str) { spots_after(vec![(loc.into(), !is_pinned(loc))]); }
/// The line under the mouse.
unsafe fn side_over(to: Option<usize>) {
    let a = app();
    if a.side_hot == to { return; }
    for i in [std::mem::replace(&mut a.side_hot, to), to].into_iter().flatten() { let mut r = RECT::default(); SendMessageW(a.side, 0x198, i, &mut r as *mut RECT as isize); InvalidateRect(a.side, &r, 0); }
    if to.is_some() { SetTimer(a.h, HOVER, 100, null_mut()); }
}
unsafe fn side_at(pt: POINT) -> Option<usize> { let r = SendMessageW(app().side, 0x1A9, 0, (pt.y as isize) << 16 | pt.x as isize & 0xFFFF); (r >> 16 == 0).then_some(r as usize).filter(|i| app().spots.get(*i).is_some_and(|s| !s.loc.is_empty())) }
unsafe fn side_menu(mut at: POINT) {
    let a = app();
    let mut p = at;
    ScreenToClient(a.side, &mut p);
    let i = if at.x == -1 { at = below(a.side); at.y -= px(200); a.side_at } else { match side_at(p) { Some(i) => i, None => return } };
    let Some(s) = a.spots.get(i) else { return };
    let (loc, pinned) = (s.loc.clone(), s.pinned);
    let mut l = vec![(1, "Open in new tab", 0), (2, "Open in new window", 0)];
    if loc != THIS_PC { l.push((3, if pinned { UNPIN } else { PIN }, 0)); }
    l.push((0, "", 0));
    let m = fill_menu(&l);
    let r = Pidl::parse(&loc).and_then(|p| p.item()).map(|f| (shell::menu(&f, false, a.h, at, m, false), f));
    DestroyMenu(m);
    match r {
        Some((Ok(1), _)) => new_tab(&loc, true), Some((Ok(2), _)) => new_window(&loc), Some((Ok(3), _)) => pin(&loc),
        Some((Err(v), f)) => match v.as_str() { "open" => go(&loc), "opennewtab" => new_tab(&loc, true), "opennewwindow" | "opennewprocess" => new_window(&loc), "rename" => {} v => { shell::verb(&f, a.h, v, false); } },
        _ => {}
    }
}
unsafe fn side_drop(h: H, pt: POINT, dropped: bool) -> Place { let mut p = pt; ScreenToClient(h, &mut p); match side_at(p).filter(|_| p.x >= 0 && p.y >= 0) { Some(i) => { let l = &app().spots[i].loc; if dropped { dropping(l); } (i as isize + 10, Pidl::parse(l)) } None => (0, None) } }

/// Files dragged from this window were let go over a folder in it.
pub fn dropping(to: &str) { let a = app(); if a.dragging { moving(view::selected().iter().map(|i| a.items[*i].path()).collect::<Vec<_>>().into_iter(), to); } }

// ---- keyboard

/// `f` is the control that got the key.
unsafe fn shortcut(k: i32, f: H) -> bool {
    let a = app();
    let down = |k| GetKeyState(k) < 0;
    let (ctrl, shift, alt) = (down(0x11), down(0x10), down(0x12));
    if !a.keys && matches!(k, 9 | 0x21..=0x28) { a.keys = true; InvalidateRect(a.list, null(), 0); InvalidateRect(a.h, null(), 0); }
    if a.naming { return false; }
    let name = a.ask.as_ref().map_or(0, |k| k.edit);
    let typing = f == a.addr || f == a.find || f == name && f != 0;
    let list = f == a.list;
    match k {
        0x25 if alt => step(true), 0x27 if alt => step(false), 0x26 if alt => up(),
        0x0D if alt => properties(),
        0x44 if alt => edit_address(),
        0x73 if !alt => edit_address(),
        _ if alt => return false,
        0x4C if ctrl => edit_address(),
        0x46 | 0x45 if ctrl => { SetFocus(a.find); SendMessageW(a.find, 0xB1, 0, -1); }
        0x72 => { SetFocus(a.find); SendMessageW(a.find, 0xB1, 0, -1); }
        0x54 if ctrl => new_tab(THIS_PC, true),
        0x57 if ctrl => close_tab(a.tab),
        0x4E if ctrl && shift => make("New folder", true),
        0x4E if ctrl => new_window(&here().loc),
        0x48 if ctrl => toggle_hidden(), 0x5A if ctrl && !typing => undo(),
        9 if ctrl => show_tab((a.tab + if shift { a.tabs.len() - 1 } else { 1 }) % a.tabs.len()),
        0x32 | 0x36 if ctrl && shift => if a.grid != (k == 0x32) { command(VIEW); },
        0x31..=0x39 if ctrl => show_tab(if k == 0x39 { a.tabs.len() - 1 } else { k as usize - 0x31 }),
        0x74 => command(REFRESH),
        0x0D if f == a.addr => typed(),
        0x0D if f == a.find => search_below(),
        0x1B if f == a.addr => { ShowWindow(a.addr, 0); SetFocus(a.list); }
        0x1B if f == a.find || list && (a.deep || !a.find_text.is_empty()) => { let deep = a.deep; SetFocus(a.list); SetWindowTextW(a.find, wide("").as_ptr()); if deep { load(true); } }
        0x28 if f == a.find => { SetFocus(a.list); if view::selected().is_empty() { view::state(0, 3, 3); } }
        0x0D if f == name && f != 0 => picked(),
        0x1B if a.ask.is_some() => if let Some(k) = &mut a.ask { k.cancel(); },
        _ if typing => return false,
        0x0D if list => open_selected(),
        0x0D if f == a.side => { a.side_at = usize::MAX; side_chosen(); }
        8 if list => step(true),
        0x41 if ctrl => { SetFocus(a.list); view::state(usize::MAX, 2, 2); }
        0x43 if ctrl => command(COPY), 0x58 if ctrl => command(CUT), 0x56 if ctrl => command(PASTE),
        0x2D if ctrl => command(COPY), 0x2D if shift => command(PASTE),
        0x2E if list => if a.sel.0 > 0 && !a.sel.2 { command(DELETE); },
        0x71 if list => start_rename(),
        _ => return false,
    }
    true
}

// ---- the window

unsafe fn control(class: &str, name: &str, style: u32, id: usize) -> H {
    CreateWindowExW(0, wide(class).as_ptr(), wide(name).as_ptr(), 0x4000_0000 | style, 0, 0, 0, 0, app().h, id as H, GetModuleHandleW(null()), null_mut())
}
fn get_text(h: H) -> String { unsafe { let mut b = vec![0u16; GetWindowTextLengthW(h) as usize + 1]; GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32); narrow(&b) } }

#[repr(C)] struct TOOL { size: u32, flags: u32, hwnd: H, id: usize, rc: RECT, inst: H, text: *const u16, param: isize }
unsafe fn tip(b: usize, m: u32) {
    let a = app();
    let t = wide(&format!("{} ({})", get_text(a.btn[b]), BUTTONS[b].2));
    SendMessageW(a.tip, m, 0, &TOOL { size: 64, flags: 0x11, hwnd: a.h, id: a.btn[b] as usize, rc: RECT::default(), inst: 0, text: t.as_ptr(), param: 0 } as *const TOOL as isize);
}
unsafe fn name_view() { let a = app(); SetWindowTextW(a.btn[VIEW], wide(if a.grid { "Details" } else { "Pictures" }).as_ptr()); InvalidateRect(a.btn[VIEW], null(), 0); tip(VIEW, 0x439); }

unsafe fn create(h: H) {
    let a = app();
    a.h = h;
    a.dpi = GetDpiForWindow(h) as i32;
    for i in 0..4 { a.btn[i] = control("BUTTON", BUTTONS[i].0, 0x5001_000B, BTN + i); }
    a.addr = control("EDIT", "", 0x4001_0080, ADDR);
    a.find = control("EDIT", "", 0x5001_0080, FIND);
    SendMessageW(a.find, 0x1501, 1, wide("Search this folder").as_ptr() as isize);
    // Suggests nothing, but makes Ctrl+Backspace remove a word instead of adding an invisible character.
    if let Some(f) = late!("shlwapi.dll", SHAutoComplete(H, u32) -> i32) { f(a.find, 0xA000_0000); }
    for i in 4..12 { a.btn[i] = control("BUTTON", BUTTONS[i].0, 0x5001_000B, BTN + i); }
    a.side = control("LISTBOX", "Places", 0x5021_0151, SIDE);
    a.list = view::create(h, LIST);
    if let Some(k) = &mut a.ask {
        k.edit = control("EDIT", &k.name, 0x5001_0080, picker::NAME);
        if let Some(f) = late!("shlwapi.dll", SHAutoComplete(H, u32) -> i32) { f(k.edit, 0xA000_0000); }
        if !k.types.is_empty() {
            k.list = control("COMBOBOX", "", 0x5021_0003, picker::TYPE);
            for t in &k.types { SendMessageW(k.list, 0x143, 0, wide(t).as_ptr() as isize); }
            SendMessageW(k.list, 0x14E, k.kind_at, 0);
        }
        k.ok = control("BUTTON", &k.button, 0x5001_000B, picker::OK);
        k.cancel = control("BUTTON", "Cancel", 0x5001_000B, picker::CANCEL);
    }
    a.tip = CreateWindowExW(8, wide("tooltips_class32").as_ptr(), null(), 0x8000_0003, 0, 0, 0, 0, h, 0, GetModuleHandleW(null()), null_mut());
    for i in 0..12 { tip(i, 0x432); }
    if let Some(f) = late!("shlwapi.dll", SHAutoComplete(H, u32) -> i32) { f(a.addr, 0x1000_0020); }
    fonts();
    colours();
    view::scale();
    name_view();
    shell::accept_drops(a.list, view::drop_place);
    shell::accept_drops(a.side, side_drop);
}

unsafe fn fonts() {
    let a = app();
    for f in [a.font, a.bold, a.small, a.glyph, a.tiny] { if f != 0 { DeleteObject(f); } }
    let new = |size: i32, weight: i32, face: &str| CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide(face).as_ptr());
    a.font = new(13, 400, "Segoe UI"); a.bold = new(13, 600, "Segoe UI"); a.small = new(12, 400, "Segoe UI");
    // Windows 11 has the first icon font, Windows 10 the second.
    let face = if std::path::Path::new(r"C:\Windows\Fonts\SegoeIcons.ttf").exists() { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
    a.glyph = new(16, 400, face); a.tiny = new(10, 400, face);
    for c in [a.addr, a.find, a.list, a.side, a.tip].into_iter().chain(a.ask.iter().flat_map(|k| [k.edit, k.list])) { SendMessageW(c, 0x30, a.font as usize, 1); }
}

pub unsafe fn dark(h: H, on: bool) {
    if let Some(f) = late_ordinal("uxtheme.dll", 133) { std::mem::transmute::<Ptr, unsafe extern "system" fn(H, i32) -> i32>(f)(h, on as i32); }
    if let Some(f) = late!("uxtheme.dll", SetWindowTheme(H, *const u16, *const u16) -> i32) { f(h, wide(if on { "DarkMode_Explorer" } else { "Explorer" }).as_ptr(), null()); }
}
unsafe fn colours() {
    let a = app();
    a.theme = Theme::now();
    let t = a.theme;
    for b in [a.card, a.plain] { if b != 0 { DeleteObject(b); } }
    (a.card, a.plain) = (CreateSolidBrush(t.card), CreateSolidBrush(t.back));
    if let Some(f) = late!("dwmapi.dll", DwmSetWindowAttribute(H, u32, *const u32, u32) -> i32) { f(a.h, 20, &(t.dark as u32), 4); f(a.h, 35, &t.back, 4); f(a.h, 36, &t.ink, 4); }
    view::colours(a.list, &t);
    dark(a.side, t.dark); dark(a.tip, t.dark);
    let look = wide(if t.dark { "DarkMode_CFD" } else { "CFD" });
    if let Some(f) = late!("uxtheme.dll", SetWindowTheme(H, *const u16, *const u16) -> i32) { f(a.find, look.as_ptr(), null()); f(a.addr, look.as_ptr(), null()); if let Some(k) = &a.ask { f(k.edit, look.as_ptr(), null()); f(k.list, look.as_ptr(), null()); } }
    InvalidateRect(a.h, null(), 1);
}

fn client() -> RECT { let mut r = RECT::default(); unsafe { GetClientRect(app().h, &mut r); } r }
/// The tabs only take space when there is more than one.
fn top() -> i32 { if app().tabs.len() > 1 { px(40) } else { 0 } }
fn side_width() -> i32 { px(216) }
fn status_height() -> i32 { px(if app().ask.is_some() { 30 + 52 } else { 30 }) }
fn name_box() -> RECT { let r = client(); let k = app().ask.as_ref(); RECT { l: px(20) + k.map_or(0, |k| measure(&k.label, app().font)), t: r.b - px(50), r: r.r - px(12) - 2 * px(112) - if k.is_some_and(|k| k.list != 0) { px(228) } else { 0 }, b: r.b - px(14) } }
fn find_box() -> RECT { let (r, y) = (client(), top() + px(8)); let w = px(240).min(r.r / 4); RECT { l: r.r - px(12) - w, t: y, r: r.r - px(12), b: y + px(36) } }
fn addr_box() -> RECT { let f = find_box(); RECT { l: px(12) + 4 * px(40), r: f.l - px(8), ..f } }
fn tab_box(i: usize) -> RECT { let a = app(); let w = ((client().r - px(60)) / a.tabs.len() as i32).min(px(220)); RECT { l: px(8) + i as i32 * w, t: px(4), r: px(4) + (i as i32 + 1) * w, b: px(38) } }
fn close_box(i: usize) -> RECT { let t = tab_box(i); RECT { l: t.r - px(28), t: t.t + px(6), r: t.r - px(6), b: t.t + px(28) } }
fn plus_box() -> RECT { let t = tab_box(app().tabs.len() - 1); RECT { l: t.r + px(6), t: t.t + px(2), r: t.r + px(36), b: t.t + px(32) } }

unsafe fn layout() {
    let a = app();
    let r = client();
    let mv = |h, x, y, w: i32, hh: i32| { MoveWindow(h, x, y, w.max(0), hh.max(0), 1); };
    let y = top() + px(8);
    for i in 0..4 { mv(a.btn[i], px(12) + i as i32 * px(40), y, px(36), px(36)); }
    let (ab, fb) = (addr_box(), find_box());
    mv(a.addr, ab.l + px(10), ab.t + px(9), ab.r - ab.l - px(20), px(19));
    mv(a.find, fb.l + px(34), fb.t + px(9), fb.r - fb.l - px(44), px(19));
    let y = y + px(44);
    mv(a.btn[NEW], px(12), y, px(80), px(36));
    for i in CUT..=DELETE { mv(a.btn[i], px(104) + (i - CUT) as i32 * px(40), y, px(36), px(36)); }
    for (n, i) in [MORE, VIEW].into_iter().enumerate() { mv(a.btn[i], r.r - px(12) - px(36) - n as i32 * px(40), y, px(36), px(36)); }
    let y = y + px(44);
    let s = r.b - status_height();
    mv(a.side, px(4), y, side_width() - px(8), s - y);
    mv(a.list, side_width(), y, r.r - side_width(), s - y);
    if let Some(k) = &a.ask {
        let b = name_box();
        mv(k.edit, b.l + px(10), b.t + px(9), b.r - b.l - px(20), px(19));
        SendMessageW(k.list, 0x153, usize::MAX, px(30) as isize);
        mv(k.list, b.r + px(8), b.t, px(220), px(300));
        mv(k.ok, r.r - px(12) - 2 * px(112) + px(8), b.t, px(104), px(36));
        mv(k.cancel, r.r - px(12) - px(104), b.t, px(104), px(36));
    }
    InvalidateRect(a.h, null(), 0);
}

fn inside(r: &RECT, p: POINT) -> bool { p.x >= r.l && p.x < r.r && p.y >= r.t && p.y < r.b }
fn hit(p: POINT) -> Hit {
    let a = app();
    if a.tabs.len() > 1 && p.y < top() {
        for i in 0..a.tabs.len() { if inside(&close_box(i), p) { return Hit::Close(i); } if inside(&tab_box(i), p) { return Hit::Tab(i); } }
        return if inside(&plus_box(), p) { Hit::Plus } else { Hit::None };
    }
    if let Some(i) = a.crumbs.iter().position(|c| inside(&c.0, p)) { return Hit::Crumb(i); }
    if inside(&addr_box(), p) { Hit::Address } else if inside(&find_box(), p) { Hit::Find } else { Hit::None }
}

fn icon(dc: H, code: u16, r: RECT, font: H, c: u32) { text(dc, &String::from_utf16_lossy(&[code]), r, font, c, CENTER); }
fn field(dc: H, r: RECT, focus: bool) {
    let (t, g) = (app().theme, Gfx::on(dc));
    g.round(r, px(6) as f32, if focus { t.accent } else { t.line }, 255);
    g.round(RECT { l: r.l + 1, t: r.t + 1, r: r.r - 1, b: r.b - if focus { 2 } else { 1 } }, px(5) as f32, t.card, 255);
}

unsafe fn paint(dc: H) {
    let a = app();
    let (t, r, f) = (a.theme, client(), GetFocus());
    fill(dc, &r, t.back);
    if a.tabs.len() > 1 {
        for (i, tab) in a.tabs.iter().enumerate() {
            let (b, on, over) = (tab_box(i), i == a.tab, a.over == Hit::Tab(i) || a.over == Hit::Close(i));
            if on || over { Gfx::on(dc).round(b, px(6) as f32, if on { t.card } else { mix(t.back, t.hover, 0.6) }, 255); }
            if on { Gfx::on(dc).round(RECT { l: b.l + px(12), t: b.b - px(3), r: b.l + px(28), b: b.b }, px(2) as f32, t.accent, 255); }
            text(dc, &tab.title, RECT { l: b.l + px(12), r: b.r - px(32), ..b }, a.font, if on { t.ink } else { t.dim }, LEFT);
            let c = close_box(i);
            if a.over == Hit::Close(i) { Gfx::on(dc).round(c, px(4) as f32, t.line, 255); }
            if on || over { icon(dc, 0xE8BB, c, a.tiny, t.dim); }
        }
        let p = plus_box();
        if a.over == Hit::Plus { Gfx::on(dc).round(p, px(5) as f32, t.hover, 255); }
        icon(dc, 0xE710, p, a.tiny, t.ink);
    }
    let b = addr_box();
    let editing = f == a.addr;
    field(dc, b, editing);
    a.crumbs.clear();
    if !editing {
        // When there is no room for the whole path, the beginning goes first.
        let all: Vec<(String, String, i32)> = crumbs(&here().loc, &here().title).into_iter().map(|(n, l)| { let w = measure(&n, a.font) + px(16); (n, l, w) }).collect();
        let gap = px(14);
        let mut from = 0;
        while from + 1 < all.len() && all[from..].iter().map(|c| c.2 + gap).sum::<i32>() > b.r - b.l - px(12) { from += 1; }
        let mut x = b.l + px(6);
        for (name, loc, w) in all.into_iter().skip(from) {
            let c = RECT { l: x, t: b.t + px(4), r: (x + w).min(b.r - px(6)), b: b.b - px(4) };
            if a.over == Hit::Crumb(a.crumbs.len()) { Gfx::on(dc).round(c, px(4) as f32, t.hover, 255); }
            text(dc, &name, RECT { l: c.l + px(8), ..c }, a.font, if loc == here().loc { t.ink } else { t.dim }, LEFT);
            x = c.r + gap;
            if loc != here().loc { icon(dc, 0xE76C, RECT { l: c.r, r: x, ..c }, a.tiny, t.dim); }
            a.crumbs.push((c, name, loc));
        }
    }
    let b = find_box();
    field(dc, b, f == a.find);
    icon(dc, 0xE721, RECT { l: b.l + px(6), r: b.l + px(32), ..b }, a.glyph, t.dim);

    if let Some(k) = &a.ask {
        let b = name_box();
        text(dc, &k.label, RECT { l: px(12), r: b.l, ..b }, a.font, t.dim, LEFT);
        field(dc, b, f == k.edit);
    }
    let s = RECT { l: side_width() + px(12), t: r.b - status_height(), r: r.r - px(16), b: r.b - status_height() + px(30) };
    let many = |n: usize| if n == 1 { "1 item".to_string() } else { format!("{n} items") };
    let mut left = if a.busy && a.items.is_empty() { if a.deep { "Searching...".into() } else { "Loading...".into() } } else { many(a.rows.len()) };
    if a.deep && !a.busy && a.items.len() >= folder::MOST { left += " (the first ones found)"; } else if a.deep && a.busy && !a.items.is_empty() { left += ", still searching"; }
    if a.sel.0 > 0 { left += &format!("    {} selected", a.sel.0); if a.sel.1 > 0 { left += &format!(", {}", size(a.sel.1 as f64)); } }
    text(dc, &left, s, a.small, t.dim, LEFT);
    let right = if !a.find_text.is_empty() && !a.deep && real(&here().loc) { "Press Enter to search the folders inside too".into() } else if a.room.1 > 0 { format!("{} free of {}", size(a.room.0 as f64), size(a.room.1 as f64)) } else { String::new() };
    text(dc, &right, RECT { l: s.l + px(260), ..s }, a.small, t.dim, RIGHT);
}

unsafe fn button(d: &DRAWITEMSTRUCT) {
    let a = app();
    if let Some(k) = a.ask.as_ref().filter(|_| d.id as usize >= picker::OK) {
        let (t, main) = (a.theme, d.id as usize == picker::OK);
        let (down, focus) = (d.state & 1 != 0, d.state & 0x10 != 0 && a.keys);
        let over = a.hot == d.hwnd;
        buffered(d.dc, d.rc, |dc| {
            fill(dc, &d.rc, t.back);
            let (edge, face) = if main { (t.accent, mix(t.accent, t.back, if down { 0.3 } else if over { 0.15 } else { 0.0 })) } else { (t.line, if down { t.line } else if over { t.hover } else { t.card }) };
            { let g = Gfx::on(dc); g.round(d.rc, px(6) as f32, if focus { t.ink } else { edge }, 255); let n = if focus { px(2) } else { 1 }; g.round(RECT { l: n, t: n, r: d.rc.r - n, b: d.rc.b - n }, px(5) as f32, face, 255); }
            text(dc, if main { &k.button } else { "Cancel" }, d.rc, a.font, if main { t.back } else { t.ink }, CENTER);
        });
        return;
    }
    let (t, id) = (a.theme, d.id as usize - BTN);
    let (down, off, focus) = (d.state & 1 != 0, d.state & 4 != 0, d.state & 0x10 != 0 && a.keys);
    let hot = a.hot == d.hwnd && !off;
    buffered(d.dc, d.rc, |dc| {
        fill(dc, &d.rc, t.back);
        let g = Gfx::on(dc);
        if focus { g.round(d.rc, px(6) as f32, t.accent, 255); }
        let n = if focus { px(2) } else { 0 };
        g.round(RECT { l: n, t: n, r: d.rc.r - n, b: d.rc.b - n }, px(5) as f32, if down { t.line } else if hot { t.hover } else { t.back }, 255);
        drop(g);
        let ink = if off { mix(t.back, t.dim, 0.45) } else { t.ink };
        let code = if id == VIEW && a.grid { 0xE8FD } else { BUTTONS[id].1 };
        if id == NEW {
            icon(dc, code, RECT { l: px(8), r: px(32), ..d.rc }, a.glyph, if off { ink } else { t.accent });
            text(dc, "New", RECT { l: px(38), ..d.rc }, a.font, ink, LEFT);
        } else { icon(dc, code, d.rc, a.glyph, ink); }
    });
}

unsafe fn spot(d: &DRAWITEMSTRUCT) {
    let a = app();
    let Some(s) = a.spots.get(d.item as usize) else { return };
    let t = a.theme;
    let (on, focus) = (d.item as usize == a.side_at, d.state & 0x10 != 0 && a.keys);
    buffered(d.dc, d.rc, |dc| {
        let r = RECT { l: 0, t: 0, r: d.rc.r - d.rc.l, b: d.rc.b - d.rc.t };
        fill(dc, &r, t.back);
        if s.loc.is_empty() { text(dc, &s.name, RECT { l: px(12), t: px(8), ..r }, a.small, t.dim, LEFT); return; }
        let b = RECT { l: px(4), t: px(1), r: r.r - px(4), b: r.b - px(1) };
        {
            let g = Gfx::on(dc);
            if focus { g.round(b, px(5) as f32, t.accent, 255); }
            let n = if focus { px(2) } else { 0 };
            let hot = a.side_hot == Some(d.item as usize);
            if on || focus || hot { g.round(RECT { l: b.l + n, t: b.t + n, r: b.r - n, b: b.b - n }, px(5) as f32, if on { t.hover } else if hot { t.card } else { t.back }, 255); }
            if on { g.round(RECT { l: b.l, t: r.b / 2 - px(8), r: b.l + px(3), b: r.b / 2 + px(8) }, px(2) as f32, t.accent, 255); }
        }
        icon(dc, s.glyph, RECT { l: px(12), r: px(36), ..r }, a.glyph, if on { t.accent } else { t.dim });
        let bar = s.total > 0;
        text(dc, &s.name, RECT { l: px(44), t: if bar { -px(3) } else { 0 }, r: r.r - px(8), b: if bar { r.b - px(3) } else { r.b } }, a.font, t.ink, LEFT);
        if bar { view::usage(dc, RECT { l: px(44), t: r.b - px(8), r: r.r - px(16), b: r.b - px(5) }, s.free, s.total); }
    });
}

fn save() {
    let a = app();
    let Some(k) = Key::create(HKCU, SETTINGS) else { return };
    let mut p = WINDOWPLACEMENT { len: 44, ..Default::default() };
    unsafe { GetWindowPlacement(a.h, &mut p); }
    let put = |n: &str, v: &[i32]| k.set(n, 3, &v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
    put("Window", &[p.rc.l, p.rc.t, p.rc.r, p.rc.b, if unsafe { IsZoomed(a.h) } != 0 { 3 } else { 1 }]);
    put("Columns", &std::array::from_fn::<i32, 4, _>(|i| view::width(a.list, i) * 96 / a.dpi));
    for (n, v) in [("Sort", a.sort as u32), ("Down", a.down as u32), ("Grid", a.grid as u32), ("Hidden", a.hidden as u32)] { k.set_number(n, v); }
}

unsafe fn over(h: Hit) { let a = app(); if a.over != h { a.over = h; InvalidateRect(a.h, null(), 0); } }

unsafe extern "system" fn proc(h: H, m: u32, w: usize, l: isize) -> isize {
    if m == 1 { create(h); return 0; }
    if app().h != h { return DefWindowProcW(h, m, w, l); }
    if let Some(r) = shell::menu_message(m, w, l) { return r; }
    let a = app();
    let at = POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 };
    match m {
        WM_LOADED => { loaded(*Box::from_raw(l as *mut Loaded)); 0 }
        WM_IMAGE => { a.pics.add(*Box::from_raw(l as *mut view::Done)); InvalidateRect(a.list, null(), 0); 0 }
        WM_DONE => { let p = *Box::from_raw(l as *mut String); if folder::parent(&p).as_deref() == Some(here().loc.as_str()) { ask_select(p, true); } 0 }
        WM_FOUND => { let b = *Box::from_raw(l as *mut (usize, Vec<Item>)); found(b.0, b.1, w == 1); 0 }
        WM_SIDE => { show_spots(*Box::from_raw(l as *mut Vec<Spot>)); 0 }
        WM_CHANGED => {
            // Many changes at once lead to one new look, and a big folder is looked at less often.
            if IsIconic(h) != 0 { a.stale = true; } else if !a.stale && !a.deep { a.stale = true; SetTimer(h, RELOAD, (a.took * 5).max(200), null_mut()); }
            0
        }
        WM_RENAME => { let (from, to) = *Box::from_raw(l as *mut (String, String)); rename(&from, &to); 0 }
        WM_SEL => {
            a.sel_asked = false;
            let s = view::selected();
            a.sel = (s.len(), s.iter().map(|i| &a.items[*i]).filter(|i| !i.dir).map(|i| i.size).sum(), s.iter().any(|i| a.items[*i].total > 0));
            if let Some(k) = &a.ask { k.selected(&s.iter().map(|i| &a.items[*i]).collect::<Vec<_>>(), a.deep); }
            label();
            0
        }
        5 => { if w != 1 { layout(); if a.stale && !a.deep { load(false); } } 0 }
        0x24 => { let i = &mut *(l as *mut MINMAXINFO); i.min_track = POINT { x: px(720), y: px(420) }; 0 }
        0x14 => 1,
        0xF => { let mut p: PAINTSTRUCT = std::mem::zeroed(); let dc = BeginPaint(h, &mut p); buffered(dc, client(), |dc| paint(dc)); EndPaint(h, &p); 0 }
        0x133 | 0x138 => { SetTextColor(w as H, a.theme.ink); SetBkColor(w as H, a.theme.card); a.card }
        0x134 => { SetTextColor(w as H, a.theme.ink); SetBkColor(w as H, a.theme.back); a.plain }
        0x2B => { let d = &*(l as *const DRAWITEMSTRUCT); if d.kind == 4 { button(d); } else { spot(d); } 1 }
        0x2C => { (*(l as *mut MEASUREITEMSTRUCT)).h = px(36) as u32; 1 }
        0x4E => view::notify(l),
        0x111 => {
            match (w & 0xFFFF, w >> 16) {
                (i, 0) if (BTN..BTN + 12).contains(&i) => { command(i - BTN); if GetFocus() == a.btn[i - BTN] && !a.keys { SetFocus(a.list); } }
                (SIDE, 1) => side_chosen(),
                (picker::OK, 0) => picked_or_open(),
                (picker::CANCEL, 0) => if let Some(k) = &mut a.ask { k.cancel(); },
                (picker::TYPE, 1) => { if let Some(k) = &mut a.ask { let i = SendMessageW(k.list, 0x147, 0, 0).max(0) as usize; k.choose_type(i); } filter(false, &[]); }
                (picker::NAME, 0x100 | 0x200) => { InvalidateRect(h, null(), 0); }
                (FIND, 0x300) => {
                    let s = get_text(a.find).trim().to_lowercase();
                    if s != a.find_text { a.find_text = s; if a.deep { a.deep = false; view::titles(); load(false); } let p: Vec<String> = view::selected().iter().map(|i| a.items[*i].path()).collect(); filter(false, &p); }
                }
                (ADDR, 0x200) => { ShowWindow(a.addr, 0); InvalidateRect(h, null(), 0); }
                (ADDR | FIND, 0x100 | 0x200) => { InvalidateRect(h, null(), 0); }
                _ => {}
            }
            0
        }
        0x7B => { if w as H == a.list { context(at); } else if w as H == a.side { side_menu(at); } 0 }
        0x200 => {
            over(hit(at));
            if let Some(f) = late!("user32.dll", TrackMouseEvent(*mut [u64; 3]) -> i32) { f(&mut [2 << 32 | 24, h as u64, 0]); }
            0
        }
        0x2A3 => { over(Hit::None); 0 }
        0x201 => {
            match hit(at) { Hit::Tab(i) => show_tab(i), Hit::Close(i) => close_tab(i), Hit::Plus => new_tab(THIS_PC, true), Hit::Crumb(i) => { let l = a.crumbs[i].2.clone(); if i + 1 == a.crumbs.len() { edit_address(); } else { go(&l); } } Hit::Address => edit_address(), Hit::Find => { SetFocus(a.find); } Hit::None => {} }
            0
        }
        0x208 => { if let Hit::Tab(i) | Hit::Close(i) = hit(at) { close_tab(i); } if let Hit::Crumb(i) = hit(at) { let l = a.crumbs[i].2.clone(); new_tab(&l, false); } 0 }
        0x319 => match l >> 16 & 0xFFF { 1 => { step(true); 1 } 2 => { step(false); 1 } _ => DefWindowProcW(h, m, w, l) }, // the side buttons of a mouse
        0x219 => { if matches!(w, 0x8000 | 0x8004) { spots(); if here().loc == THIS_PC { load(false); } } 1 } // a drive came or went
        0x20 => {
            if w as H == h && l & 0xFFFF == 1 && a.over == Hit::Find {
                if let Some(f) = late!("user32.dll", SetCursor(H) -> H) { f(LoadCursorW(0, 32513)); }
                return 1;
            }
            let hot = if a.btn.contains(&(w as H)) || a.ask.as_ref().is_some_and(|k| w as H == k.ok || w as H == k.cancel) { w as H } else { 0 };
            if hot != a.hot { for b in [a.hot, hot] { if b != 0 { InvalidateRect(b, null(), 0); } } a.hot = hot; if hot != 0 { SetTimer(h, HOVER, 100, null_mut()); } }
            side_over(if w as H == a.side { let mut p = POINT::default(); GetCursorPos(&mut p); ScreenToClient(a.side, &mut p); side_at(p) } else { None });
            DefWindowProcW(h, m, w, l)
        }
        0x113 if w == RELOAD => { if !a.busy && !a.naming && !a.dragging { load(false); } 0 } // otherwise it comes round again
        0x113 if w == ANSWER => { KillTimer(h, ANSWER); answer::stop(); 0 }
        0x113 if w == picker::TICK => { if let Some(k) = &mut a.ask { k.tick(); } 0 }
        0x113 if w == LOOK => { look(); 0 }
        0x113 => {
            let (mut p, mut r) = (POINT::default(), RECT::default());
            GetCursorPos(&mut p); GetWindowRect(if a.hot != 0 { a.hot } else { a.side }, &mut r);
            if a.hot == 0 && a.side_hot.is_none() || !inside(&r, p) { let old = std::mem::take(&mut a.hot); if old != 0 { InvalidateRect(old, null(), 0); } side_over(None); KillTimer(h, HOVER); }
            0
        }
        // Coming back from another window, the cursor is where it was.
        6 => { if w & 0xFFFF == 0 { a.last = GetFocus(); } DefWindowProcW(h, m, w, l) }
        7 => { SetFocus(if a.last != 0 && a.last != h && late!("user32.dll", IsWindowVisible(H) -> i32).is_some_and(|f| f(a.last) != 0) { a.last } else { a.list }); 0 }
        0x10 if a.ask.is_some() => { if let Some(k) = &mut a.ask { k.cancel(); } 0 }
        0x1A => { colours(); 0 }
        0x2E0 => {
            let old = std::mem::replace(&mut a.dpi, (w & 0xFFFF) as i32);
            fonts(); a.pics.clear(true); view::widths(old); view::scale();
            SendMessageW(a.side, 0x1A0, 0, px(36) as isize);
            let r = &*(l as *const RECT);
            SetWindowPos(h, 0, r.l, r.t, r.r - r.l, r.b - r.t, 0x14);
            layout();
            0
        }
        2 => { answer::stop(); TURN.fetch_add(1, Relaxed); shell::unwatch(a.watch); if a.ask.is_none() { save(); } PostQuitMessage(0); 0 }
        _ => DefWindowProcW(h, m, w, l),
    }
}
