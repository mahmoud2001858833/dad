//! نظام ملفات في الذاكرة، بأسماء `std::fs` نفسها. يختفي مع إغلاق الصفحة.

use crate::time::wall;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct Data {
    bytes: Vec<u8>,
    /// ثوانٍ منذ ١٩٧٠.
    changed: f64,
}

#[derive(Clone)]
enum Node {
    Dir,
    File(Rc<RefCell<Data>>),
}

struct Disk {
    all: BTreeMap<PathBuf, Node>,
    here: PathBuf,
}

const TEMP: &str = "/مؤقت";
/// هنا يبدأ البرنامج، وفيه ملفات المستخدم وحدها.
const HOME: &str = "/مشروع";

impl Disk {
    fn new() -> Self {
        let dirs = ["/", TEMP, HOME].map(|p| (PathBuf::from(p), Node::Dir));
        Disk {
            all: dirs.into(),
            here: HOME.into(),
        }
    }

    fn full(&self, p: &Path) -> PathBuf {
        let mut out = PathBuf::from("/");
        for c in self.here.join(p).components() {
            match c {
                Component::ParentDir => {
                    out.pop();
                }
                Component::Normal(n) => out.push(n),
                _ => {}
            }
        }
        out
    }

    fn get(&self, p: &Path) -> Result<(PathBuf, Node)> {
        let p = self.full(p);
        match self.all.get(&p) {
            Some(n) => Ok((p, n.clone())),
            None => Err(ErrorKind::NotFound.into()),
        }
    }

    /// المجلد الذي سيقع فيه شيء جديد موجود؟
    fn room(&self, p: &Path) -> Result<()> {
        match p.parent().and_then(|d| self.all.get(d)) {
            Some(Node::Dir) => Ok(()),
            Some(Node::File(_)) => Err(ErrorKind::NotADirectory.into()),
            None => Err(ErrorKind::NotFound.into()),
        }
    }

    fn below<'a>(&'a self, p: &'a Path) -> impl Iterator<Item = &'a PathBuf> {
        self.all.keys().filter(move |k| *k != p && k.starts_with(p))
    }
}

thread_local! {
    static DISK: RefCell<Disk> = RefCell::new(Disk::new());
}

fn disk<T>(f: impl FnOnce(&mut Disk) -> T) -> T {
    DISK.with_borrow_mut(f)
}

/// قرص جديد فارغ.
pub fn wipe() {
    DISK.set(Disk::new());
}

/// كل الملفات ومحتواها، بمساراتها الكاملة.
pub fn everything() -> Vec<(PathBuf, Vec<u8>)> {
    disk(|d| {
        let files = d.all.iter().filter_map(|(p, n)| match n {
            Node::File(f) => Some((p.clone(), f.borrow().bytes.clone())),
            Node::Dir => None,
        });
        files.collect()
    })
}

pub fn here() -> PathBuf {
    disk(|d| d.here.clone())
}

pub fn temp() -> PathBuf {
    TEMP.into()
}

pub fn enter(p: &Path) -> Result<()> {
    disk(|d| match d.get(p)? {
        (p, Node::Dir) => {
            d.here = p;
            Ok(())
        }
        _ => Err(ErrorKind::NotADirectory.into()),
    })
}

// ───── الوصف ─────

pub struct Permissions;

impl Permissions {
    pub fn readonly(&self) -> bool {
        false
    }
}

pub struct FileType(bool);

impl FileType {
    pub fn is_dir(&self) -> bool {
        self.0
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
}

pub struct Metadata {
    dir: bool,
    len: u64,
    changed: f64,
}

#[allow(clippy::len_without_is_empty)]
impl Metadata {
    fn of(n: &Node) -> Self {
        match n {
            Node::Dir => Metadata {
                dir: true,
                len: 0,
                changed: 0.0,
            },
            Node::File(f) => Metadata {
                dir: false,
                len: f.borrow().bytes.len() as u64,
                changed: f.borrow().changed,
            },
        }
    }
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn modified(&self) -> Result<SystemTime> {
        let d = Duration::try_from_secs_f64(self.changed).unwrap_or_default();
        Ok(UNIX_EPOCH + d)
    }
    pub fn permissions(&self) -> Permissions {
        Permissions
    }
}

pub fn metadata(p: impl AsRef<Path>) -> Result<Metadata> {
    disk(|d| d.get(p.as_ref())).map(|(_, n)| Metadata::of(&n))
}

pub fn symlink_metadata(p: impl AsRef<Path>) -> Result<Metadata> {
    metadata(p)
}

pub fn is_file(p: &Path) -> bool {
    metadata(p).is_ok_and(|m| !m.dir)
}

pub fn is_dir(p: &Path) -> bool {
    metadata(p).is_ok_and(|m| m.dir)
}

pub fn present(p: &Path) -> bool {
    metadata(p).is_ok()
}

pub fn absolute(p: &Path) -> Result<PathBuf> {
    Ok(disk(|d| d.full(p)))
}

pub fn canonicalize(p: impl AsRef<Path>) -> Result<PathBuf> {
    disk(|d| d.get(p.as_ref())).map(|(p, _)| p)
}

pub struct DirEntry {
    path: PathBuf,
    dir: bool,
}

impl DirEntry {
    pub fn file_name(&self) -> OsString {
        self.path.file_name().unwrap_or_default().to_owned()
    }
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }
    pub fn file_type(&self) -> Result<FileType> {
        Ok(FileType(self.dir))
    }
}

pub type ReadDir = std::vec::IntoIter<Result<DirEntry>>;

pub fn read_dir(p: impl AsRef<Path>) -> Result<ReadDir> {
    let p = p.as_ref();
    disk(|d| {
        let (full, Node::Dir) = d.get(p)? else {
            return Err(ErrorKind::NotADirectory.into());
        };
        let inside = d.all.iter().filter(|(k, _)| k.parent() == Some(&full));
        let all = inside.map(|(k, n)| {
            Ok(DirEntry {
                path: p.join(k.file_name().unwrap_or_default()),
                dir: matches!(n, Node::Dir),
            })
        });
        Ok(all.collect::<Vec<_>>().into_iter())
    })
}

// ───── التغيير ─────

pub fn create_dir_all(p: impl AsRef<Path>) -> Result<()> {
    disk(|d| {
        let full = d.full(p.as_ref());
        for a in full.ancestors() {
            if let Some(Node::File(_)) = d.all.get(a) {
                return Err(match a == full {
                    true => ErrorKind::AlreadyExists.into(),
                    false => ErrorKind::NotADirectory.into(),
                });
            }
        }
        for a in full.ancestors() {
            d.all.insert(a.to_owned(), Node::Dir);
        }
        Ok(())
    })
}

pub fn remove_file(p: impl AsRef<Path>) -> Result<()> {
    disk(|d| match d.get(p.as_ref())? {
        (p, Node::File(_)) => {
            d.all.remove(&p);
            Ok(())
        }
        _ => Err(ErrorKind::IsADirectory.into()),
    })
}

fn remove(p: &Path, all: bool) -> Result<()> {
    disk(|d| {
        let (full, Node::Dir) = d.get(p)? else {
            return Err(ErrorKind::NotADirectory.into());
        };
        if full == Path::new("/") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if !all && d.below(&full).next().is_some() {
            return Err(ErrorKind::DirectoryNotEmpty.into());
        }
        d.all.retain(|k, _| !k.starts_with(&full));
        Ok(())
    })
}

pub fn remove_dir(p: impl AsRef<Path>) -> Result<()> {
    remove(p.as_ref(), false)
}

pub fn remove_dir_all(p: impl AsRef<Path>) -> Result<()> {
    remove(p.as_ref(), true)
}

pub fn read(p: impl AsRef<Path>) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut f = File::open(p.as_ref())?;
    if f.data.is_none() {
        return Err(ErrorKind::IsADirectory.into());
    }
    f.read_to_end(&mut out)?;
    Ok(out)
}

pub fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<()> {
    File::create(p)?.write_all(bytes.as_ref())
}

pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<u64> {
    let bytes = read(from)?;
    write(to, &bytes)?;
    Ok(bytes.len() as u64)
}

pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<()> {
    disk(|d| {
        let (old, node) = d.get(from.as_ref())?;
        let new = d.full(to.as_ref());
        d.room(&new)?;
        if old == new {
            return Ok(());
        }
        if new.starts_with(&old) {
            return Err(ErrorKind::InvalidInput.into());
        }
        match (&node, d.all.get(&new)) {
            (Node::File(_), Some(Node::Dir)) => return Err(ErrorKind::IsADirectory.into()),
            (Node::Dir, Some(Node::File(_))) => return Err(ErrorKind::NotADirectory.into()),
            (Node::Dir, Some(Node::Dir)) if d.below(&new).next().is_some() => {
                return Err(ErrorKind::DirectoryNotEmpty.into())
            }
            _ => {}
        }
        let moved: Vec<PathBuf> = d.below(&old).cloned().collect();
        for k in moved {
            if let (Some(n), Ok(rest)) = (d.all.remove(&k), k.strip_prefix(&old)) {
                d.all.insert(new.join(rest), n);
            }
        }
        d.all.remove(&old);
        d.all.insert(new, node);
        Ok(())
    })
}

// ───── ملف مفتوح ─────

pub fn open(p: impl AsRef<Path>) -> Result<File> {
    File::open(p)
}

pub fn create(p: impl AsRef<Path>) -> Result<File> {
    File::create(p)
}

pub fn append(p: impl AsRef<Path>) -> Result<File> {
    OpenOptions::new().create(true).append(true).open(p)
}

pub struct File {
    /// غائبة إن كان مجلداً: فتحه ينجح، وقراءته لا.
    data: Option<Rc<RefCell<Data>>>,
    at: usize,
    append: bool,
    can_write: bool,
}

impl File {
    pub fn open(p: impl AsRef<Path>) -> Result<File> {
        OpenOptions::new().open(p)
    }

    pub fn create(p: impl AsRef<Path>) -> Result<File> {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(p)
    }

    pub fn metadata(&self) -> Result<Metadata> {
        Ok(Metadata::of(
            &self.data.clone().map_or(Node::Dir, Node::File),
        ))
    }

    fn data(&self) -> Result<&Rc<RefCell<Data>>> {
        self.data
            .as_ref()
            .ok_or_else(|| Error::from(ErrorKind::IsADirectory))
    }
}

#[derive(Default)]
pub struct OpenOptions {
    create: bool,
    write: bool,
    append: bool,
    truncate: bool,
}

impl OpenOptions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn create(&mut self, v: bool) -> &mut Self {
        self.create = v;
        self
    }
    pub fn write(&mut self, v: bool) -> &mut Self {
        self.write = v;
        self
    }
    pub fn append(&mut self, v: bool) -> &mut Self {
        self.append = v;
        self
    }
    pub fn truncate(&mut self, v: bool) -> &mut Self {
        self.truncate = v;
        self
    }

    pub fn open(&self, p: impl AsRef<Path>) -> Result<File> {
        let can_write = self.write || self.append;
        let now = wall();
        disk(|d| {
            let full = d.full(p.as_ref());
            let data = match d.all.get(&full) {
                Some(Node::Dir) if can_write => return Err(ErrorKind::IsADirectory.into()),
                Some(Node::Dir) => None,
                Some(Node::File(f)) => {
                    if self.truncate {
                        *f.borrow_mut() = Data {
                            bytes: vec![],
                            changed: now,
                        };
                    }
                    Some(f.clone())
                }
                None if self.create => {
                    d.room(&full)?;
                    let made = Rc::new(RefCell::new(Data {
                        bytes: vec![],
                        changed: now,
                    }));
                    d.all.insert(full, Node::File(made.clone()));
                    Some(made)
                }
                None => return Err(ErrorKind::NotFound.into()),
            };
            Ok(File {
                data,
                at: 0,
                append: self.append,
                can_write,
            })
        })
    }
}

impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let data = self.data()?.borrow();
        let rest = data.bytes.get(self.at..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        drop(data);
        self.at += n;
        Ok(n)
    }
}

impl Write for File {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        if !self.can_write {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let mut data = self.data()?.borrow_mut();
        let start = if self.append {
            data.bytes.len()
        } else {
            self.at
        };
        let end = start + buf.len();
        if data.bytes.len() < end {
            data.bytes.resize(end, 0);
        }
        data.bytes[start..end].copy_from_slice(buf);
        data.changed = wall();
        drop(data);
        self.at = end;
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        let len = self.data()?.borrow().bytes.len() as i64;
        let at = match to {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::End(n) => len + n,
            SeekFrom::Current(n) => self.at as i64 + n,
        };
        self.at = usize::try_from(at).map_err(|_| Error::from(ErrorKind::InvalidInput))?;
        Ok(at as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind<T>(r: Result<T>) -> Option<ErrorKind> {
        r.err().map(|e| e.kind())
    }

    #[test]
    fn files_and_folders() {
        wipe();
        assert_eq!(kind(read("أ.txt")), Some(ErrorKind::NotFound));
        assert_eq!(kind(write("م/أ.txt", "س")), Some(ErrorKind::NotFound));
        create_dir_all("م/ن").expect("مجلد");
        write("م/أ.txt", "سلام").expect("كتابة");
        write("م/أ.txt", "س").expect("كتابة");
        assert_eq!(read("م/ن/../أ.txt").ok(), Some("س".into()));
        assert_eq!(kind(remove_dir("م")), Some(ErrorKind::DirectoryNotEmpty));
        assert_eq!(
            kind(create_dir_all("م/أ.txt/ب")),
            Some(ErrorKind::NotADirectory)
        );
        assert_eq!(kind(read("م")), Some(ErrorKind::IsADirectory));
        let names: Vec<_> = read_dir("م")
            .expect("قائمة")
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(names, [PathBuf::from("م/أ.txt"), "م/ن".into()]);
        rename("م", "ك").expect("نقل");
        assert!(is_file(Path::new("/مشروع/ك/أ.txt")) && !present(Path::new("م")));
        assert_eq!(kind(rename("ك", "ك/ن/ك")), Some(ErrorKind::InvalidInput));
        enter(Path::new("ك")).expect("دخول");
        assert!(is_file(Path::new("أ.txt")));
        remove_dir_all("/مشروع/ك").expect("حذف");
        assert_eq!(everything(), []);
    }

    #[test]
    fn open_files() {
        wipe();
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open("أ")
            .expect("فتح");
        f.write_all(b"12").expect("كتابة");
        write("أ", "abc").expect("كتابة");
        f.write_all(b"3").expect("كتابة");
        let mut r = File::open("أ").expect("فتح");
        assert_eq!(r.seek(SeekFrom::End(-2)).ok(), Some(2));
        let mut s = String::new();
        r.read_to_string(&mut s).expect("قراءة");
        assert_eq!(s, "c3");
        assert_eq!(kind(r.write(b"x")), Some(ErrorKind::PermissionDenied));
        assert_eq!(
            kind(r.seek(SeekFrom::Current(-9))),
            Some(ErrorKind::InvalidInput)
        );
    }
}
