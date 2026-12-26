// "Show in folder" in other programs opens the folder with Desk Files, then asks the window that opened to select the file. It waits up to
// 20 seconds for a File Explorer window, so this answers in its place: for a moment after opening, Desk Files is on Windows' list of folder
// windows, with only the few functions that are asked for. Everything else says "not here".
use crate::{com, late, shell::{ole, Com, Pidl, GUID, PROVIDER, WINDOWS, WINDOWS_I}, win::*};
use std::{ptr::null_mut, sync::{OnceLock, atomic::{AtomicI32, AtomicIsize, Ordering::Relaxed}}};

type Table = [usize; 64];
/// Our one object: for each of its interfaces a pointer to the functions. WINDOW, SERVICES and VIEW are places in it.
static OBJECT: OnceLock<[usize; 3]> = OnceLock::new();
const WINDOW: usize = 0; const SERVICES: usize = 1; const VIEW: usize = 2;
static HWND: AtomicIsize = AtomicIsize::new(0);
static COOKIE: AtomicI32 = AtomicI32::new(0);

fn part(i: usize) -> Ptr { &OBJECT.get().unwrap()[i] as *const usize as Ptr }
unsafe extern "system" fn no() -> i32 { 0x8000_4001u32 as i32 }
unsafe extern "system" fn count(_: Ptr) -> u32 { 1 } // lives as long as the program
unsafe extern "system" fn query(_: Ptr, id: *const GUID, out: *mut Ptr) -> i32 {
    let id = &*id;
    let i = if *id == ole(0) || *id == ole(0x20400) || *id == ole(0x2DF05) { WINDOW } else if *id == PROVIDER { SERVICES } else if *id == ole(0x214E3) { VIEW } else { *out = null_mut(); return 0x8000_4002u32 as i32 };
    *out = part(i);
    0
}
unsafe extern "system" fn service(t: Ptr, _: *const GUID, id: *const GUID, out: *mut Ptr) -> i32 { query(t, id, out) }
unsafe extern "system" fn window(_: Ptr, h: *mut H) -> i32 { *h = HWND.load(Relaxed); 0 }
unsafe extern "system" fn document(_: Ptr, out: *mut Ptr) -> i32 { *out = part(WINDOW); 0 }
unsafe extern "system" fn select(_: Ptr, item: Ptr, how: u32) -> i32 {
    if how & 1 != 0 && !item.is_null() { crate::asked_to_select(item, how & 4 != 0); }
    0
}

/// Puts the window on the list. `folder` is what it shows.
pub unsafe fn start(h: H, folder: &str) {
    HWND.store(h, Relaxed);
    OBJECT.get_or_init(|| {
        // Numbers are places in IWebBrowserApp, IServiceProvider and IShellView.
        let table = |own: &[(usize, usize)]| {
            let mut t: Table = [no as *const () as usize; 64];
            (t[0], t[1], t[2]) = (query as *const () as usize, count as *const () as usize, count as *const () as usize);
            for (i, f) in own { t[*i] = *f; }
            Box::leak(Box::new(t)) as *const Table as usize
        };
        [table(&[(18, document as *const () as usize), (37, window as *const () as usize)]), table(&[(3, service as *const () as usize)]), table(&[(3, window as *const () as usize), (14, select as *const () as usize)])]
    });
    let (Some(id), Some(all)) = (Pidl::parse(folder), list()) else { return };
    let (mut cookie, mut place, mut none) = (0, [0u64; 3], [0u64; 3]);
    let size = late!("shell32.dll", ILGetSize(Ptr) -> u32).map_or(0, |f| f(id.ptr()));
    if !late!("propsys.dll", InitVariantFromBuffer(Ptr, u32, *mut u64) -> i32).is_some_and(|f| f(id.ptr(), size, place.as_mut_ptr()) >= 0) { return; }
    // The place first: whoever waits looks at it at the moment the window appears on the list, not later.
    let thread = late!("kernel32.dll", GetCurrentThreadId() -> i32).map_or(0, |f| f());
    com!(all, 11, thread => i32, place.as_mut_ptr() => *mut u64, none.as_mut_ptr() => *mut u64, 1 => i32, &mut cookie => *mut i32);
    if com!(all, 10, part(WINDOW) => Ptr, h as i32 => i32, 1 => i32, &mut cookie => *mut i32) >= 0 {
        COOKIE.store(cookie, Relaxed);
        com!(all, 13, cookie => i32, place.as_mut_ptr() => *mut u64);
    }
    late!("oleaut32.dll", VariantClear(*mut u64) -> i32).map(|f| f(place.as_mut_ptr()));
}
pub unsafe fn stop() { let c = COOKIE.swap(0, Relaxed); if c != 0 { if let Some(all) = list() { com!(all, 12, c => i32); } } }
unsafe fn list() -> Option<Com> { let mut c = Com(null_mut()); (CoCreateInstance(&WINDOWS, null_mut(), 0x17, &WINDOWS_I, &mut c.0) >= 0).then_some(c) }
