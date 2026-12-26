// Unpacking archives with libarchive, which is part of Windows (it is what its tar.exe uses). Zip files are unpacked by several threads,
// each with its own view of the archive.
//
// Archives come from anywhere, so nothing in them is trusted: names are cleaned, ".." is refused, links are left out, and everything goes
// into a new folder first. Files get the same "came from the internet" mark as the archive.
use crate::{fast::{attributes, free, long, run, Progress}, folder, late, shell, win::*};
use std::{ffi::{c_char, CStr}, fs, io::{self, Write}, path::{Path, PathBuf}, ptr::null_mut, sync::{Mutex, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed}}, time::{Duration, SystemTime}};

macro_rules! lib { ($name:ident ( $($v:expr => $t:ty),* ) -> $r:ty) => { late!("archiveint.dll", $name($($t),*) -> $r).map(|f| f($($v),*)).unwrap_or_else(|| std::mem::zeroed()) } }

pub fn is_archive(name: &str) -> bool {
    let n = name.to_lowercase();
    ([".zip", ".7z", ".rar", ".tar", ".tgz"].iter().any(|e| n.ends_with(e)) || n.rfind('.').is_some_and(|i| n[..i].ends_with(".tar"))) && unsafe { late!("archiveint.dll", archive_read_new() -> Ptr).is_some() }
}

struct Reader(Ptr);
impl Drop for Reader { fn drop(&mut self) { unsafe { lib!(archive_read_free(self.0 => Ptr) -> i32); } } }
impl Reader {
    fn open(p: &Path) -> Result<Reader, String> { unsafe {
        let r = Reader(lib!(archive_read_new() -> Ptr));
        lib!(archive_read_support_filter_all(r.0 => Ptr) -> i32); lib!(archive_read_support_format_all(r.0 => Ptr) -> i32);
        // For names in archives that do not say which characters they use: what Linux writes, and what old Windows programs wrote.
        for o in ["tar:hdrcharset=UTF-8\0".into(), format!("zip:hdrcharset=CP{}\0", late!("kernel32.dll", GetOEMCP() -> u32).map_or(437, |f| f()))] { lib!(archive_read_set_options(r.0 => Ptr, o.as_ptr() => *const u8) -> i32); }
        if lib!(archive_read_open_filename_w(r.0 => Ptr, long(p).as_ptr() => *const u16, 1 << 17 => usize) -> i32) < 0 { Err(r.error()) } else { Ok(r) }
    } }
    fn error(&self) -> String { unsafe { let s = lib!(archive_error_string(self.0 => Ptr) -> *const c_char); if s.is_null() { "The archive could not be read.".into() } else { CStr::from_ptr(s).to_string_lossy().into_owned() } } }
    /// The next thing in the archive, or nothing at the end.
    fn next(&self) -> Result<Option<Entry>, String> { unsafe { let mut e = null_mut(); match lib!(archive_read_next_header(self.0 => Ptr, &mut e => *mut Ptr) -> i32) { 1 => Ok(None), n if n < -20 => Err(self.error()), _ => Ok(Some(Entry(e))) } } }
    fn position(&self) -> u64 { unsafe { lib!(archive_filter_bytes(self.0 => Ptr, -1 => i32) -> i64).max(0) as u64 } }
}
#[derive(Clone, Copy)] struct Entry(Ptr);
impl Entry {
    fn name(self) -> String { unsafe {
        let w = lib!(archive_entry_pathname_w(self.0 => Ptr) -> *mut u16);
        if !w.is_null() { return from_ptr(w); }
        // An old archive that does not say which characters it uses.
        let s = lib!(archive_entry_pathname(self.0 => Ptr) -> *const c_char);
        if s.is_null() { return String::new(); }
        let b = CStr::from_ptr(s).to_bytes();
        if let Ok(s) = std::str::from_utf8(b) { return s.into(); }
        let mut w = vec![0u16; b.len() + 1];
        late!("kernel32.dll", MultiByteToWideChar(u32, u32, *const u8, i32, *mut u16, i32) -> i32).map(|f| f(1, 0, b.as_ptr(), b.len() as i32, w.as_mut_ptr(), b.len() as i32));
        narrow(&w)
    } }
    fn size(self) -> u64 { unsafe { lib!(archive_entry_size(self.0 => Ptr) -> i64).max(0) as u64 } }
    fn time(self) -> Option<SystemTime> { unsafe { let t = lib!(archive_entry_mtime(self.0 => Ptr) -> i64); (t > 0).then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(t as u64)) } }
    fn locked(self) -> bool { unsafe { lib!(archive_entry_is_encrypted(self.0 => Ptr) -> i32) != 0 } }
    /// 1 a folder, 2 a file, 0 anything else, such as a link.
    fn kind(self) -> u32 { unsafe { match lib!(archive_entry_filetype(self.0 => Ptr) -> u32) & 0xF000 { 0x4000 => 1, 0x8000 if lib!(archive_entry_hardlink_w(self.0 => Ptr) -> Ptr).is_null() => 2, _ => 0 } } }
}

/// A name from an archive as a path inside the folder it is unpacked to, or nothing if it leads out of there.
fn clean(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        if part.trim_end() == ".." { return None; }
        let mut s: String = part.chars().map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
        s.truncate(s.trim_end_matches([' ', '.']).len());
        // Names that mean a device to Windows
        let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
        let digit = |s: &str| (stem.starts_with(s) && stem.chars().count() == 4) && stem.ends_with(|c: char| c.is_ascii_digit() || "¹²³".contains(c));
        if s.is_empty() || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) || digit("COM") || digit("LPT") { s.insert(0, '_'); }
        out.push(s);
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

const PASSWORD: &str = "It has a password. Use \"Extract All\" in the right-click menu for it.";
struct Job<'a> { archive: &'a Path, tmp: &'a Path, zone: Option<Vec<u8>>, next: AtomicUsize, stop: AtomicBool, files: AtomicUsize, done: AtomicU64, zip: bool, wrong: Mutex<Vec<String>>, end: Mutex<Option<String>> }
impl Job<'_> {
    fn wrong(&self, t: String) { self.wrong.lock().unwrap().push(t); }
    /// One thread's part. Each takes the next entry that nobody has yet; going past the others costs nothing in a zip file.
    fn work(&self) -> Result<(), String> {
        let r = Reader::open(self.archive)?;
        let (mut buf, mut i, mut mine) = (vec![0u8; 1 << 18], 0, self.next.fetch_add(1, Relaxed));
        while let Some(e) = r.next()? {
            if self.stop.load(Relaxed) { break; }
            if i == mine { self.one(&r, e, &mut buf)?; mine = self.next.fetch_add(1, Relaxed); }
            i += 1;
        }
        Ok(())
    }
    fn one(&self, r: &Reader, e: Entry, buf: &mut [u8]) -> Result<(), String> {
        let name = e.name();
        if e.locked() { return Err(PASSWORD.into()); }
        let Some(inside) = clean(&name) else { if e.kind() != 1 { self.wrong(format!("{name}: left out, because it would be put outside the folder")); } return Ok(()); };
        let (to, text) = (self.tmp.join(inside), |e: io::Error| e.to_string());
        match e.kind() { 1 => return fs::create_dir_all(&to).map_err(text), 2 => {} _ => { self.wrong(format!("{name}: links are left out")); return Ok(()); } }
        if let Some(up) = to.parent() { fs::create_dir_all(up).map_err(text)?; }
        let mut f = match fs::File::create_new(&to) { Ok(f) => f, Err(e) => { self.wrong(format!("{name}: {e}")); return Ok(()); } };
        let (size, mut all) = (e.size(), 0);
        if size > 1 << 20 { let _ = f.set_len(size); } // in one piece on the disk, also when several files are written at once
        loop {
            if self.stop.load(Relaxed) { return Ok(()); }
            let n = unsafe { lib!(archive_read_data(r.0 => Ptr, buf.as_mut_ptr() => *mut u8, buf.len() => usize) -> isize) };
            if n == 0 { break; }
            if n < 0 { self.wrong(format!("{name}: damaged ({})", r.error())); if n <= -30 { return Err(r.error()); } break; }
            f.write_all(&buf[..n as usize]).map_err(text)?;
            all += n as u64;
            if self.zip { self.done.fetch_add(n as u64, Relaxed); } else { self.done.store(r.position(), Relaxed); }
        }
        if size > 1 << 20 { f.set_len(all).map_err(text)?; }
        if let Some(z) = &self.zone { let mut p = to.clone().into_os_string(); p.push(":Zone.Identifier"); let _ = fs::write(p, z); } // a stick with FAT32 cannot keep it
        if let Some(t) = e.time() { let _ = f.set_modified(t); }
        self.files.fetch_add(1, Relaxed);
        Ok(())
    }
}

/// Unpacks next to the archive. One folder or file in the archive appears as it is; several go into a folder with the archive's name.
/// Returns what was made and what went wrong with single files. Nothing at all if the user stopped it.
fn unpack(archive: &Path, mut show: impl FnMut(usize, u64, u64) -> bool) -> Result<Option<(PathBuf, Vec<String>)>, String> {
    let text = |e: io::Error| e.to_string();
    let (folder, name) = (archive.parent().ok_or("")?, archive.file_name().ok_or("")?.display().to_string());
    let zip = name.to_lowercase().ends_with(".zip");
    let (mut count, mut all) = (0, fs::metadata(archive).map_err(text)?.len());
    if zip { // its table of contents says how much there is
        all = 0;
        let r = Reader::open(archive)?;
        while let Some(e) = r.next()? { if e.locked() { return Err(PASSWORD.into()); } count += 1; all += e.size(); }
        if all > free(&folder.display().to_string()) { return Err("There is not enough room on this drive.".into()); }
    }
    static TURN: AtomicUsize = AtomicUsize::new(0);
    let tmp = folder.join(format!(".unpacking-{}-{}", std::process::id(), TURN.fetch_add(1, Relaxed)));
    fs::create_dir(&tmp).map_err(text)?;
    attributes(&tmp, 2);
    let zone = fs::read({ let mut p = archive.as_os_str().to_owned(); p.push(":Zone.Identifier"); p }).ok();
    let job = Job { archive, tmp: &tmp, zone, next: AtomicUsize::new(0), stop: AtomicBool::new(false), files: AtomicUsize::new(0), done: AtomicU64::new(0), zip, wrong: Mutex::default(), end: Mutex::default() };
    let threads = if zip { std::thread::available_parallelism().map_or(4, |c| c.get()).min(8).min(count / 4 + 1) } else { 1 };
    let left = AtomicUsize::new(threads);
    let mut cancelled = false;
    std::thread::scope(|s| {
        for _ in 0..threads { s.spawn(|| { if let Err(e) = job.work() { job.end.lock().unwrap().get_or_insert(e); job.stop.store(true, Relaxed); } left.fetch_sub(1, Relaxed); }); }
        while left.load(Relaxed) > 0 { std::thread::sleep(Duration::from_millis(20)); if show(job.files.load(Relaxed), job.done.load(Relaxed), all) { cancelled = true; job.stop.store(true, Relaxed); } }
    });
    let end = job.end.into_inner().unwrap();
    let mut wrong = job.wrong.into_inner().unwrap();
    let r = (|| {
        if cancelled { return Ok(None); }
        let mut top: Vec<PathBuf> = fs::read_dir(&tmp).map_err(text)?.flatten().map(|e| e.path()).collect();
        // What could be read of a damaged archive is kept.
        if let Some(e) = end { if e == PASSWORD || job.files.load(Relaxed) == 0 { return Err(e); } wrong.push(e); }
        if top.is_empty() { return Err(if wrong.is_empty() { "It is empty.".into() } else { wrong.join("\n") }); }
        let one = top.len() == 1;
        let from = if one { top.remove(0) } else { tmp.clone() };
        let base = if one { from.file_name().unwrap().display().to_string() } else { let n = name.rfind('.').map_or(name.as_str(), |i| &name[..i]); n.strip_suffix(".tar").unwrap_or(n).to_string() };
        let made = place(&from, folder, &base)?;
        if !one { attributes(&made, 0x80); }
        Ok(Some((made, wrong)))
    })();
    if fs::symlink_metadata(&tmp).is_ok() { let _ = fs::remove_dir_all(&tmp); } // made above, so there is nothing else in it
    r
}
/// Gives it its name, or "name (2)" if that is taken.
fn place(from: &Path, folder: &Path, base: &str) -> Result<PathBuf, String> {
    let (stem, ext) = match base.rfind('.') { Some(i) if i > 0 && from.is_file() => base.split_at(i), _ => (base, "") };
    let (mut n, mut tries) = (1, 0);
    loop {
        let to = folder.join(if n == 1 { base.to_string() } else { format!("{stem} ({n}){ext}") });
        // Fails if the name is taken; it never replaces anything.
        if unsafe { late!("kernel32.dll", MoveFileExW(*const u16, *const u16, u32) -> i32).is_some_and(|f| f(long(from).as_ptr(), long(&to).as_ptr(), 0) != 0) } { return Ok(to); }
        let e = io::Error::last_os_error();
        if fs::symlink_metadata(&to).is_ok() { n += 1; }
        else if tries < 40 { tries += 1; std::thread::sleep(Duration::from_millis(50)); } // a virus scanner still has a file open
        else { return Err(e.to_string()); }
    }
}

/// Unpacks archives and then tells the window what came out.
pub fn extract(h: H, archives: Vec<String>, done: u32) {
    run(move || for a in archives {
        let path = Path::new(&a);
        let mut win = Progress::new(format!("Extracting {}", path.file_name().unwrap_or_default().display()), 2);
        let r = unpack(path, |n, now, all| win.show(&format!("{n} files"), now, all));
        drop(win);
        shell::changed(&folder::parent(&a).unwrap_or_default());
        match r {
            Ok(Some((p, wrong))) => {
                unsafe { PostMessageW(h, done, 0, Box::into_raw(Box::new(p.display().to_string())) as isize); }
                if !wrong.is_empty() { crate::say(0, &format!("Not everything in \"{a}\" could be extracted:\n\n{}{}", wrong[..wrong.len().min(10)].join("\n"), if wrong.len() > 10 { format!("\n\nand {} more", wrong.len() - 10) } else { String::new() })); }
            }
            Ok(None) => {}
            Err(e) => crate::say(0, &format!("\"{a}\" could not be extracted.\n\n{e}")),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    #[test] fn names_stay_inside() {
        let c = |s: &str| clean(s).map(|p| p.display().to_string());
        assert_eq!([c("../a"), c(r"a\..\..\b"), c("a/.. /b"), c("/"), c("a/.")], [None, None, None, None, Some("a".into())]);
        assert_eq!([c("/etc/x"), c("C:/x"), c("a.txt:s"), c("con.txt"), c("COM1"), c("end. ."), c("漢字/😀?.txt"), c("...")].map(|x| x.unwrap()), [r"etc\x", r"C_\x", "a.txt_s", "_con.txt", "_COM1", "end", r"漢字\😀_.txt", "_"].map(String::from));
    }
    #[test] fn unpacks_next_to_the_archive() {
        let d = std::env::temp_dir().join(format!("deskfiles-unpack-{}", std::process::id()));
        fs::create_dir_all(d.join("in")).unwrap();
        for i in 0..60 { fs::write(d.join("in").join(format!("{i}.txt")), vec![i as u8; i * 999]).unwrap(); }
        let tar = |args: &[&str]| assert!(Command::new(r"C:\Windows\System32\tar.exe").args(args).current_dir(&d).status().unwrap().success());
        tar(&["-a", "-cf", "single.zip", "in"]); tar(&["-a", "-cf", "Several.tar.gz", "-C", "in", "7.txt", "8.txt"]); tar(&["-a", "-cf", "x.7z", "in"]);
        fs::write(d.join("single.zip:Zone.Identifier"), "mark").unwrap();
        let go = |n: &str| { let (p, wrong) = unpack(&d.join(n), |_, _, _| false).unwrap().unwrap(); assert!(wrong.is_empty(), "{wrong:?}"); p };
        assert_eq!((go("single.zip"), go("x.7z"), go("Several.tar.gz"), go("Several.tar.gz")), (d.join("in (2)"), d.join("in (3)"), d.join("Several"), d.join("Several (2)")));
        for n in ["in (2)", "in (3)"] { for i in 0..60 { assert_eq!(fs::read(d.join(n).join(format!("{i}.txt"))).unwrap(), vec![i as u8; i * 999]); } }
        assert!(fs::read(d.join("in (2)").join("9.txt:Zone.Identifier")).unwrap() == b"mark" && fs::read(d.join("Several").join("8.txt")).unwrap().len() == 7992);
        fs::write(d.join("bad.zip"), "not an archive").unwrap();
        assert!(unpack(&d.join("bad.zip"), |_, _, _| false).is_err());
        assert!(unpack(&d.join("single.zip"), |_, _, _| true).unwrap().is_none()); // cancelled
        assert_eq!(fs::read_dir(&d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".unpacking")).count(), 0);
        fs::remove_dir_all(d).unwrap();
    }
    /// For the archives in DF_TRY: what came out and how long it took.
    #[test] #[ignore] fn try_these() { for a in std::env::var("DF_TRY").unwrap().split(';') { let t = std::time::Instant::now(); println!("{a}: {:?} in {:?}", unpack(Path::new(a), |_, _, _| false), t.elapsed()); } }
}
