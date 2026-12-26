// Copying many files at once, much faster than File Explorer, which handles files one after the other.
//
// This only does the plain case. Whatever needs a decision goes to Windows' own copying: names that are taken, links, folders that need
// administrator rights, a full disk. Nothing here can overwrite a file, and a moved file is deleted only after everything has been copied.
use crate::{com, late, shell::{self, Com, GUID}, win::*};
use std::{fs, io, os::windows::{ffi::OsStrExt, fs::MetadataExt}, path::{Path, PathBuf}, ptr::null_mut, sync::{Mutex, atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering::Relaxed}}, time::{Duration, Instant}};

/// With fewer files than this Windows is just as fast, and shows more while it copies.
const MANY: usize = 16;
/// Files from this size on are copied one after the other: several at once only slow a hard disk down.
const BIG: u64 = 8 << 20;

/// A name Windows takes as it is, also when it is longer than 260 characters.
pub fn long(p: &Path) -> Vec<u16> {
    let (p, mut out): (Vec<u16>, Vec<u16>) = (p.as_os_str().encode_wide().collect(), vec![]);
    let is = |s: &str| p.starts_with(&s.encode_utf16().collect::<Vec<_>>());
    let skip = if is(r"\\?\") { 0 } else if is(r"\\") { out.extend(r"\\?\UNC\".encode_utf16()); 2 } else { out.extend(r"\\?\".encode_utf16()); 0 };
    out.extend(&p[skip..]); out.push(0);
    out
}
pub fn attributes(p: &Path, a: u32) { unsafe { late!("kernel32.dll", SetFileAttributesW(*const u16, u32) -> i32).map(|f| f(long(p).as_ptr(), a)); } }
fn volume(p: &str) -> Option<String> { let mut b = [0u16; 300]; unsafe { (late!("kernel32.dll", GetVolumePathNameW(*const u16, *mut u16, u32) -> i32)?(wide(p).as_ptr(), b.as_mut_ptr(), 300) != 0).then(|| narrow(&b).to_lowercase()) } }
pub fn free(p: &str) -> u64 { let mut n = 0; unsafe { late!("kernel32.dll", GetDiskFreeSpaceExW(*const u16, *mut u64, *mut u64, *mut u64) -> i32).map(|f| f(wide(p).as_ptr(), &mut n, null_mut(), null_mut())); } n }
fn in_parallel(n: usize, work: impl Fn(usize) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| for _ in 0..std::thread::available_parallelism().map_or(4, |c| c.get()).min(8).min(n) { s.spawn(|| loop { let i = next.fetch_add(1, Relaxed); if i >= n { break; } work(i); }); });
}

/// Runs on its own thread. Windows keeps the program alive until it is done, also when the window is closed.
pub fn run(job: impl FnOnce() + Send + 'static) -> bool {
    unsafe extern "system" fn go(p: Ptr) -> u32 { Box::from_raw(p as *mut Box<dyn FnOnce()>)(); 0 }
    let p = Box::into_raw(Box::new(Box::new(job) as Box<dyn FnOnce()>));
    let ok = unsafe { late!("shlwapi.dll", SHCreateThread(unsafe extern "system" fn(Ptr) -> u32, Ptr, u32, Ptr) -> i32).is_some_and(|f| f(go, p.cast(), 12, null_mut()) != 0) };
    if !ok { drop(unsafe { Box::from_raw(p) }); }
    ok
}

// ---- progress, in the window Windows has for it

pub struct Progress { win: Option<Com>, start: Instant, title: String, flags: u32 }
impl Progress {
    pub fn new(title: String, flags: u32) -> Progress { Progress { win: None, start: Instant::now(), title, flags } }
    /// Says whether the user wants to stop. Short work never shows a window.
    pub fn show(&mut self, line: &str, done: u64, all: u64) -> bool { unsafe {
        if self.win.is_none() && self.start.elapsed() > Duration::from_millis(600) {
            let mut c = Com(null_mut());
            if CoCreateInstance(&GUID(0xF8383852, 0xFCD3, 0x11D1, [0xA6, 0xB9, 0, 0x60, 0x97, 0xDF, 0x5B, 0xD4]), null_mut(), 0x17, &GUID(0xEBBC7C04, 0x315E, 0x11D2, [0xB6, 0x2F, 0, 0x60, 0x97, 0xDF, 0x5B, 0xD4]), &mut c.0) < 0 { return false; }
            com!(c, 5, wide(crate::NAME).as_ptr() => *const u16);
            com!(c, 10, 1 => u32, wide(&self.title).as_ptr() => *const u16, 0 => i32, null_mut() => Ptr);
            com!(c, 3, 0 => H, null_mut() => Ptr, self.flags => u32, null_mut() => Ptr);
            self.win = Some(c);
        }
        let Some(c) = &self.win else { return false };
        com!(c, 10, 2 => u32, wide(line).as_ptr() => *const u16, 0 => i32, null_mut() => Ptr);
        if all > 0 { com!(c, 9, done => u64, all => u64); }
        com!(c, 7) != 0
    } }
}
impl Drop for Progress { fn drop(&mut self) { if let Some(c) = &self.win { unsafe { com!(c, 4); } } } }

// ---- copying

struct File { from: PathBuf, to: PathBuf, size: u64, time: u64 }
#[derive(Default)] struct Plan { dirs: Vec<(PathBuf, PathBuf)>, files: Vec<File>, size: u64 }

/// Everything there is to copy, or nothing if it is a case for Windows.
fn plan(files: &[String], to: &str) -> Option<Plan> {
    let mut p = Plan::default();
    let mut todo: Vec<(PathBuf, PathBuf)> = vec![];
    for f in files {
        let (from, dest) = (Path::new(f), Path::new(to).join(Path::new(f).file_name()?));
        if fs::symlink_metadata(&dest).is_ok() || format!("{}\\", to.to_lowercase()).starts_with(&format!("{}\\", f.to_lowercase())) { return None; }
        todo.push((from.into(), dest));
    }
    while let Some((from, to)) = todo.pop() {
        let m = fs::symlink_metadata(&from).ok()?;
        if m.file_attributes() & 0x400 != 0 { return None; } // a link, or a file that is still in the cloud
        if m.is_dir() {
            for e in fs::read_dir(&from).ok()? { let e = e.ok()?; todo.push((e.path(), to.join(e.file_name()))); }
            p.dirs.push((from, to));
        } else { p.size += m.file_size(); p.files.push(File { from, to, size: m.file_size(), time: m.last_write_time() }); }
    }
    (free(to) > p.size).then_some(p)
}

struct Count<'a> { all: &'a AtomicU64, mine: u64 }
unsafe extern "system" fn step(_: i64, done: i64, _: i64, _: i64, _: u32, _: u32, _: H, _: H, c: *mut Count) -> u32 { let c = &mut *c; c.all.fetch_add(done as u64 - c.mine, Relaxed); c.mine = done as u64; 0 }

/// Copies it and returns what went wrong. `stop` is set when the user cancels; a file that was only half copied is then removed by Windows.
fn copy(p: &Plan, stop: &AtomicI32, mut show: impl FnMut(usize, u64) -> bool) -> Vec<(PathBuf, String)> {
    let (bad, big, bytes, count, over) = (Mutex::new(vec![]), Mutex::new(()), AtomicU64::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let fail = |p: &Path| { let e = io::Error::last_os_error(); bad.lock().unwrap().push((p.to_path_buf(), e.to_string())); };
    // The folder above comes first in the list, and each takes over the settings of the one it is a copy of.
    for (from, to) in &p.dirs { unsafe { if late!("kernel32.dll", CreateDirectoryExW(*const u16, *const u16, Ptr) -> i32).is_none_or(|f| f(long(from).as_ptr(), long(to).as_ptr(), null_mut()) == 0) { fail(from); } } }
    if p.files.is_empty() || !bad.lock().unwrap().is_empty() { return bad.into_inner().unwrap(); }
    std::thread::scope(|s| {
        s.spawn(|| {
            in_parallel(p.files.len(), |i| {
                let f = &p.files[i];
                if stop.load(Relaxed) != 0 { return; }
                let _one = (f.size >= BIG).then(|| big.lock().unwrap());
                type Step = unsafe extern "system" fn(i64, i64, i64, i64, u32, u32, H, H, *mut Count) -> u32;
                let mut c = Count { all: &bytes, mine: 0 };
                // 1: fails if the file is already there
                let ok = unsafe { late!("kernel32.dll", CopyFileExW(*const u16, *const u16, Step, *mut Count, *const AtomicI32, u32) -> i32).is_some_and(|x| x(long(&f.from).as_ptr(), long(&f.to).as_ptr(), step, &mut c, stop, 1) != 0) };
                if ok { count.fetch_add(1, Relaxed); } else if stop.load(Relaxed) == 0 { fail(&f.from); }
            });
            over.store(1, Relaxed);
        });
        while over.load(Relaxed) == 0 { std::thread::sleep(Duration::from_millis(30)); if show(count.load(Relaxed), bytes.load(Relaxed)) { stop.store(1, Relaxed); } }
    });
    bad.into_inner().unwrap()
}

/// The second half of a move. A file that was changed in the meantime stays.
fn remove(p: &Plan) -> Vec<(PathBuf, String)> {
    let bad = Mutex::new(vec![]);
    in_parallel(p.files.len(), |i| {
        let f = &p.files[i];
        let r = fs::symlink_metadata(&f.from).and_then(|m| if m.file_size() == f.size && m.last_write_time() == f.time { fs::remove_file(&f.from) } else { Err(io::Error::other("The file was changed while it was being moved.")) });
        if let Err(e) = r { bad.lock().unwrap().push((f.from.clone(), e.to_string())); }
    });
    for (from, _) in p.dirs.iter().rev() { let _ = fs::remove_dir(from); } // only when empty
    bad.into_inner().unwrap()
}

/// Copies or moves files to a folder. False if this is not a job for here: then Windows' own way has to do it.
pub fn start(files: Vec<String>, to: &str, moves: bool) -> bool {
    // On the same drive a move only changes the names, which is instant anyway.
    if files.is_empty() || !Path::new(to).is_dir() || moves && files.iter().any(|f| volume(f) == volume(to)) { return false; }
    let to = to.to_string();
    run(move || {
        let Some(p) = plan(&files, &to).filter(|p| p.files.len() >= MANY) else { return shell::transfer(&files, &to, moves) };
        let (n, stop) = (p.files.len(), AtomicI32::new(0));
        let mut win = Progress::new(format!("{} {n} files to {}", if moves { "Moving" } else { "Copying" }, Path::new(&to).file_name().map_or(to.clone(), |n| n.display().to_string())), 2);
        let mut most = 0;
        let mut bad = copy(&p, &stop, |i, b| { most = i; win.show(&format!("{i} of {n} files"), b, p.size) });
        // Not one file: most likely no permission. Windows asks for administrator rights. Folders made so far are empty.
        if !bad.is_empty() && most == 0 && !p.files.iter().any(|f| f.to.exists()) { for (_, to) in p.dirs.iter().rev() { let _ = fs::remove_dir(to); } drop(win); return shell::transfer(&files, &to, moves); }
        if moves && bad.is_empty() && stop.load(Relaxed) == 0 { bad = remove(&p); }
        drop(win);
        shell::changed(&to);
        if moves { let from: std::collections::HashSet<_> = files.iter().filter_map(|f| crate::folder::parent(f)).collect(); for f in from { shell::changed(&f); } }
        if !bad.is_empty() { complain(if moves { "These files could not be moved. They are still in their old place:" } else { "These files could not be copied:" }, &bad); }
    })
}
fn complain(t: &str, bad: &[(PathBuf, String)]) {
    let mut s = format!("{t}\n");
    for (p, e) in bad.iter().take(8) { s += &format!("\n{}\n{e}\n", p.display()); }
    if bad.len() > 8 { s += &format!("\nand {} more", bad.len() - 8); }
    crate::say(0, &s);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dir(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("deskfiles-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    #[test] fn copies_exactly_and_never_overwrites() {
        let d = dir("fast");
        let (from, to) = (d.join("Über 漢字"), d.join("to"));
        fs::create_dir_all(from.join("empty")).unwrap(); fs::create_dir_all(from.join("a").join("x".repeat(120)).join("y".repeat(120))).unwrap(); fs::create_dir(&to).unwrap();
        for i in 0..40 { fs::write(from.join("a").join(format!("{i}.txt")), vec![i as u8; i * 1000]).unwrap(); }
        let deep = Path::new("a").join("x".repeat(120)).join("y".repeat(120)).join("deep.txt");
        fs::write(from.join(&deep), "deep").unwrap();
        fs::write(from.join("a").join("1.txt:Zone.Identifier"), "mark").unwrap();
        fs::write(from.join("locked.txt"), "read only").unwrap(); attributes(&from.join("locked.txt"), 3);
        let (list, t) = (vec![from.display().to_string()], to.display().to_string());
        let p = plan(&list, &t).unwrap();
        assert_eq!((p.files.len(), p.dirs.len()), (42, 5));
        assert!(copy(&p, &AtomicI32::new(0), |_, _| false).is_empty());
        let new = to.join("Über 漢字");
        for f in &p.files { assert_eq!(fs::read(&f.from).unwrap(), fs::read(&f.to).unwrap()); assert_eq!(fs::metadata(&f.to).unwrap().last_write_time(), f.time); }
        assert!(new.join("empty").is_dir() && fs::read(new.join("a").join("1.txt:Zone.Identifier")).unwrap() == b"mark" && fs::metadata(new.join("locked.txt")).unwrap().file_attributes() & 3 == 3);

        assert!(plan(&list, &t).is_none()); // the name is taken now
        assert!(plan(&list, &from.join("a").display().to_string()).is_none()); // into itself
        fs::write(new.join("a").join("5.txt"), "mine").unwrap();
        assert!(!copy(&p, &AtomicI32::new(0), |_, _| false).is_empty() && fs::read(new.join("a").join("5.txt")).unwrap() == b"mine");

        // A move leaves what was changed since.
        fs::write(from.join("a").join("7.txt"), "changed").unwrap();
        assert_eq!(remove(&p).len(), 1);
        assert!(fs::read(from.join("a").join("7.txt")).unwrap() == b"changed" && !from.join("locked.txt").exists() && !from.join("empty").exists());
        fs::remove_dir_all(d).unwrap();
    }
}
