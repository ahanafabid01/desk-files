// The Windows shell: file operations, right-click menus, drag and drop, thumbnails and places that are not folders on a disk.
// Copying, moving and deleting are left to Windows on purpose: it asks before overwriting, shows progress, can ask for
// administrator rights and puts deleted files in the Recycle Bin. Only copying many files at once is done in fast.rs.
use crate::{folder::Item, late, win::*};
use std::{cell::Cell, ptr::{null, null_mut}, sync::Arc};

#[repr(C)] #[derive(Clone, Copy, PartialEq)] pub struct GUID(pub u32, pub u16, pub u16, pub [u8; 8]);
pub const fn ole(n: u32) -> GUID { GUID(n, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]) }
const fn bhid(n: u32) -> GUID { GUID(n, 0xF559, 0x11D3, [0x8E, 0x3A, 0, 0xC0, 0x4F, 0x68, 0x37, 0xD5]) }
const UNKNOWN: GUID = ole(0);
pub const DROP_TARGET: GUID = ole(0x122);
pub const DATA_OBJECT: GUID = ole(0x10E);
pub const CONTEXT_MENU: GUID = ole(0x214E4);
const CONTEXT_MENU2: GUID = ole(0x214F4);
const CONTEXT_MENU3: GUID = GUID(0xBCFCE0A0, 0xEC17, 0x11D0, [0x8D, 0x10, 0, 0xA0, 0xC9, 0x0F, 0x27, 0x19]);
const SHELL_FOLDER: GUID = ole(0x214E6);
const SHELL_ITEM: GUID = GUID(0x43826D1E, 0xE718, 0x42EE, [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE]);
const SHELL_ITEM2: GUID = GUID(0x7E9FB0D3, 0x919F, 0x4307, [0xAB, 0x2E, 0x9B, 0x18, 0x60, 0x31, 0x0C, 0x93]);
const IMAGE_FACTORY: GUID = GUID(0xBCC18B79, 0xBA16, 0x442F, [0x80, 0xC4, 0x8A, 0x59, 0xC3, 0x0C, 0x46, 0x3B]);
const ENUM_ITEMS: GUID = GUID(0x70629033, 0xE363, 0x4A28, [0xA5, 0x67, 0x0D, 0xB7, 0x80, 0x06, 0xE6, 0xD7]);
const BY_ENUM: GUID = GUID(0x94F60519, 0x2850, 0x4924, [0xAA, 0x5A, 0xD1, 0x5E, 0x84, 0x86, 0x80, 0x39]);
const BY_UI: GUID = bhid(0x3981E225);
const BY_VIEW: GUID = bhid(0x3981E226);
const BY_LINK: GUID = bhid(0x3981E228);
const FILE_OPERATION: GUID = GUID(0x3AD05575, 0x8857, 0x4850, [0x92, 0x77, 0x11, 0xB8, 0x5B, 0xDB, 0x8E, 0x09]);
const FILE_OPERATION_I: GUID = GUID(0x947AAB5F, 0x0A5C, 0x4C13, [0xB4, 0xD6, 0x4B, 0xF7, 0x83, 0x6F, 0xC9, 0xF8]);
const DRAG_HELPER: GUID = GUID(0x4657278A, 0x411B, 0x11D2, [0x83, 0x9A, 0, 0xC0, 0x4F, 0xD9, 0x18, 0xD0]);
const DROP_HELPER_I: GUID = GUID(0x4657278B, 0x411B, 0x11D2, [0x83, 0x9A, 0, 0xC0, 0x4F, 0xD9, 0x18, 0xD0]);

#[repr(C)] struct PKEY(GUID, u32);
const fn basic(n: u32) -> PKEY { PKEY(GUID(0xB725F130, 0x47EF, 0x101A, [0xA5, 0xF1, 0x02, 0x60, 0x8C, 0x9E, 0xEB, 0xAC]), n) }
const fn bin(n: u32) -> PKEY { PKEY(GUID(0x9B174B33, 0x40FF, 0x11D2, [0xA2, 0x7E, 0, 0xC0, 0x4F, 0xC3, 0x08, 0x71]), n) }

pub const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
pub const NETWORK: &str = "::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}";

/// Calls a method of a COM object by its place in the table.
#[macro_export] macro_rules! com { ($p:expr, $i:expr $(, $a:expr => $t:ty)*) => {
    std::mem::transmute::<Ptr, unsafe extern "system" fn(Ptr $(, $t)*) -> i32>(*(*($p.0 as *const *const Ptr)).add($i))($p.0 $(, $a)*)
} }

/// A COM object that releases itself.
pub struct Com(pub Ptr);
impl Drop for Com { fn drop(&mut self) { if !self.0.is_null() { unsafe { com!(self, 2); } } } }
impl Com {
    unsafe fn ask(&self, id: &GUID) -> Option<Com> { let mut o = Com(null_mut()); (com!(self, 0, id => *const GUID, &mut o.0 => *mut Ptr) >= 0 && !o.0.is_null()).then_some(o) }
    /// What an item or a group of items offers: a menu, data to copy, a place to drop.
    unsafe fn bind(&self, by: &GUID, id: &GUID) -> Option<Com> { let mut o = Com(null_mut()); (com!(self, 3, null_mut() => Ptr, by => *const GUID, id => *const GUID, &mut o.0 => *mut Ptr) >= 0 && !o.0.is_null()).then_some(o) }
    pub fn ui(&self, id: &GUID) -> Option<Com> { unsafe { self.bind(&BY_UI, id) } }
    pub fn name(&self, kind: u32) -> Option<String> { unsafe { let mut s = null_mut(); (com!(self, 5, kind => u32, &mut s => *mut *mut u16) >= 0).then(|| take(s)) } }
    fn text(&self, k: &PKEY) -> String { unsafe { let mut s = null_mut(); if com!(self, 17, k => *const PKEY, &mut s => *mut *mut u16) >= 0 { take(s) } else { String::new() } } }
    fn time(&self, k: &PKEY) -> u64 { unsafe { let mut v = 0u64; com!(self, 15, k => *const PKEY, &mut v => *mut u64); v } }
    fn big(&self, k: &PKEY) -> u64 { unsafe { let mut v = 0u64; com!(self, 19, k => *const PKEY, &mut v => *mut u64); v } }
}
unsafe fn take(s: *mut u16) -> String { let t = from_ptr(s); CoTaskMemFree(s.cast()); t }

/// The shell's name for anything it can show, including things that have no path.
pub struct Pidl(Ptr);
unsafe impl Send for Pidl {}
impl Drop for Pidl { fn drop(&mut self) { unsafe { CoTaskMemFree(self.0) } } }
impl Pidl {
    pub fn ptr(&self) -> Ptr { self.0 }
    /// Something in this folder, by the short name the shell uses there.
    pub unsafe fn child(&self, item: Ptr) -> Option<Pidl> { let p = late!("shell32.dll", ILCombine(Ptr, Ptr) -> Ptr)?(self.0, item); (!p.is_null()).then_some(Pidl(p)) }
    pub fn parse(s: &str) -> Option<Pidl> { unsafe { let (mut p, mut a) = (null_mut(), 0); (SHParseDisplayName(wide(s).as_ptr(), null_mut(), &mut p, 0, &mut a) >= 0 && !p.is_null()).then_some(Pidl(p)) } }
    pub fn item(&self) -> Option<Com> { unsafe { let mut o = Com(null_mut()); (SHCreateItemFromIDList(self.0, &SHELL_ITEM, &mut o.0) >= 0).then_some(o) } }
    fn of(c: &Com) -> Option<Pidl> { unsafe { let mut p = null_mut(); (SHGetIDListFromObject(c.0, &mut p) >= 0).then_some(Pidl(p)) } }
}
pub const WINDOWS: GUID = GUID(0x9BA05972, 0xF6A8, 0x11CF, [0xA4, 0x42, 0, 0xA0, 0xC9, 0x0A, 0x8F, 0x39]);
pub const WINDOWS_I: GUID = GUID(0x85CB6900, 0x4D95, 0x11CF, [0x96, 0x0C, 0, 0x80, 0xC7, 0xF4, 0xEE, 0x85]);
pub const PROVIDER: GUID = GUID(0x6D5140C1, 0x7436, 0x11CE, [0x80, 0x34, 0, 0xAA, 0, 0x60, 0x09, 0xFA]);
pub const BROWSER: GUID = GUID(0x4C96BE40, 0x915C, 0x11CF, [0x99, 0xD3, 0, 0xAA, 0, 0x4A, 0xE8, 0x37]);
const FOLDER_VIEW: GUID = GUID(0xCDE725B0, 0xCCC9, 0x4519, [0x91, 0x7E, 0x32, 0x5D, 0x72, 0xFA, 0xB4, 0xCE]);
/// The places open in a File Explorer window, one per tab, each with the first selected file. Empty while it is still opening.
pub fn explorer_tabs(top: H) -> Vec<(String, Option<String>)> {
    const PERSIST: GUID = GUID(0x1AC3D9F0, 0x175C, 0x11D1, [0x95, 0xBE, 0, 0x60, 0x97, 0x97, 0xEA, 0x4F]);
    const ITEMS: GUID = GUID(0xB63EA76D, 0x1F85, 0x456F, [0xA1, 0x9C, 0x48, 0x15, 0x9E, 0xFA, 0x85, 0x8B]);
    unsafe {
        let root = |h: H| late!("user32.dll", GetAncestor(H, u32) -> H).map_or(0, |f| f(h, 2));
        let (mut all, mut n) = (Com(null_mut()), 0i32);
        if CoCreateInstance(&WINDOWS, null_mut(), 0x17, &WINDOWS_I, &mut all.0) < 0 || com!(all, 7, &mut n => *mut i32) < 0 { return vec![]; }
        let one = |i: i32| -> Option<Option<(String, Option<String>)>> {
            let index = [3u64, i as u32 as u64, 0]; // a VARIANT with a whole number
            let mut w = Com(null_mut());
            if com!(all, 8, index.as_ptr() => *const u64, &mut w.0 => *mut Ptr) < 0 || w.0.is_null() { return None; }
            let (mut b, mut h) = (Com(null_mut()), 0);
            if com!(w.ask(&PROVIDER)?, 3, &BROWSER => *const GUID, &ole(0x214E2) => *const GUID, &mut b.0 => *mut Ptr) < 0 || com!(b, 3, &mut h => *mut H) < 0 || root(h) != top { return None; }
            // From here on it is one of ours; what is missing now comes in a moment.
            Some((|| {
                let (mut v, mut f, mut id, mut s) = (Com(null_mut()), Com(null_mut()), null_mut(), Com(null_mut()));
                if com!(b, 15, &mut v.0 => *mut Ptr) < 0 || v.0.is_null() { return None; }
                let v = v.ask(&FOLDER_VIEW)?;
                if com!(v, 5, &PERSIST => *const GUID, &mut f.0 => *mut Ptr) < 0 || com!(f, 5, &mut id => *mut Ptr) < 0 || id.is_null() { return None; }
                let loc = Pidl(id).item()?.name(0x8002_8000)?;
                let mut first = Com(null_mut());
                let picked = com!(v, 8, 1 => u32, &ITEMS => *const GUID, &mut s.0 => *mut Ptr) >= 0 && !s.0.is_null() && com!(s, 8, 0 => u32, &mut first.0 => *mut Ptr) >= 0 && !first.0.is_null();
                Some((loc, if picked { first.name(0x8002_8000) } else { None }))
            })())
        };
        (0..n).filter_map(one).collect::<Option<Vec<_>>>().unwrap_or_default()
    }
}

/// Several items as one, even from different folders.
pub fn group(p: &[Pidl]) -> Option<Com> {
    let list: Vec<Ptr> = p.iter().map(|p| p.0).collect();
    unsafe { let mut o = Com(null_mut()); (!list.is_empty() && SHCreateShellItemArrayFromIDLists(list.len() as u32, list.as_ptr(), &mut o.0) >= 0).then_some(o) }
}

pub fn title(loc: &str) -> Option<String> { Pidl::parse(loc)?.item()?.name(0) }

/// Places that are not a folder on a disk: This PC, the Recycle Bin, the network, phones and zip files.
pub fn read(loc: &str) -> Result<Vec<Item>, String> {
    unsafe {
        let gone = || "This place was not found. It may have been moved, renamed or disconnected.".to_string();
        let place = Pidl::parse(loc).and_then(|p| p.item()).ok_or_else(gone)?;
        let all = place.bind(&BY_ENUM, &ENUM_ITEMS).ok_or("This place cannot be opened. If it is a drive, check that something is in it.")?;
        let (virt, deleted) = (loc.starts_with("::"), loc == RECYCLE_BIN);
        let mut out = vec![];
        while let Some(c) = next(&all) {
            let Some(c) = c.ask(&SHELL_ITEM2) else { continue };
            let mut attr = 0u32;
            com!(c, 6, 0x2040_0000 => u32, &mut attr => *mut u32);
            let path = c.name(0x8002_8000).unwrap_or_default();
            let (mut size, mut total) = (c.big(&basic(12)), 0);
            let drive = virt && path.len() == 3 && path.ends_with(":\\");
            if drive { (size, total) = space(&path); }
            out.push(Item {
                // Deleted files are called by their whole old path, which the next column shows anyway.
                name: c.name(if virt { 0 } else { 0x8001_8001 }).map(|n| if deleted { n.rsplit('\\').next().unwrap_or("").into() } else { n }).unwrap_or_default(), at: Arc::from(path.as_str()),
                dir: attr & 0x2040_0000 == 0x2000_0000, size, total, time: c.time(&if deleted { bin(3) } else { basic(14) }), attrs: 0,
                note: c.text(&if deleted { bin(2) } else { basic(4) }), pidl: Pidl::of(&c),
            });
        }
        Ok(out)
    }
}
unsafe fn next(all: &Com) -> Option<Com> { let mut c = Com(null_mut()); (com!(all, 3, 1 => u32, &mut c.0 => *mut Ptr, null_mut() => *mut u32) == 0).then_some(c) }

/// The folders pinned to Quick access: name, path, and the item there, which is the one that can be unpinned.
pub fn pinned() -> Vec<(String, String, Pidl)> {
    let mut out = vec![];
    unsafe {
        let Some(all) = Pidl::parse("shell:::{679F85CB-0220-4080-B29B-5540CC05AAB6}").and_then(|p| p.item()).and_then(|p| p.bind(&BY_ENUM, &ENUM_ITEMS)) else { return out };
        while let Some(c) = next(&all) {
            let Some(c) = c.ask(&SHELL_ITEM2) else { continue };
            let mut on = 0;
            com!(c, 20, &PKEY(GUID(0x30C8EEF4, 0xA832, 0x41E2, [0xAB, 0x32, 0xE3, 0xC3, 0xCA, 0x28, 0xFD, 0x29]), 4) => *const PKEY, &mut on => *mut i32);
            if let (true, Some(n), Some(p), Some(id)) = (on != 0, c.name(0), c.name(0x8002_8000), Pidl::of(&c)) { out.push((n, p, id)); }
        }
    }
    out
}
/// Adds a folder to Quick access or takes it out. File Explorer and the Open and Save windows of Windows use the same list.
pub fn pin(path: &str, on: bool) -> bool {
    let has = pinned().into_iter().find(|p| p.1.eq_ignore_ascii_case(path));
    if has.is_some() == on { return true; }
    has.map(|p| p.2).or_else(|| Pidl::parse(path)).and_then(|p| p.item()).is_some_and(|i| verb(&i, 0, if on { "pintohome" } else { "unpinfromhome" }, false))
}

/// Free and total space.
pub fn space(path: &str) -> (u64, u64) { unsafe { let (mut a, mut t) = (0, 0); GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut a, &mut t, null_mut()); (a, t) } }

/// The folder or file a shortcut points to.
pub fn link(path: &str) -> Option<String> { unsafe { Pidl::parse(path)?.item()?.bind(&BY_LINK, &SHELL_ITEM)?.name(0x8002_8000) } }

/// A picture of the file, or its icon. The caller owns the bitmap.
pub fn image(p: &Pidl, size: i32, icon_only: bool) -> H {
    #[repr(C)] struct SIZE(i32, i32);
    unsafe {
        let Some(f) = p.item().and_then(|i| i.ask(&IMAGE_FACTORY)) else { return 0 };
        let mut b = 0;
        if com!(f, 3, SIZE(size, size) => SIZE, if icon_only { 4 } else { 0 } => u32, &mut b => *mut H) < 0 { return 0; }
        // Some pictures come without transparency, which would make them invisible.
        let mut i: BITMAP = std::mem::zeroed();
        GetObjectW(b, size_of::<BITMAP>() as i32, &mut i);
        if i.bpp == 32 && !i.bits.is_null() {
            let px = std::slice::from_raw_parts_mut(i.bits.cast::<u32>(), (i.w * i.h) as usize);
            if px.iter().all(|p| p >> 24 == 0) { px.iter_mut().for_each(|p| *p |= 0xFF00_0000); }
            // Icons come with full colours, previews with colours already faded by their transparency. Drawing needs the second.
            let faded = |p: &u32| { let a = p >> 24; p & 255 <= a && p >> 8 & 255 <= a && p >> 16 & 255 <= a };
            if !px.iter().all(faded) { for p in px { let a = *p >> 24; let f = |s: u32| ((*p >> s & 255) * a + 127) / 255 << s; *p = a << 24 | f(0) | f(8) | f(16); } }
        }
        b
    }
}

#[repr(C)] struct INVOKE { size: u32, mask: u32, hwnd: H, verb: *const u8, params: *const u8, dir: *const u8, show: i32, hotkey: u32, icon: H, title: *const u8, verb_w: *const u16, params_w: *const u16, dir_w: *const u16, title_w: *const u16, at: POINT }
unsafe fn invoke(m: &Com, h: H, verb: *const u16, at: POINT, shift: bool) -> bool {
    let mut i: INVOKE = std::mem::zeroed();
    let small = if (verb as usize) < 0x10000 { vec![] } else { from_ptr(verb).into_bytes().into_iter().chain([0]).collect::<Vec<u8>>() };
    // Unicode, and the place of the click for the dialogs. Shift means deleting without the Recycle Bin.
    (i.size, i.mask, i.hwnd, i.show, i.at) = (size_of::<INVOKE>() as u32, 0x4000 | 0x2000_0000 | if shift { 0x1000_0000 } else { 0 }, h, 1, at);
    (i.verb, i.verb_w) = (if small.is_empty() { verb.cast() } else { small.as_ptr() }, verb);
    com!(m, 4, &i => *const INVOKE) >= 0
}

/// Runs a command by name on items, or on a folder: copy, cut, paste, delete, properties.
pub fn verb(on: &Com, h: H, name: &str, shift: bool) -> bool {
    unsafe {
        let Some(m) = on.ui(&CONTEXT_MENU) else { return false };
        let p = CreatePopupMenu();
        com!(m, 3, p => H, 0 => u32, 1 => u32, 0x7FFF => u32, 0 => u32);
        let ok = invoke(&m, h, wide(name).as_ptr(), POINT::default(), shift);
        DestroyMenu(p);
        ok
    }
}
/// What a double-click does.
pub fn open_default(on: &Com, h: H) -> bool {
    unsafe {
        let Some(m) = on.ui(&CONTEXT_MENU) else { return false };
        let p = CreatePopupMenu();
        com!(m, 3, p => H, 0 => u32, 1 => u32, 0x7FFF => u32, 1 => u32);
        let id = late!("user32.dll", GetMenuDefaultItem(H, u32, u32) -> u32).map_or(u32::MAX, |f| f(p, 0, 0));
        let ok = id != u32::MAX && id > 0 && invoke(&m, h, (id - 1) as usize as *const u16, POINT::default(), false);
        DestroyMenu(p);
        ok
    }
}

thread_local! { static MENU: Cell<Ptr> = const { Cell::new(null_mut()) }; static MENU3: Cell<bool> = const { Cell::new(false) }; }
/// Lets the open right-click menu fill and draw its own submenus.
pub unsafe fn menu_message(m: u32, w: usize, l: isize) -> Option<isize> {
    let p = MENU.get();
    if p.is_null() || !(matches!(m, 0x117 | 0x120) || matches!(m, 0x2B | 0x2C) && w == 0) { return None; }
    let c = std::mem::ManuallyDrop::new(Com(p));
    let mut r = 0isize;
    if MENU3.get() { com!(c, 7, m => u32, w => usize, l => isize, &mut r => *mut isize); } else { com!(c, 6, m => u32, w => usize, l => isize); }
    Some(if m == 0x120 { r } else if m == 0x117 { 0 } else { 1 })
}

/// Shows the right-click menu Windows would show, with our own lines above it. Gives back the number of our line,
/// or the name of a command that the window has to do itself.
pub fn menu(on: &Com, background: bool, h: H, at: POINT, own: H, shift: bool) -> Result<usize, String> {
    unsafe {
        let m = if background { on.bind(&BY_VIEW, &CONTEXT_MENU) } else { on.ui(&CONTEXT_MENU) };
        if let Some(m) = &m { com!(m, 3, own => H, 0xFFFF_FFFF => u32, 0x100 => u32, 0x7FFF => u32, 0x14 | if shift { 0x100 } else { 0 } => u32); }
        // Our own line for Quick access is at the top; one is enough.
        if let Some(m) = &m {
            for i in (0..GetMenuItemCount(own)).rev() {
                let (id, mut b) = (GetMenuItemID(own, i) as usize, [0u16; 64]);
                if (0x100..0x7FFF).contains(&id) && com!(m, 5, id - 0x100 => usize, 4 => u32, null_mut() => Ptr, b.as_mut_ptr() => *mut u16, 64 => u32) >= 0 && matches!(narrow(&b).as_str(), "pintohome" | "unpinfromhome") { DeleteMenu(own, i as u32, 0x400); }
            }
        }
        let three = m.as_ref().and_then(|m| m.ask(&CONTEXT_MENU3));
        MENU3.set(three.is_some());
        let sub = three.or_else(|| m.as_ref().and_then(|m| m.ask(&CONTEXT_MENU2)));
        MENU.set(sub.as_ref().map_or(null_mut(), |s| s.0));
        let id = TrackPopupMenu(own, 0x102, at.x, at.y, 0, h, null()) as usize;
        MENU.set(null_mut());
        if id < 0x100 { return Ok(id); }
        let m = m.unwrap();
        let mut b = [0u16; 128];
        if com!(m, 5, id - 0x100 => usize, 4 => u32, null_mut() => Ptr, b.as_mut_ptr() => *mut u16, 128 => u32) >= 0 {
            let v = narrow(&b).to_lowercase();
            if matches!(v.as_str(), "rename" | "open" | "opennewtab" | "opennewwindow" | "opennewprocess" | "cut" | "copy" | "paste" | "delete") { return Err(v); }
        }
        invoke(&m, h, (id - 0x100) as *const u16, at, shift);
        Ok(0)
    }
}

/// Renames through the shell, which explains what is wrong if it cannot be done.
pub fn rename(p: &Pidl, h: H, to: &str) -> bool {
    unsafe {
        let (mut f, mut child) = (Com(null_mut()), null_mut());
        SHBindToParent(p.0, &SHELL_FOLDER, &mut f.0, &mut child) >= 0 && com!(f, 12, h => H, child => Ptr, wide(to).as_ptr() => *const u16, 0x8001 => u32, null_mut() => *mut Ptr) == 0
    }
}
/// Lets Windows copy or move files, with its questions and its progress.
pub fn transfer(files: &[String], to: &str, moves: bool) {
    unsafe {
        let mut o = Com(null_mut());
        let Some(dest) = Pidl::parse(to).and_then(|p| p.item()) else { return };
        if CoCreateInstance(&FILE_OPERATION, null_mut(), 0x17, &FILE_OPERATION_I, &mut o.0) < 0 { return; }
        // In the folder it is already in, a copy gets a new name.
        let same = files.iter().all(|f| crate::folder::parent(f).is_some_and(|p| p.eq_ignore_ascii_case(to)));
        com!(o, 5, 0x240 | if same && !moves { 8 } else { 0 } => u32);
        for f in files { if let Some(i) = Pidl::parse(f).and_then(|p| p.item()) { com!(o, if moves { 14 } else { 16 }, i.0 => Ptr, dest.0 => Ptr, null() => *const u16, null_mut() => Ptr); } }
        com!(o, 21);
    }
}
pub fn changed(folder: &str) { unsafe { SHChangeNotify(0x1000, 5, wide(folder).as_mut_ptr().cast(), null_mut()); } }

#[repr(C)] struct FORMAT { kind: u16, device: Ptr, aspect: u32, index: i32, medium: u32 }
#[repr(C)] struct MEDIUM { kind: u32, data: H, owner: Ptr }
/// The files on the clipboard or in a drag. Empty if they are not on a disk, like photos on a phone.
unsafe fn files_in(d: &Com) -> Vec<String> {
    let mut m = MEDIUM { kind: 0, data: 0, owner: null_mut() };
    if com!(d, 3, &FORMAT { kind: 15, device: null_mut(), aspect: 1, index: -1, medium: 1 } => *const FORMAT, &mut m => *mut MEDIUM) < 0 { return vec![]; }
    let mut out = vec![];
    if let Some(f) = late!("shell32.dll", DragQueryFileW(H, u32, *mut u16, u32) -> u32) { for i in 0..f(m.data, u32::MAX, null_mut(), 0) { let mut b = vec![0u16; f(m.data, i, null_mut(), 0) as usize + 1]; f(m.data, i, b.as_mut_ptr(), b.len() as u32); out.push(narrow(&b)); } }
    late!("ole32.dll", ReleaseStgMedium(*mut MEDIUM) -> i32).map(|f| f(&mut m));
    out
}
/// Pastes the fast way if that is possible.
pub fn paste(to: &str) -> bool {
    unsafe {
        let mut d = Com(null_mut());
        if late!("ole32.dll", OleGetClipboard(*mut Ptr) -> i32).is_none_or(|f| f(&mut d.0) < 0) { return false; }
        let kind = late!("user32.dll", RegisterClipboardFormatW(*const u16) -> u32).map_or(0, |f| f(wide("Preferred DropEffect").as_ptr())) as u16;
        let (mut m, mut moves) = (MEDIUM { kind: 0, data: 0, owner: null_mut() }, false);
        if com!(d, 3, &FORMAT { kind, device: null_mut(), aspect: 1, index: -1, medium: 1 } => *const FORMAT, &mut m => *mut MEDIUM) >= 0 {
            let p = GlobalLock(m.data) as *const u32;
            if !p.is_null() { moves = *p & 2 != 0; GlobalUnlock(m.data); }
            late!("ole32.dll", ReleaseStgMedium(*mut MEDIUM) -> i32).map(|f| f(&mut m));
        }
        let ok = crate::fast::start(files_in(&d), to, moves);
        if ok && moves { late!("ole32.dll", OleSetClipboard(Ptr) -> i32).map(|f| f(null_mut())); } // what was cut can be pasted once
        ok
    }
}
/// Some programs delete the files as soon as the drop is over, so a drop is only copied in the background when it comes from a file
/// manager, which is in front while it is being dragged from. Files out of a zip folder are temporary there too.
unsafe fn stays(d: &Com) -> bool {
    let front = late!("user32.dll", GetForegroundWindow() -> H).map_or(0, |f| f());
    let temp = std::env::temp_dir().display().to_string().to_lowercase();
    ["DeskFiles", "CabinetWClass"].contains(&crate::takeover::class(front).as_str()) && !files_in(d).iter().any(|f| f.to_lowercase().starts_with(&temp))
}
/// Takes a drop the fast way if that is possible.
unsafe fn drop_fast(d: &Com, to: Option<Pidl>, effect: u32) -> bool {
    (effect == 1 || effect == 2) && to.and_then(|p| p.item()).and_then(|i| i.name(0x8005_8000)).is_some_and(|to| crate::fast::start(files_in(d), &to, effect == 2))
}
/// A new folder or empty file. Windows picks "New folder (2)" when the name is taken.
pub fn create(folder: &Pidl, h: H, name: &str, dir: bool) -> bool {
    unsafe {
        let mut o = Com(null_mut());
        let Some(to) = folder.item() else { return false };
        if CoCreateInstance(&FILE_OPERATION, null_mut(), 0x17, &FILE_OPERATION_I, &mut o.0) < 0 { return false; }
        com!(o, 5, 0x2000_0248 => u32);
        com!(o, 9, h => H);
        com!(o, 20, to.0 => Ptr, if dir { 0x10 } else { 0x80 } => u32, wide(name).as_ptr() => *const u16, null() => *const u16, null_mut() => Ptr) >= 0 && com!(o, 21) >= 0
    }
}

pub fn drag(on: &Com, h: H) {
    unsafe {
        let Some(d) = on.ui(&DATA_OBJECT) else { return };
        let mut done = 0;
        if let Some(f) = late!("shell32.dll", SHDoDragDrop(H, Ptr, Ptr, u32, *mut u32) -> i32) { f(h, d.0, null_mut(), 7, &mut done); }
    }
}

/// Asks to be told when something in this place changes.
pub fn watch(h: H, msg: u32, p: &Pidl) -> u32 {
    #[repr(C)] struct ENTRY(Ptr, i32);
    unsafe { late!("shell32.dll", SHChangeNotifyRegister(H, i32, i32, u32, i32, *const ENTRY) -> u32).map_or(0, |f| f(h, 3, 0x0003_9F1F, msg, 1, &ENTRY(p.0, 0))) }
}
pub fn unwatch(id: u32) { unsafe { if id != 0 { if let Some(f) = late!("shell32.dll", SHChangeNotifyDeregister(u32) -> i32) { f(id); } } } }

/// Where a drop would go: a number that says which place it is, and that place.
pub type Place = (isize, Option<Pidl>);
/// Receives files dragged over a window and passes them on to the folder below, so dropping works as everywhere in Windows.
#[repr(C)] struct Target { table: *const [usize; 7], win: H, find: unsafe fn(H, POINT, bool) -> Place, over: isize, to: Option<Com>, data: Ptr, helper: Option<Com> }

unsafe extern "system" fn t_query(t: Ptr, id: *const GUID, out: *mut Ptr) -> i32 { if *id == UNKNOWN || *id == DROP_TARGET { *out = t; 0 } else { *out = null_mut(); 0x8000_4002u32 as i32 } }
unsafe extern "system" fn t_count(_: Ptr) -> u32 { 1 } // lives as long as the window
unsafe fn t_move(t: &mut Target, keys: u32, pt: POINT, effect: *mut u32) {
    let (id, place) = (t.find)(t.win, pt, false);
    let allowed = *effect;
    if id != t.over {
        if let Some(old) = t.to.take() { com!(old, 5); }
        t.over = id;
        t.to = place.and_then(|p| p.item()).and_then(|i| i.ui(&DROP_TARGET));
        if let Some(n) = &t.to { com!(n, 3, t.data => Ptr, keys => u32, pt => POINT, effect => *mut u32); }
    }
    *effect = allowed;
    match &t.to { Some(n) => { com!(n, 4, keys => u32, pt => POINT, effect => *mut u32); } None => *effect = 0 }
}
unsafe extern "system" fn t_enter(t: *mut Target, data: Ptr, keys: u32, pt: POINT, effect: *mut u32) -> i32 {
    let t = &mut *t;
    (t.over, t.to, t.data) = (-1, None, data);
    t_move(t, keys, pt, effect);
    if let Some(h) = &t.helper { com!(h, 3, t.win => H, data => Ptr, &pt => *const POINT, *effect => u32); }
    0
}
unsafe extern "system" fn t_over(t: *mut Target, keys: u32, pt: POINT, effect: *mut u32) -> i32 {
    let t = &mut *t;
    t_move(t, keys, pt, effect);
    if let Some(h) = &t.helper { com!(h, 5, &pt => *const POINT, *effect => u32); }
    0
}
unsafe extern "system" fn t_leave(t: *mut Target) -> i32 {
    let t = &mut *t;
    if let Some(old) = t.to.take() { com!(old, 5); }
    if let Some(h) = &t.helper { com!(h, 4); }
    (t.find)(t.win, POINT { x: -32000, y: -32000 }, false);
    0
}
unsafe extern "system" fn t_drop(t: *mut Target, data: Ptr, keys: u32, pt: POINT, effect: *mut u32) -> i32 {
    let t = &mut *t;
    if let Some(h) = &t.helper { com!(h, 6, data => Ptr, &pt => *const POINT, *effect => u32); }
    let allowed = *effect;
    t_move(t, keys, pt, effect);
    // Dragged with the right button, Windows shows a menu with what to do.
    let d = std::mem::ManuallyDrop::new(Com(data));
    if keys & 2 == 0 && *effect != 0 && stays(&d) && drop_fast(&d, (t.find)(t.win, pt, false).1, *effect) {
        (t.find)(t.win, pt, true);
        if let Some(n) = t.to.take() { com!(n, 5); }
        if *effect == 2 { *effect = 0; } // the files are moved here, so nobody else may delete them
    }
    else if *effect != 0 { *effect = allowed; (t.find)(t.win, pt, true); if let Some(n) = t.to.take() { com!(n, 6, data => Ptr, keys => u32, pt => POINT, effect => *mut u32); } }
    else if let Some(n) = t.to.take() { com!(n, 5); }
    (t.find)(t.win, POINT { x: -32000, y: -32000 }, false);
    0
}
/// `find` says which place is under the mouse. It is called with a point far outside when the drag is over.
pub fn accept_drops(win: H, find: unsafe fn(H, POINT, bool) -> Place) {
    static TABLE: std::sync::OnceLock<[usize; 7]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| [t_query as *const () as usize, t_count as *const () as usize, t_count as *const () as usize, t_enter as *const () as usize, t_over as *const () as usize, t_leave as *const () as usize, t_drop as *const () as usize]);
    unsafe {
        let mut helper = Com(null_mut());
        CoCreateInstance(&DRAG_HELPER, null_mut(), 1, &DROP_HELPER_I, &mut helper.0);
        let t = Box::leak(Box::new(Target { table, win, find, over: -1, to: None, data: null_mut(), helper: (!helper.0.is_null()).then_some(helper) }));
        if let Some(f) = late!("ole32.dll", RegisterDragDrop(H, *mut Target) -> i32) { f(win, t); }
    }
}

/// Keeps the program alive until copies that are still running have finished, even after its window was closed.
pub struct Busy { count: Box<i32>, mark: Com }
pub fn busy() -> Busy {
    let mut b = Busy { count: Box::new(0), mark: Com(null_mut()) };
    unsafe {
        if let Some(f) = late!("shlwapi.dll", SHCreateThreadRef(*mut i32, *mut Ptr) -> i32) { f(&mut *b.count, &mut b.mark.0); }
        if let Some(f) = late!("shlwapi.dll", SHSetThreadRef(Ptr) -> i32) { f(b.mark.0); }
        if let Some(f) = late!("shcore.dll", SetProcessReference(Ptr) -> i32) { f(b.mark.0); }
    }
    b
}
impl Busy {
    pub fn finish(mut self) {
        unsafe {
            if let Some(f) = late!("shlwapi.dll", SHSetThreadRef(Ptr) -> i32) { f(null_mut()); }
            if let Some(f) = late!("shcore.dll", SetProcessReference(Ptr) -> i32) { f(null_mut()); }
            drop(std::mem::replace(&mut self.mark, Com(null_mut())));
            let mut m = MSG::default();
            while std::ptr::read_volatile(&*self.count) > 0 && GetMessageW(&mut m, 0, 0, 0) != -1 { TranslateMessage(&m); DispatchMessageW(&m); }
        }
    }
}
impl Pidl {
    pub fn copy(&self) -> Option<Pidl> { unsafe { let p = late!("shell32.dll", ILClone(Ptr) -> Ptr)?(self.0); (!p.is_null()).then_some(Pidl(p)) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    static TO: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    unsafe fn place(_: H, p: POINT, _: bool) -> Place { if p.x < 0 { (0, None) } else { (1, Pidl::parse(&TO.lock().unwrap())) } }
    fn wait(p: &std::path::Path) -> bool {
        let start = std::time::Instant::now();
        let mut m = MSG::default();
        while !p.exists() && start.elapsed().as_secs() < 5 { unsafe { if let Some(f) = late!("user32.dll", PeekMessageW(*mut MSG, H, u32, u32, u32) -> i32) { while f(&mut m, 0, 0, 0, 1) != 0 { DispatchMessageW(&m); } } } std::thread::sleep(std::time::Duration::from_millis(20)); }
        p.exists()
    }
    /// Makes a folder, renames it, drops a file into it, pastes another and finds them by asking the shell.
    #[test] fn works_with_real_files() {
        unsafe {
            OleInitialize(null_mut());
            let d = std::env::temp_dir().join(format!("deskfiles-shell-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let s = |n: &str| d.join(n).display().to_string();
            assert!(create(&Pidl::parse(&d.display().to_string()).unwrap(), 0, "New folder", true) && create(&Pidl::parse(&d.display().to_string()).unwrap(), 0, "New folder", true));
            assert!(d.join("New folder").is_dir() && d.join("New folder (2)").is_dir());
            assert!(rename(&Pidl::parse(&s("New folder (2)")).unwrap(), 0, "In.box") && d.join("In.box").is_dir());

            std::fs::write(d.join("a.txt"), "hello").unwrap();
            *TO.lock().unwrap() = s("In.box");
            let data = group(&[Pidl::parse(&s("a.txt")).unwrap()]).unwrap().ui(&DATA_OBJECT).unwrap();
            let mut t = Target { table: null(), win: 0, find: place, over: -1, to: None, data: null_mut(), helper: None };
            let (mut e, p) = (7, POINT { x: 5, y: 5 });
            t_enter(&mut t, data.0, 9, p, &mut e); assert_eq!(e, 1, "with Ctrl a drop copies");
            e = 7; t_over(&mut t, 1, p, &mut e); assert_eq!(e, 2, "on the same drive a drop moves");
            e = 7; t_over(&mut t, 9, p, &mut e);
            e = 7; t_drop(&mut t, data.0, 9, p, &mut e);
            assert!(wait(&d.join(r"In.box\a.txt")) && d.join("a.txt").exists());

            // Many files take the fast way, and a move on the same drive never does.
            let many: Vec<_> = (0..30).map(|i| { std::fs::write(d.join(format!("m{i}")), "x").unwrap(); Pidl::parse(&s(&format!("m{i}"))).unwrap() }).collect();
            let data = group(&many).unwrap().ui(&DATA_OBJECT).unwrap();
            assert!(!drop_fast(&data, Pidl::parse(&s("New folder")), 2) && drop_fast(&data, Pidl::parse(&s("New folder")), 1));
            assert!((0..30).all(|i| wait(&d.join(format!(r"New folder\m{i}")))) && d.join("m0").exists());

            let seen = read(&s("In.box")).unwrap();
            assert_eq!((seen.len(), seen[0].name.as_str(), seen[0].size, seen[0].dir), (1, "a.txt", 5, false));
            assert_ne!(image(seen[0].pidl.as_ref().unwrap(), 32, true), 0);
            assert!(!read(THIS_PC).unwrap().is_empty());
            std::fs::remove_dir_all(&d).unwrap();
        }
    }
    /// Changes the real Quick access list for a moment, so only by hand: cargo test quick_access -- --ignored
    #[test] #[ignore] fn quick_access() {
        unsafe { OleInitialize(null_mut()); }
        let all = || pinned().into_iter().map(|p| p.1).collect::<Vec<_>>();
        let (before, t) = (all(), std::env::temp_dir().join("Desk Files quick access"));
        std::fs::create_dir_all(&t).unwrap();
        let t = t.to_str().unwrap();
        assert!(pin(t, true)); assert!(all().iter().any(|p| p.eq_ignore_ascii_case(t)));
        assert!(pin(t, true)); assert_eq!(all().len(), before.len() + 1);
        assert!(pin(t, false)); assert_eq!(all(), before);
        std::fs::remove_dir(t).unwrap();
    }
}
