// The file list: a Windows list control that asks us for every line, drawn by us as details or as pictures.
use crate::{app, draw::*, folder, late, px, shell::{self, Pidl, Place}, win::*};
use std::{collections::HashMap, ptr::null, sync::{Condvar, Mutex}};

pub const ROW: i32 = 32;
const PIC: i32 = 96;
pub const COLUMNS: [i32; 4] = [300, 160, 170, 100];

// ---- pictures and icons, made on other threads

struct Job { key: String, id: Option<Pidl>, path: String, size: i32, plain: bool, turn: usize }
static JOBS: Mutex<Vec<Job>> = Mutex::new(vec![]);
static WAKE: Condvar = Condvar::new();
/// Finished pictures by key; 0 means asked for but not there yet.
#[derive(Default)] pub struct Pictures { have: HashMap<String, H>, turn: usize }
pub struct Done { key: String, bitmap: H, turn: usize }

fn work(win: H) {
    unsafe { OleInitialize(std::ptr::null_mut()); }
    loop {
        // The newest request first: that is what is on the screen now.
        let j = { let mut q = JOBS.lock().unwrap(); loop { if let Some(j) = q.pop() { break j; } q = WAKE.wait(q).unwrap(); } };
        let bitmap = j.id.or_else(|| Pidl::parse(&j.path)).map_or(0, |p| shell::image(&p, j.size, j.plain));
        unsafe { PostMessageW(win, crate::WM_IMAGE, 0, Box::into_raw(Box::new(Done { key: j.key, bitmap, turn: j.turn })) as isize); }
    }
}
impl Pictures {
    /// Forgets waiting requests, and the pictures too when there are many or the size has changed.
    pub fn clear(&mut self, all: bool) {
        JOBS.lock().unwrap().clear();
        self.have.retain(|_, b| *b != 0);
        if all || self.have.len() > 1500 {
            for (_, b) in self.have.drain() { unsafe { DeleteObject(b); } }
            self.turn += 1;
        }
    }
    pub fn add(&mut self, d: Done) { if d.turn == self.turn { if let Some(old) = self.have.insert(d.key, d.bitmap) { if old != 0 { unsafe { DeleteObject(old); } } } } else { unsafe { DeleteObject(d.bitmap); } } }
    fn get(&mut self, i: &folder::Item, grid: bool) -> H {
        static START: std::sync::Once = std::sync::Once::new();
        let win = app().h;
        START.call_once(|| for _ in 0..3 { std::thread::spawn(move || work(win)); });
        // Most files of one type share an icon. Programs, shortcuts and special folders have their own.
        let ext = i.ext();
        let own = i.pidl.is_some() || if i.dir { i.attrs & 5 != 0 } else { matches!(ext.as_str(), ".exe" | ".lnk" | ".ico" | ".cur" | ".ani" | ".url" | ".scr" | ".msc" | ".appref-ms") };
        // Files that are only in the cloud keep their icon: a preview would download them.
        let picture = grid && !i.dir && i.pidl.is_none() && i.attrs & 0x40_1000 == 0;
        let key = if picture { format!("{}|{}", i.path(), i.time) } else if own { i.path() } else if i.dir { "/".into() } else { ext };
        if let Some(b) = self.have.get(&key) { return *b; }
        self.have.insert(key.clone(), 0);
        JOBS.lock().unwrap().push(Job { key, id: i.pidl.as_ref().and_then(|p| p.copy()), path: i.path(), size: px(if grid { PIC } else { 16 }), plain: !picture, turn: self.turn });
        WAKE.notify_one();
        0
    }
}
unsafe fn picture(dc: H, b: H, r: &RECT, faint: bool) {
    if b == 0 { return; }
    let mut i: BITMAP = std::mem::zeroed();
    GetObjectW(b, size_of::<BITMAP>() as i32, &mut i);
    let m = CreateCompatibleDC(dc);
    let old = SelectObject(m, b);
    let blend = 1 << 24 | (if faint { 110 } else { 255 }) << 16;
    if let Some(f) = late!("msimg32.dll", AlphaBlend(H, i32, i32, i32, i32, H, i32, i32, i32, i32, u32) -> i32) { f(dc, (r.l + r.r - i.w) / 2, (r.t + r.b - i.h) / 2, i.w, i.h, m, 0, 0, i.w, i.h, blend); }
    SelectObject(m, old);
    DeleteDC(m);
}

// ---- the control

pub unsafe fn create(parent: H, id: usize) -> H {
    let h = CreateWindowExW(0, wide("SysListView32").as_ptr(), wide("Files").as_ptr(), 0x5001_1309, 0, 0, 0, 0, parent, id as H, GetModuleHandleW(null()), std::ptr::null_mut());
    SendMessageW(h, 0x1036, 0, 0x10020);
    for (i, w) in app().cols.iter().enumerate() { column(h, i, " ", Some(px(*w))); }
    for (w, f) in [(h, list_proc as *const () as isize), (SendMessageW(h, 0x101F, 0, 0), head_proc as *const () as isize)] { SetWindowLongPtrW(w, -21, SetWindowLongPtrW(w, -4, f)); }
    h
}
/// Row and picture sizes for the current view and screen scale.
pub unsafe fn scale() {
    let a = app();
    SendMessageW(a.list, 0x108E, if a.grid { 0 } else { 1 }, 0);
    // An empty image list is all the control needs to keep the space free and rename in the right place.
    let new = |w, h| late!("comctl32.dll", ImageList_Create(i32, i32, u32, i32, i32) -> H).map_or(0, |f| f(w, h, 0x20, 0, 1));
    for (kind, l) in [(0, new(px(PIC), px(PIC))), (1, new(px(30), px(ROW)))] {
        let old = SendMessageW(a.list, 0x1003, kind, l);
        if old != 0 { if let Some(f) = late!("comctl32.dll", ImageList_Destroy(H) -> i32) { f(old); } }
    }
    SendMessageW(a.list, 0x1035, 0, (px(PIC + 46) as isize) << 16 | px(PIC + 32) as isize);
    fit(a.list);
}
pub unsafe fn widths(dpi_from: i32) { let a = app(); for i in 0..4 { let w = width(a.list, i) * a.dpi / dpi_from; SendMessageW(a.list, 0x101E, i, w as isize); } }
pub fn width(h: H, i: usize) -> i32 { unsafe { SendMessageW(h, 0x101D, i, 0) as i32 } }
/// The name takes the space that is left.
pub unsafe fn fit(h: H) {
    if app().grid { SendMessageW(h, 0x1016, 0, 0); return; }
    let mut r = RECT::default();
    GetClientRect(h, &mut r);
    let rest: i32 = (1..4).map(|i| width(h, i)).sum();
    let w = (r.r - rest).max(px(180)) as isize;
    // When the vertical scroll bar comes up, the list sometimes keeps a horizontal one that has nothing to scroll. A changed width removes it.
    if r.r > 0 && GetWindowLongPtrW(h, -16) & 0x10_0000 != 0 { SendMessageW(h, 0x101E, 0, w - 1); }
    if r.r > 0 { SendMessageW(h, 0x101E, 0, w); }
}
pub unsafe fn titles() {
    let a = app();
    let t = match a.tabs[a.tab].loc.as_str() { _ if a.deep => ["Name", "Date modified", "Folder", "Size"], shell::THIS_PC => ["Name", "Free space", "Type", "Size"], shell::RECYCLE_BIN => ["Name", "Date deleted", "Original folder", "Size"], _ => ["Name", "Date modified", "Type", "Size"] };
    for (i, t) in t.iter().enumerate() { column(a.list, i, t, None); }
    InvalidateRect(SendMessageW(a.list, 0x101F, 0, 0), null(), 0);
}
fn column(h: H, i: usize, name: &str, w: Option<i32>) {
    unsafe {
        let mut n = wide(name);
        let mut c: LVCOLUMN = std::mem::zeroed();
        (c.mask, c.text) = (4, n.as_mut_ptr());
        if let Some(w) = w { c.mask |= 2; c.cx = w; SendMessageW(h, 0x1061, i, &c as *const LVCOLUMN as isize); } else { SendMessageW(h, 0x1060, i, &c as *const LVCOLUMN as isize); }
    }
}
pub unsafe fn colours(h: H, t: &Theme) {
    crate::dark(h, t.dark);
    SendMessageW(h, 0x1001, 0, t.back as isize);
    SendMessageW(h, 0x1026, 0, t.back as isize);
    SendMessageW(h, 0x1024, 0, t.ink as isize);
}

// ---- lines and selection

pub unsafe fn state(i: usize, s: u32, mask: u32) {
    let mut v: LVITEM = std::mem::zeroed();
    (v.state, v.state_mask) = (s, mask);
    let was = std::mem::replace(&mut app().quiet, true);
    SendMessageW(app().list, 0x102B, i, &v as *const LVITEM as isize);
    app().quiet = was;
}
/// The selected files, by their place in `items`.
pub fn selected() -> Vec<usize> {
    let a = app();
    let (mut out, mut i) = (vec![], -1isize);
    loop { i = unsafe { SendMessageW(a.list, 0x100C, i as usize, 2) }; if i < 0 { break; } if let Some(r) = a.rows.get(i as usize) { out.push(*r as usize); } }
    out
}
pub fn first_selected() -> Option<usize> { let a = app(); usize::try_from(unsafe { SendMessageW(a.list, 0x100C, usize::MAX, 2) }).ok().filter(|r| *r < a.rows.len()) }
pub fn focused() -> Option<usize> { let a = app(); usize::try_from(unsafe { SendMessageW(a.list, 0x100C, usize::MAX, 1) }).ok().filter(|r| *r < a.rows.len()) }
/// Tells the control how many lines there are, then selects the given files.
pub unsafe fn show(fresh: bool, pick: &[String]) {
    let a = app();
    let at = focused();
    state(usize::MAX, 0, 3);
    a.quiet = true;
    // Staying where it is only works for a list that does not get shorter: otherwise the control goes on from a place that is gone,
    // and draws the lines too low or not at all.
    let shorter = a.rows.len() < SendMessageW(a.list, 0x1004, 0, 0) as usize;
    if fresh || shorter { SendMessageW(a.list, 0x1013, 0, 0); }
    SendMessageW(a.list, 0x102F, a.rows.len(), if shorter { 0 } else { 2 });
    if shorter && !fresh { if let Some(r) = at.filter(|_| !a.rows.is_empty()) { SendMessageW(a.list, 0x1013, r.min(a.rows.len() - 1), 0); } }
    a.quiet = false;
    let want: std::collections::HashSet<&str> = pick.iter().map(|p| p.as_str()).collect();
    let mut first = None;
    if !want.is_empty() { for r in 0..a.rows.len() { if want.contains(a.items[a.rows[r] as usize].path().as_str()) { state(r, if first.is_none() { 3 } else { 2 }, 3); first.get_or_insert(r); } } }
    if !a.rows.is_empty() {
        if let (None, r) = (first, if fresh { 0 } else { at.unwrap_or(0).min(a.rows.len() - 1) }) { state(r, 1, 1); }
        if fresh { SendMessageW(a.list, 0x1013, 0, 0); SendMessageW(a.list, 0x1013, first.unwrap_or(0), 0); }
    }
    InvalidateRect(a.list, null(), 0);
}
pub unsafe fn hit(pt: POINT) -> Option<usize> {
    #[repr(C)] struct TEST { pt: POINT, flags: u32, item: i32, sub: i32, group: i32 }
    let (a, mut t) = (app(), TEST { pt, flags: 0, item: -1, sub: 0, group: 0 });
    usize::try_from(SendMessageW(a.list, 0x1012, 0, &mut t as *mut TEST as isize)).ok().filter(|r| *r < a.rows.len())
}

fn cell(i: &folder::Item, col: usize) -> String {
    match col {
        0 => i.name.clone(),
        1 if i.total > 0 => size(i.size as f64),
        1 => folder::when(i.time),
        2 => i.kind().to_string(),
        _ if i.total > 0 => size(i.total as f64),
        _ if i.dir => String::new(),
        _ => size(i.size as f64),
    }
}

unsafe fn draw(d: &NMCUSTOMDRAW) {
    let a = app();
    let Some(i) = a.rows.get(d.item).map(|r| &a.items[*r as usize]) else { return };
    let (t, h) = (a.theme, a.list);
    let st = SendMessageW(h, 0x102C, d.item, 0xF);
    let (on, focus, target) = (st & 2 != 0, st & 1 != 0 && a.keys && GetFocus() == h, st & 8 != 0);
    let faint = i.attrs & 2 != 0 || a.cut.contains(&i.path());
    let hot = d.state & 0x40 != 0;
    let ink = if faint { mix(t.back, t.ink, 0.6) } else { t.ink };
    let get = |what: i32| { let mut r = RECT { l: what, ..Default::default() }; SendMessageW(h, 0x100E, d.item, &mut r as *mut RECT as isize); r };
    let back = if target { mix(t.back, t.accent, 0.45) } else if on { mix(t.back, t.accent, if hot { 0.38 } else { 0.28 }) } else if hot { t.hover } else { t.back };
    if a.grid {
        let (all, pic) = (get(0), get(1));
        fill(d.dc, &all, t.back);
        if back != t.back || focus {
            let g = Gfx::on(d.dc);
            if focus { g.round(all, px(6) as f32, t.accent, 255); }
            let n = if focus { px(2) } else { 0 };
            g.round(RECT { l: all.l + n, t: all.t + n, r: all.r - n, b: all.b - n }, px(5) as f32, back, 255);
        }
        let top = pic.t + (pic.b - pic.t - px(PIC)) / 2;
        picture(d.dc, a.pics.get(i, true), &RECT { l: pic.l, t: top, r: pic.r, b: top + px(PIC) }, faint);
        lines(d.dc, &i.name, RECT { l: all.l + px(4), t: pic.b, r: all.r - px(4), b: all.b }, a.font, ink);
        return;
    }
    let all = get(0);
    fill(d.dc, &all, back);
    let mut x = all.l;
    for c in 0..4 {
        let w = width(h, c);
        let mut r = RECT { l: x, t: all.t, r: x + w, b: all.b };
        x += w;
        let s = cell(i, c);
        if c == 0 {
            r.l += px(12);
            picture(d.dc, a.pics.get(i, false), &RECT { r: r.l + px(16), ..r }, faint);
            text(d.dc, &s, RECT { l: r.l + px(26), r: r.r - px(8), ..r }, a.font, ink, LEFT);
        } else if c == 1 && i.total > 0 {
            text(d.dc, &s, RECT { l: r.l + px(12), t: r.t + px(3), r: r.r - px(20), b: r.b - px(8) }, a.font, ink, LEFT);
            usage(d.dc, RECT { l: r.l + px(12), t: r.b - px(8), r: r.r - px(20), b: r.b - px(5) }, i.size, i.total);
        } else { text(d.dc, &s, RECT { l: r.l + px(12), r: r.r - px(if c == 3 { 16 } else { 8 }), ..r }, a.font, if on { ink } else { t.dim }, if c == 3 { RIGHT } else { LEFT }); }
    }
    if focus { fill(d.dc, &RECT { r: all.l + px(3), ..all }, t.accent); }
}
/// How full a drive is. Red once less than a tenth is left.
pub fn usage(dc: H, r: RECT, free: u64, total: u64) {
    let t = app().theme;
    let full = 1.0 - free as f64 / total.max(1) as f64;
    let g = Gfx::on(dc);
    g.round(r, 2.0, t.line, 255);
    g.round(RECT { r: r.l + ((r.r - r.l) as f64 * full).max(px(3) as f64) as i32, ..r }, 2.0, if full > 0.9 { if t.dark { 0x6B6BFF } else { 0x1C1CC4 } } else { t.accent }, 255);
}

pub unsafe fn notify(l: isize) -> isize {
    let (n, a) = (&*(l as *const NMHDR), app());
    if n.from != a.list { return 0; }
    match n.code {
        -12 => {
            let d = &*(l as *const NMCUSTOMDRAW);
            if d.stage == 1 { return 0x30; }
            if d.stage == 0x10001 { draw(d); return 4; }
            if d.stage == 2 {
                let mut r = RECT::default();
                GetClientRect(a.list, &mut r);
                if !a.grid { // Windows draws column lines below the last line; cover them
                    let mut last = RECT::default();
                    r.t = if !a.rows.is_empty() && SendMessageW(a.list, 0x100E, a.rows.len() - 1, &mut last as *mut RECT as isize) != 0 { last.b } else { px(32) };
                    if r.t < r.b { fill(d.dc, &r, a.theme.back); }
                }
                if let Some((p, q)) = a.boxed {
                    let (t, g) = (top(), Gfx::on(d.dc));
                    let b = RECT { l: t.x + p.x.min(q.x), t: (t.y + p.y.min(q.y)).max(px(32)), r: t.x + p.x.max(q.x), b: t.y + p.y.max(q.y) };
                    g.round(b, 1.0, a.theme.accent, 60);
                    for e in [RECT { b: b.t + 1, ..b }, RECT { t: b.b - 1, ..b }, RECT { r: b.l + 1, ..b }, RECT { l: b.r - 1, ..b }] { fill(d.dc, &e, a.theme.accent); }
                }
                if a.rows.is_empty() {
                    if a.grid { fill(d.dc, &r, a.theme.back); }
                    let s = if let Some(e) = &a.error { e.as_str() } else if a.busy { "" } else if a.deep || !a.find_text.is_empty() { "Nothing found." } else { "This folder is empty." };
                    text(d.dc, s, RECT { t: px(90), b: px(120), ..r }, a.font, a.theme.dim, CENTER);
                }
            }
        }
        -177 => {
            let i = &mut (*(l as *mut NMLVDISPINFO)).item;
            if i.mask & 1 != 0 && i.text_max > 0 {
                let s = a.rows.get(i.item as usize).map(|r| cell(&a.items[*r as usize], (i.sub as usize).min(3))).unwrap_or_default();
                let w: Vec<u16> = s.encode_utf16().take(i.text_max as usize - 1).chain([0]).collect();
                i.text.copy_from_nonoverlapping(w.as_ptr(), w.len());
            }
        }
        -101 | -115 => {
            if !a.quiet { a.new = None; } // the user has selected something: files that arrive later must not take over
            crate::selection_changed();
        }
        -108 => crate::sort_by((*(l as *const NMLISTVIEW)).sub as usize),
        -114 => crate::open_selected(),
        -109 | -111 => {
            if let Some(g) = crate::selection() { a.dragging = true; shell::drag(&g, a.h); a.dragging = false; }
        }
        -175 => { // renaming starts: select the name without its ending
            let Some(i) = a.rows.get((*(l as *const NMLVDISPINFO)).item.item as usize).map(|r| &a.items[*r as usize]) else { return 1 };
            if a.tabs[a.tab].loc == shell::RECYCLE_BIN { return 1; }
            let end = if i.dir { None } else { i.name.rfind('.').filter(|e| *e > 0) }.map_or(-1, |e| i.name[..e].encode_utf16().count() as isize);
            a.naming = true;
            PostMessageW(SendMessageW(a.list, 0x1018, 0, 0), 0xB1, 0, end);
        }
        -176 => {
            let i = &(*(l as *const NMLVDISPINFO)).item;
            a.naming = false;
            // Not from in here: the control is still putting its text box away, and Windows may show a question.
            if let Some(r) = a.rows.get(i.item as usize).filter(|_| !i.text.is_null()) { PostMessageW(a.h, crate::WM_RENAME, 0, Box::into_raw(Box::new((a.items[*r as usize].path(), from_ptr(i.text)))) as isize); }
        }
        -179 => { // typing jumps to a name
            #[repr(C)] struct FIND { hdr: NMHDR, start: i32, flags: u32, text: *const u16 }
            let f = &*(l as *const FIND);
            if f.flags & 10 == 0 || a.rows.is_empty() { return -1; }
            let (s, n, from) = (from_ptr(f.text).to_lowercase(), a.rows.len(), f.start.max(0) as usize);
            return (0..n).map(|k| (from + k) % n).find(|r| a.items[a.rows[*r] as usize].name.to_lowercase().starts_with(&s)).map_or(-1, |r| r as isize);
        }
        _ => {}
    }
    0
}

/// Which folder a drop lands in: the one under the mouse, or the open one.
pub unsafe fn drop_place(h: H, pt: POINT, dropped: bool) -> Place {
    let a = app();
    let mut p = pt;
    ScreenToClient(h, &mut p);
    let mut r = RECT::default();
    GetClientRect(h, &mut r);
    let inside = p.x >= 0 && p.y >= 0 && p.x < r.r && p.y < r.b;
    let row = if inside { hit(p) } else { None };
    // Only what can take files counts: folders, drives, programs, shortcuts and zip files.
    let row = row.filter(|r| { let i = &a.items[a.rows[*r] as usize]; let st = SendMessageW(a.list, 0x102C, *r, 2); !(a.dragging && st & 2 != 0) && (i.dir || matches!(i.ext().as_str(), ".exe" | ".lnk" | ".zip")) });
    if row != a.drop_row { if let Some(o) = a.drop_row { state(o, 0, 8); } if let Some(n) = row { state(n, 8, 8); } a.drop_row = row; }
    if !inside { return (0, None); }
    if dropped && row.is_none() { crate::expect_new(false); }
    if dropped { if let Some(r) = row { crate::dropping(&a.items[a.rows[r] as usize].path()); } }
    match row {
        Some(r) => (r as isize + 10, a.items[a.rows[r] as usize].id()),
        // Letting go where the drag began does nothing, unless Ctrl asks for a copy.
        None if a.dragging && GetKeyState(0x11) >= 0 && GetKeyState(2) >= 0 || a.deep => (1, None),
        None => (2, Pidl::parse(&a.tabs[a.tab].loc)),
    }
}

/// Whether a press here begins a selection box: beside a name, or below the last line. Windows itself counts the whole first column as the name.
unsafe fn beside(p: POINT) -> bool {
    let (a, Some(row)) = (app(), hit(p)) else { return true };
    if SendMessageW(a.list, 0x102C, row, 2) & 2 != 0 { return false; }
    let mut r = RECT::default();
    SendMessageW(a.list, 0x100E, row, &mut r as *mut RECT as isize);
    p.x > r.l + (px(12 + 26 + 8) + measure(&a.items[a.rows[row] as usize].name, a.font)).min(width(a.list, 0))
}
/// The top of the first line, which is above the window when the list is scrolled.
unsafe fn top() -> POINT { let mut r = RECT::default(); if SendMessageW(app().list, 0x100E, 0, &mut r as *mut RECT as isize) == 0 { r.t = px(32); } POINT { x: r.l, y: r.t } }

/// Draws a box with the mouse and selects the lines it touches. Shift adds to the selection, Ctrl turns it around.
unsafe fn select_box(h: H, from: POINT) {
    let a = app();
    let (shift, ctrl) = (GetKeyState(0x10) < 0, GetKeyState(0x11) < 0);
    let before: std::collections::HashSet<usize> = if shift || ctrl { let (mut v, mut i) = (vec![], -1isize); loop { i = SendMessageW(h, 0x100C, i as usize, 2); if i < 0 { break v.into_iter().collect(); } v.push(i as usize); } } else { state(usize::MAX, 0, 3); Default::default() };
    let t = top();
    let start = POINT { x: from.x - t.x, y: from.y - t.y };
    let (mut was, mut view, mut m) = (0..0, RECT::default(), MSG::default());
    GetClientRect(h, &mut view);
    a.dragging = true; // no reloading meanwhile
    SetFocus(h);
    SetCapture(h);
    SetTimer(h, 77, 40, std::ptr::null_mut());
    while GetCapture() == h {
        if GetMessageW(&mut m, 0, 0, 0) <= 0 { PostQuitMessage(0); break; }
        if m.msg == 0x202 || m.msg == 0x100 && m.w == 0x1B { break; }
        if m.hwnd != h || m.msg != 0x200 && (m.msg, m.w) != (0x113, 77) { if !(0x200..=0x20D).contains(&m.msg) || m.msg == 0x20A { DispatchMessageW(&m); } continue; }
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        ScreenToClient(h, &mut p);
        // Beyond the edge the list scrolls, faster further out.
        let out = if p.y < px(32) { p.y - px(32) } else { (p.y - view.b).max(0) };
        if m.msg == 0x113 { if out == 0 { continue; } SendMessageW(h, 0x1014, 0, ((out / px(ROW) + out.signum()) * px(ROW)) as isize); }
        let t = top();
        let end = POINT { x: p.x - t.x, y: p.y.clamp(px(32), view.b) - t.y };
        a.boxed = Some((start, end));
        // A box wholly to the right of the columns touches nothing.
        let wide = start.x.min(end.x) < (0..4).map(|c| width(h, c)).sum();
        let now = if wide { (start.y.min(end.y).max(0) / px(ROW)) as usize..((start.y.max(end.y).max(-1) + px(ROW)) / px(ROW)) as usize } else { 0..0 };
        let now = now.start.min(a.rows.len())..now.end.min(a.rows.len());
        if now != was {
            for r in was.start.min(now.start)..was.end.max(now.end) {
                if was.contains(&r) != now.contains(&r) { let b = before.contains(&r); state(r, if if now.contains(&r) { !(ctrl && b) } else { b } { 2 } else { 0 }, 2); }
            }
            was = now;
            crate::selection_changed();
        }
        InvalidateRect(h, null(), 0);
    }
    KillTimer(h, 77);
    ReleaseCapture();
    (a.boxed, a.dragging) = (None, false);
    if !was.is_empty() { state(was.start, 1, 1); }
    crate::selection_changed();
    InvalidateRect(h, null(), 0);
}

unsafe extern "system" fn list_proc(h: H, m: u32, w: usize, l: isize) -> isize {
    let next = || CallWindowProcW(GetWindowLongPtrW(h, -21), h, m, w, l);
    let a = app();
    match m {
        5 => { let r = next(); fit(h); r }
        0x133 => { SetTextColor(w as H, a.theme.ink); SetBkColor(w as H, a.theme.card); a.card }
        // Dragging from beside a name draws a selection box, dragging the name takes the file along.
        0x201 if !a.grid => {
            let p = POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 };
            if !beside(p) { return next(); }
            // Shows the click at once, not only when the button is up.
            let row = hit(p).filter(|_| GetKeyState(0x10) >= 0 && GetKeyState(0x11) >= 0);
            if let Some(r) = row { state(usize::MAX, 0, 3); state(r, 3, 3); crate::selection_changed(); UpdateWindow(h); }
            let mut s = p;
            ClientToScreen(h, &mut s);
            if DragDetect(h, s) != 0 { select_box(h, p); return 0; }
            // It was a click, and the button is up already. A line that is still selected would be renamed.
            if row.is_some() { state(usize::MAX, 0, 3); }
            PostMessageW(h, 0x202, 0, l);
            next()
        }
        0x208 => { if let Some(r) = hit(POINT { x: l as i16 as i32, y: (l >> 16) as i16 as i32 }) { let i = &a.items[a.rows[r] as usize]; if i.dir { crate::new_tab(&i.path(), false); } } 0 }
        // Draws the column titles, which Windows itself would paint black on dark.
        0x4E if (*(l as *const NMHDR)).code == -12 => {
            let d = &*(l as *const NMCUSTOMDRAW);
            let t = a.theme;
            if d.stage == 1 { let mut r = RECT::default(); GetClientRect(d.hdr.from, &mut r); fill(d.dc, &r, t.back); return 0x30; }
            if d.stage != 0x10001 { return 0; }
            let mut b = [0u16; 64];
            let mut q: HDITEM = std::mem::zeroed();
            (q.mask, q.text, q.text_max) = (2, b.as_mut_ptr(), 64);
            SendMessageW(d.hdr.from, 0x120B, d.item, &mut q as *mut HDITEM as isize);
            let sorted = a.sort == d.item;
            fill(d.dc, &d.rc, if d.state & 1 != 0 { t.hover } else { t.back });
            text(d.dc, &(narrow(&b) + if sorted { if a.down { "  ↓" } else { "  ↑" } } else { "" }), RECT { l: d.rc.l + px(12), r: d.rc.r - px(if d.item == 3 { 16 } else { 4 }), ..d.rc }, a.small, if sorted { t.ink } else { t.dim }, if d.item == 3 { RIGHT } else { LEFT });
            fill(d.dc, &RECT { t: d.rc.b - 1, ..d.rc }, t.line);
            4
        }
        _ => next(),
    }
}
unsafe extern "system" fn head_proc(h: H, m: u32, w: usize, l: isize) -> isize {
    let r = CallWindowProcW(GetWindowLongPtrW(h, -21), h, m, w, l);
    if m == 0x1205 { // the header asks how tall it should be
        #[repr(C)] struct Layout { rc: *mut RECT, pos: *mut WINDOWPOS }
        let q = &*(l as *const Layout);
        (*q.pos).cy = px(32);
        (*q.rc).t = px(32);
    }
    r
}
