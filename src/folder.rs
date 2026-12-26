// What is in a folder: reading, sorting, filtering and searching.
use crate::{late, shell::{self, Pidl}, win::*};
use std::{cmp::Ordering, collections::HashMap, os::windows::fs::MetadataExt, sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Arc, Mutex}, time::{Duration, Instant}};

pub struct Item {
    pub name: String,
    /// The folder it is in or, for things that are not on a disk, its own full name.
    pub at: Arc<str>,
    pub dir: bool, pub size: u64, pub time: u64, pub attrs: u32,
    /// Only for drives: how big it is. `size` is then what is free.
    pub total: u64,
    /// What to show as its type when that is not the usual name: for search results the folder it was found in.
    pub note: String, pub pidl: Option<Pidl>,
}
impl Item {
    pub fn path(&self) -> String { if self.pidl.is_some() { self.at.to_string() } else { join(&self.at, &self.name) } }
    pub fn id(&self) -> Option<Pidl> {
        // A deleted file is only known by its own id, so that one is copied and not looked up by name.
        match &self.pidl { Some(p) => p.copy(), None => Pidl::parse(&self.path()) }
    }
    pub fn ext(&self) -> String { if self.dir { String::new() } else { self.name.rfind('.').map_or(String::new(), |i| self.name[i..].to_lowercase()) } }
    pub fn kind(&self) -> Arc<str> { if self.pidl.is_some() || !self.note.is_empty() { Arc::from(self.note.as_str()) } else { kind(&self.ext(), self.dir) } }
}
pub fn join(a: &str, b: &str) -> String { if a.ends_with('\\') { format!("{a}{b}") } else { format!("{a}\\{b}") } }

/// "Text Document" for ".txt", as Windows calls it.
fn kind(ext: &str, dir: bool) -> Arc<str> {
    static SEEN: Mutex<Option<HashMap<String, Arc<str>>>> = Mutex::new(None);
    let key = if dir { "/" } else { ext };
    if let Some(k) = SEEN.lock().unwrap().get_or_insert_default().get(key) { return k.clone(); }
    let mut i: SHFILEINFO = unsafe { std::mem::zeroed() };
    unsafe { SHGetFileInfoW(wide(&format!("x{ext}")).as_ptr(), if dir { 0x10 } else { 0x80 }, &mut i, size_of::<SHFILEINFO>() as u32, 0x410); }
    let k: Arc<str> = narrow(&i.kind).into();
    SEEN.lock().unwrap().as_mut().unwrap().insert(key.into(), k.clone());
    k
}

fn list(folder: &str, hidden: bool) -> std::io::Result<Vec<Item>> {
    let at: Arc<str> = folder.into();
    // Windows hands out names, sizes and dates together, so this never opens a file.
    Ok(std::fs::read_dir(folder)?.flatten().filter_map(|e| {
        let m = e.metadata().ok()?;
        let a = m.file_attributes();
        // Files that are both hidden and system, like desktop.ini, stay out even when hidden files are shown.
        if a & 6 == 6 || a & 2 != 0 && !hidden { return None; }
        Some(Item { name: e.file_name().to_string_lossy().into_owned(), at: at.clone(), dir: a & 0x10 != 0, size: m.file_size(), time: m.last_write_time(), attrs: a, total: 0, note: String::new(), pidl: None })
    }).collect())
}

pub fn read(loc: &str, hidden: bool) -> Result<Vec<Item>, String> {
    if loc.starts_with("::") { return shell::read(loc); }
    match std::fs::metadata(loc) {
        Ok(m) if m.is_dir() => list(loc, hidden).map_err(why),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(why(e)),
        _ => shell::read(loc),
    }
}
fn why(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "You do not have permission to open this folder.".into(),
        std::io::ErrorKind::NotFound => "This folder was not found. It may have been moved, renamed or disconnected.".into(),
        _ => e.to_string(),
    }
}

/// The order Windows uses: "file 2" comes before "file 10".
fn natural(a: &[u16], b: &[u16]) -> Ordering { unsafe { late!("shlwapi.dll", StrCmpLogicalW(*const u16, *const u16) -> i32).map_or_else(|| a.cmp(b), |f| f(a.as_ptr(), b.as_ptr()).cmp(&0)) } }

/// 0 name, 1 date, 2 type, 3 size. Folders come first.
pub fn sort(items: &mut Vec<Item>, by: usize, down: bool) {
    let mut v: Vec<(Vec<u16>, Arc<str>, Item)> = std::mem::take(items).into_iter().map(|i| (wide(if i.total > 0 { &i.at } else { &i.name }), if by == 2 { i.kind() } else { "".into() }, i)).collect();
    v.sort_by(|a, b| {
        let o = match by { 1 => a.2.time.cmp(&b.2.time), 2 => a.1.cmp(&b.1), 3 => a.2.size.cmp(&b.2.size), _ => Ordering::Equal }.then_with(|| natural(&a.0, &b.0));
        b.2.dir.cmp(&a.2.dir).then(if down { o.reverse() } else { o })
    });
    *items = v.into_iter().map(|x| x.2).collect();
}

/// Part of a name, or a pattern such as *.jpg. `find` is in lower case.
pub fn matches(name: &str, find: &str) -> bool {
    if find.contains(['*', '?']) { unsafe { late!("shlwapi.dll", PathMatchSpecW(*const u16, *const u16) -> i32).is_some_and(|f| f(wide(name).as_ptr(), wide(find).as_ptr()) != 0) } }
    else { name.to_lowercase().contains(find) }
}

pub const MOST: usize = 10_000;
/// Looks through all folders below. Stops when `now` is no longer `mine`: the user went somewhere else.
pub fn search(root: &str, find: &str, hidden: bool, now: &AtomicUsize, mine: usize, mut found: impl FnMut(Vec<Item>)) {
    let (mut todo, mut batch, mut count, mut last) = (std::collections::VecDeque::from([root.to_string()]), vec![], 0, Instant::now());
    while let Some(f) = todo.pop_front() {
        if now.load(Relaxed) != mine || count >= MOST { break; }
        for i in list(&f, hidden).unwrap_or_default() {
            // Links to other folders are not followed: they could lead round in circles.
            if i.dir && i.attrs & 0x400 == 0 { todo.push_back(i.path()); }
            if count < MOST && matches(&i.name, find) { batch.push(i); count += 1; }
        }
        if !batch.is_empty() && last.elapsed() > Duration::from_millis(150) { found(std::mem::take(&mut batch)); last = Instant::now(); }
    }
    if !batch.is_empty() { found(batch); }
}

/// Date and time the way the user has set them up.
pub fn when(t: u64) -> String {
    if t == 0 { return String::new(); }
    unsafe {
        let (mut u, mut l, mut d, mut c) = (SYSTEMTIME::default(), SYSTEMTIME::default(), [0u16; 40], [0u16; 40]);
        FileTimeToSystemTime(&t, &mut u); SystemTimeToTzSpecificLocalTime(std::ptr::null_mut(), &u, &mut l);
        GetDateFormatEx(std::ptr::null(), 1, &l, std::ptr::null(), d.as_mut_ptr(), 40, std::ptr::null());
        GetTimeFormatEx(std::ptr::null(), 2, &l, std::ptr::null(), c.as_mut_ptr(), 40);
        format!("{} {}", narrow(&d), narrow(&c))
    }
}

/// The steps from the top to a place: what to show and where it leads.
pub fn crumbs(loc: &str, title: &str) -> Vec<(String, String)> {
    let mut out = vec![("This PC".to_string(), shell::THIS_PC.to_string())];
    if loc == shell::THIS_PC { return out; }
    if loc.starts_with("::") {
        // Until Windows has said what it calls the place.
        let known = match loc { shell::RECYCLE_BIN => "Recycle Bin", shell::NETWORK => "Network", _ => "" };
        return vec![(if title.is_empty() { known } else { title }.into(), loc.into())];
    }
    let share = loc.starts_with(r"\\");
    let (mut so_far, mut parts) = (String::new(), loc.trim_start_matches('\\').split('\\').filter(|p| !p.is_empty()));
    if share { out.clear(); so_far = format!(r"\\{}\{}", parts.next().unwrap_or(""), parts.next().unwrap_or("")); out.push((so_far.clone(), so_far.clone())); }
    for p in parts { so_far = if so_far.is_empty() { format!("{p}\\") } else { join(&so_far, p) }; out.push((p.into(), so_far.clone())); }
    out
}
pub fn parent(loc: &str) -> Option<String> { let c = crumbs(loc, ""); (c.len() > 1).then(|| c[c.len() - 2].1.clone()) }

/// Turns what was typed or passed by Windows into a place.
pub fn tidy(s: &str, here: &str) -> String {
    // Windows passes a drive as "C:\", which arrives as C:" because of the backslash.
    let s = s.trim().trim_matches('"').trim();
    let mut b = vec![0u16; 32768];
    let n = unsafe { late!("kernel32.dll", ExpandEnvironmentStringsW(*const u16, *mut u16, u32) -> u32).map_or(0, |f| f(wide(s).as_ptr(), b.as_mut_ptr(), b.len() as u32)) };
    let mut s = if n > 0 { narrow(&b) } else { s.into() }.replace('/', "\\");
    if s.starts_with("::") || s.to_lowercase().starts_with("shell:") { return s; }
    if s.len() == 2 && s.ends_with(':') { s.push('\\'); }
    let full = if here.starts_with("::") { std::path::PathBuf::from(&s) } else { std::path::Path::new(here).join(&s) };
    let full = if full.is_absolute() { std::path::absolute(&full).unwrap_or(full).display().to_string() } else { s };
    if full.len() > 3 { full.trim_end_matches('\\').into() } else { full }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn it(name: &str, dir: bool, size: u64, time: u64) -> Item { Item { name: name.into(), at: r"C:\t".into(), dir, size, time, attrs: 0, total: 0, note: String::new(), pidl: None } }
    fn names(v: &[Item]) -> Vec<&str> { v.iter().map(|i| i.name.as_str()).collect() }
    #[test] fn sorts_like_windows() {
        let mut v = vec![it("file 10.txt", false, 5, 3), it("File 2.txt", false, 9, 1), it("zoo", true, 0, 2), it("Alpha", true, 0, 9)];
        sort(&mut v, 0, false); assert_eq!(names(&v), ["Alpha", "zoo", "File 2.txt", "file 10.txt"]);
        sort(&mut v, 0, true); assert_eq!(names(&v), ["zoo", "Alpha", "file 10.txt", "File 2.txt"]);
        sort(&mut v, 3, true); assert_eq!(names(&v)[2..], ["File 2.txt", "file 10.txt"]);
        sort(&mut v, 1, false); assert_eq!(names(&v), ["zoo", "Alpha", "File 2.txt", "file 10.txt"]);
    }
    #[test] fn finds_names_and_patterns() {
        assert!(matches("Holiday.JPG", "day") && matches("Holiday.JPG", "*.jpg") && !matches("Holiday.png", "*.jpg") && !matches("a", "b"));
    }
    #[test] fn steps_and_parents() {
        let c: Vec<String> = crumbs(r"C:\Users\Ana", "").into_iter().map(|c| c.1).collect();
        assert_eq!(c, [shell::THIS_PC, "C:\\", r"C:\Users", r"C:\Users\Ana"]);
        assert_eq!(parent("C:\\").as_deref(), Some(shell::THIS_PC)); assert_eq!(parent(shell::THIS_PC), None);
        assert_eq!(parent(r"\\nas\films\new").as_deref(), Some(r"\\nas\films")); assert_eq!(parent(r"\\nas\films"), None);
    }
    #[test] fn tidies_what_windows_passes() {
        assert_eq!(tidy("C:\"", shell::THIS_PC), "C:\\"); assert_eq!(tidy("\"C:\\Users\\\"", shell::THIS_PC), "C:\\Users");
        assert_eq!(tidy("..", r"C:\Users\Ana"), r"C:\Users"); assert_eq!(tidy("C:/Windows", r"D:\x"), r"C:\Windows"); assert_eq!(tidy("%SystemDrive%", r"D:\x"), "C:\\");
        assert_eq!(tidy("::{1}", r"D:\x"), "::{1}");
    }
    #[test] fn reads_and_searches_a_real_folder() {
        let d = std::env::temp_dir().join(format!("deskfiles-test-{}", std::process::id()));
        std::fs::create_dir_all(d.join(r"one\two")).unwrap();
        std::fs::write(d.join("Read me.txt"), "hello").unwrap(); std::fs::write(d.join(r"one\two\me too.txt"), "x").unwrap();
        let p = d.display().to_string();
        let v = read(&p, true).unwrap();
        assert_eq!(v.len(), 2); assert_eq!(v.iter().find(|i| !i.dir).unwrap().size, 5);
        let (now, mut got) = (AtomicUsize::new(1), vec![]);
        search(&p, "me", true, &now, 1, |b| got.extend(b));
        assert_eq!(got.len(), 2); assert!(std::path::Path::new(&got[1].path()).exists());
        got.clear(); search(&p, "me", true, &now, 0, |b| got.extend(b)); assert!(got.is_empty());
        std::fs::remove_dir_all(&d).unwrap();
        assert!(read(&p, true).is_err());
    }
}
