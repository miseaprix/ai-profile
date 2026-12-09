//! Windows: the installed Claude package, Start menu shortcuts, taskbar identity of windows.
//! Claude is never copied: every profile runs the same packaged Claude.exe.
use crate::error::{Result, err};
use crate::icon;
use crate::profile::{Paths, Profile};
use std::ffi::{OsStr, OsString, c_void};
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// Package family of Claude Desktop, the same for every version.
pub const FAMILY: &str = "Claude_pzs8sxrjxfjjc";
/// Prefix of the taskbar identity given to a profile's windows and shortcut.
pub const AUMID_PREFIX: &str = "claude-profile.";

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Reads a NUL-terminated UTF-16 string.
unsafe fn from_wide(p: *const u16) -> OsString {
    if p.is_null() {
        return OsString::new();
    }
    let len = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
    OsString::from_wide(unsafe { std::slice::from_raw_parts(p, len) })
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPackagesByPackageFamily(family: *const u16, count: *mut u32, names: *mut *mut u16, buffer_len: *mut u32, buffer: *mut u16) -> i32;
    fn GetPackagePathByFullName(full_name: *const u16, len: *mut u32, path: *mut u16) -> i32;
    fn GetUserDefaultLocaleName(name: *mut u16, len: i32) -> i32;
}

const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

/// Versions of Claude installed for this user, by full package name.
fn package_names() -> Vec<String> {
    let family = wide(FAMILY);
    let (mut count, mut len) = (0u32, 0u32);
    let first = unsafe { GetPackagesByPackageFamily(family.as_ptr(), &mut count, std::ptr::null_mut(), &mut len, std::ptr::null_mut()) };
    if first != ERROR_INSUFFICIENT_BUFFER || count == 0 {
        return vec![];
    }
    let mut names = vec![std::ptr::null_mut(); count as usize];
    let mut buffer = vec![0u16; len as usize];
    let done = unsafe { GetPackagesByPackageFamily(family.as_ptr(), &mut count, names.as_mut_ptr(), &mut len, buffer.as_mut_ptr()) };
    if done != 0 {
        return vec![];
    }
    names.iter().take(count as usize).map(|&p| unsafe { from_wide(p) }.to_string_lossy().into_owned()).collect()
}

/// `Claude_18.35363.2.0_x64__pzs8sxrjxfjjc` → [18, 35363, 2, 0].
fn version_of(full_name: &str) -> Vec<u64> {
    full_name.split('_').nth(1).unwrap_or("").split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

fn package_path(full_name: &str) -> Option<PathBuf> {
    let name = wide(full_name);
    let mut len = 0u32;
    if unsafe { GetPackagePathByFullName(name.as_ptr(), &mut len, std::ptr::null_mut()) } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    if unsafe { GetPackagePathByFullName(name.as_ptr(), &mut len, buf.as_mut_ptr()) } != 0 {
        return None;
    }
    Some(unsafe { from_wide(buf.as_ptr()) }.into())
}

/// Install folder of the newest Claude. It changes with every update, so it is never stored.
pub fn claude_dir() -> Option<PathBuf> {
    let newest = package_names().into_iter().max_by_key(|n| version_of(n))?;
    package_path(&newest).filter(|p| p.join("app").join("Claude.exe").is_file())
}

pub fn claude_exe() -> Result<PathBuf> {
    match claude_dir() {
        Some(dir) => Ok(dir.join("app").join("Claude.exe")),
        None => err("claude_missing", FAMILY),
    }
}

/// The normal Claude, opened as from the Start menu.
pub const DEFAULT_TARGET: &str = "shell:AppsFolder\\Claude_pzs8sxrjxfjjc!Claude";

/// The square app icon shipped in the package.
pub fn claude_icon_file(claude_dir: &Path) -> PathBuf {
    let assets = claude_dir.join("assets");
    ["Square44x44Logo.targetsize-256_altform-unplated.png", "Square44x44Logo.targetsize-256.png", "Square150x150Logo.scale-400.png"]
        .into_iter()
        .map(|f| assets.join(f))
        .find(|f| f.is_file())
        .unwrap_or_else(|| assets.join("Square150x150Logo.png"))
}

/// "fr-FR", for the interface language.
pub fn user_locale() -> Option<String> {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AttachConsole(pid: u32) -> i32;
    fn GetStdHandle(which: u32) -> *mut c_void;
    fn SetStdHandle(which: u32, handle: *mut c_void) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const c_void, disposition: u32, flags: u32, template: *mut c_void) -> *mut c_void;
}

/// The release build has no console of its own. Typed in a shell, it writes to the shell's.
/// Nothing to do when it already has one (debug build, or output redirected).
pub fn attach_console() {
    const STD_INPUT: u32 = -10i32 as u32;
    const STD_OUTPUT: u32 = -11i32 as u32;
    const STD_ERROR: u32 = -12i32 as u32;
    const READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;
    const SHARE: u32 = 1 | 2;
    const OPEN_EXISTING: u32 = 3;
    let missing = |w| unsafe { GetStdHandle(w) }.is_null();
    if !(missing(STD_OUTPUT) && missing(STD_INPUT)) || unsafe { AttachConsole(u32::MAX) } == 0 {
        return;
    }
    let open = |name: &str| unsafe { CreateFileW(wide(name).as_ptr(), READ_WRITE, SHARE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
    let (input, output) = (open("CONIN$"), open("CONOUT$"));
    unsafe {
        SetStdHandle(STD_INPUT, input);
        SetStdHandle(STD_OUTPUT, output);
        SetStdHandle(STD_ERROR, output);
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
}

/// Ctrl+C and Ctrl+Break no longer end this process; the child in the same console still gets them.
/// A handler is used rather than ignoring the signal, because ignoring is inherited by children.
pub fn ignore_ctrl_c() {
    unsafe extern "system" fn handled(kind: u32) -> i32 {
        (kind <= 1) as i32
    }
    unsafe { SetConsoleCtrlHandler(Some(handled), 1) };
}

// ---- Started from a packaged app ----

/// Programs started from a packaged app (Claude Desktop's terminal, Claude Code in it) can share
/// its container: what they write under AppData lands in that app's private folder, unseen by
/// everything else. Found by writing a file and looking for it in the packages' folders.
pub fn in_other_package(paths: &Paths) -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return false };
    let name = format!(".probe-{}", uuid::Uuid::new_v4());
    let root = paths.root();
    if fs::create_dir_all(&root).is_err() || fs::write(root.join(&name), b"").is_err() {
        return false;
    }
    let rel = root.strip_prefix(&paths.app_support).map(Path::to_path_buf).unwrap_or_default();
    let packages = fs::read_dir(local.join("Packages")).into_iter().flatten().flatten();
    let found = packages.map(|p| p.path().join(r"LocalCache\Roaming").join(&rel).join(&name)).find(|f| f.exists());
    let _ = fs::remove_file(root.join(&name));
    if let Some(f) = &found {
        let _ = fs::remove_file(f);
    }
    found.is_some()
}

/// Opens the app again through Explorer, which starts it outside any container.
pub fn relaunch_outside() -> bool {
    std::env::current_exe().ok().is_some_and(|exe| std::process::Command::new("explorer.exe").arg(exe).spawn().is_ok())
}

// ---- Same path, Windows rules ----

/// Case and trailing separators do not matter on Windows, nor short names (RUNNER~1)
/// when both exist.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b) || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if norm(&x) == norm(&y))
}

// ---- Windows of a process ----

type Hwnd = *mut c_void;

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(cb: unsafe extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
    fn GetWindow(hwnd: Hwnd, cmd: u32) -> Hwnd;
    fn PostMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> i32;
    fn AllowSetForegroundWindow(pid: u32) -> i32;
}

const GW_OWNER: u32 = 4;
const WM_CLOSE: u32 = 0x0010;

/// Visible top-level windows of a process.
pub fn windows_of(pid: u32) -> Vec<Hwnd> {
    unsafe extern "system" fn each(hwnd: Hwnd, lparam: isize) -> i32 {
        let found = unsafe { &mut *(lparam as *mut (u32, Vec<Hwnd>)) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == found.0 && unsafe { IsWindowVisible(hwnd) } != 0 && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
            found.1.push(hwnd);
        }
        1
    }
    let mut found = (pid, vec![]);
    unsafe { EnumWindows(each, &mut found as *mut _ as isize) };
    found.1
}

/// Lets the Claude about to start, or the one it hands over to, come to the front.
pub fn allow_foreground() {
    unsafe { AllowSetForegroundWindow(u32::MAX) };
}

/// Asks the instance to close, then ends it if it is still there 8 s later.
/// Only used on a profile opened by mistake on the wrong data, seconds after it started.
pub fn terminate(pid: i32) -> bool {
    let pid = pid as u32;
    for w in windows_of(pid) {
        unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(8));
        let Ok(mut s) = sysinfo::System::new_with_specifics(sysinfo::RefreshKind::nothing()) else { return };
        let p = sysinfo::Pid::from_u32(pid);
        s.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[p]), true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always));
        if let Some(x) = s.process(p)
            && x.exe().is_some_and(crate::procs::is_claude_exe)
        {
            x.kill();
        }
    });
    true
}

// ---- Taskbar identity (shell property stores, called through their vtables) ----

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
#[repr(C)]
struct PropertyKey {
    fmtid: Guid,
    pid: u32,
}
#[repr(C)]
struct PropVariant {
    vt: u16,
    reserved: [u16; 3],
    value: *mut u16,
    extra: usize,
}

const VT_LPWSTR: u16 = 31;
const IID_PROPERTY_STORE: Guid = Guid(0x886D8EEB, 0x8CF2, 0x4446, [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99]);
const APP_USER_MODEL: (u32, u16, u16, [u8; 8]) = (0x9F4C2855, 0x9F79, 0x4B39, [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3]);
const RELAUNCH_COMMAND: u32 = 2;
const RELAUNCH_ICON: u32 = 3;
const RELAUNCH_NAME: u32 = 4;
const ID: u32 = 5;

fn key(pid: u32) -> PropertyKey {
    let (a, b, c, d) = APP_USER_MODEL;
    PropertyKey { fmtid: Guid(a, b, c, d), pid }
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetPropertyStoreForWindow(hwnd: Hwnd, riid: *const Guid, ppv: *mut *mut c_void) -> i32;
    fn ShellExecuteW(hwnd: Hwnd, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn PropVariantClear(pv: *mut PropVariant) -> i32;
}

/// An IPropertyStore, released when dropped.
struct Store(*mut c_void);

impl Store {
    unsafe fn slot<T: Copy>(&self, index: usize) -> T {
        let vtable = unsafe { *(self.0 as *const *const usize) };
        unsafe { std::mem::transmute_copy(&*vtable.add(index)) }
    }
    fn get(&self, pid: u32) -> Option<String> {
        let f: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> i32 = unsafe { self.slot(5) };
        let mut v = PropVariant { vt: 0, reserved: [0; 3], value: std::ptr::null_mut(), extra: 0 };
        if unsafe { f(self.0, &key(pid), &mut v) } < 0 {
            return None;
        }
        let out = (v.vt == VT_LPWSTR).then(|| unsafe { from_wide(v.value) }.to_string_lossy().into_owned());
        unsafe { PropVariantClear(&mut v) };
        out
    }
    fn set(&self, pid: u32, value: &OsStr) -> bool {
        let f: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> i32 = unsafe { self.slot(6) };
        let mut text = wide(value);
        let v = PropVariant { vt: VT_LPWSTR, reserved: [0; 3], value: text.as_mut_ptr(), extra: 0 };
        unsafe { f(self.0, &key(pid), &v) >= 0 }
    }
    fn commit(&self) -> bool {
        let f: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { self.slot(7) };
        unsafe { f(self.0) >= 0 }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let release: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { self.slot(2) };
        unsafe { release(self.0) };
    }
}

fn window_store(hwnd: Hwnd) -> Option<Store> {
    let mut p = std::ptr::null_mut();
    (unsafe { SHGetPropertyStoreForWindow(hwnd, &IID_PROPERTY_STORE, &mut p) } >= 0 && !p.is_null()).then_some(Store(p))
}

pub fn aumid(id: &str) -> String {
    format!("{AUMID_PREFIX}{id}")
}

/// What a profile's windows and shortcut carry, so that the taskbar groups and draws them apart.
pub struct Identity {
    pub aumid: String,
    pub name: String,
    pub icon: PathBuf,
    pub command: String,
}

pub fn identity(paths: &Paths, p: &Profile, exe: &Path) -> Identity {
    Identity {
        aumid: aumid(&p.id),
        name: format!("Claude {}", p.name),
        icon: ico_path(paths, &p.id),
        command: format!("\"{}\" app {}", exe.display(), p.id),
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn LoadImageW(instance: *mut c_void, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> *mut c_void;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SendMessageTimeoutW(hwnd: Hwnd, msg: u32, w: usize, l: isize, flags: u32, timeout: u32, result: *mut usize) -> isize;
}

/// Large and small icons loaded from a profile's .ico, kept while this app runs:
/// the windows that show them need them to stay valid.
fn loaded_icons(ico: &Path) -> Option<(usize, usize)> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: Mutex<Option<HashMap<(PathBuf, std::time::SystemTime), (usize, usize)>>> = Mutex::new(None);
    let key = (ico.to_path_buf(), fs::metadata(ico).ok()?.modified().ok()?);
    let mut cache = CACHE.lock().ok()?;
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(found) = cache.get(&key) {
        return Some(*found);
    }
    const IMAGE_ICON: u32 = 1;
    const LR_LOADFROMFILE: u32 = 0x10;
    let name = wide(ico);
    let load = |metric_x: i32, metric_y: i32| unsafe {
        LoadImageW(std::ptr::null_mut(), name.as_ptr(), IMAGE_ICON, GetSystemMetrics(metric_x), GetSystemMetrics(metric_y), LR_LOADFROMFILE) as usize
    };
    let (big, small) = (load(11, 12), load(49, 50)); // SM_CXICON, SM_CXSMICON
    (big != 0 && small != 0).then(|| *cache.entry(key).or_insert((big, small)))
}

/// The window's own icon is what its taskbar button shows. Claude sets its own; put the profile's back.
fn set_window_icon(hwnd: Hwnd, ico: &Path) {
    const WM_GETICON: u32 = 0x7F;
    const WM_SETICON: u32 = 0x80;
    const SMTO_ABORTIFHUNG: u32 = 2;
    let Some((big, small)) = loaded_icons(ico) else { return };
    let send = |msg, kind: usize, icon: usize| {
        let mut out = 0usize;
        unsafe { SendMessageTimeoutW(hwnd, msg, kind, icon as isize, SMTO_ABORTIFHUNG, 500, &mut out) };
        out
    };
    if send(WM_GETICON, 1, 0) != big {
        send(WM_SETICON, 1, big);
        send(WM_SETICON, 0, small);
    }
}

/// Gives the profile's identity to every window of the instance that lacks it. Returns how many changed.
pub fn tag_windows(pid: u32, who: &Identity) -> usize {
    let mut changed = 0;
    for w in windows_of(pid) {
        if who.icon.is_file() {
            set_window_icon(w, &who.icon);
        }
        let Some(store) = window_store(w) else { continue };
        // Tagged already, unless its icon was missing then and is there now.
        if store.get(ID).as_deref() == Some(who.aumid.as_str()) && (store.get(RELAUNCH_ICON).is_some() || !who.icon.is_file()) {
            continue;
        }
        // Relaunch details first: Windows reads them when the identity is set.
        store.set(RELAUNCH_COMMAND, OsStr::new(&who.command));
        store.set(RELAUNCH_NAME, OsStr::new(&who.name));
        if who.icon.is_file() {
            let mut icon = who.icon.as_os_str().to_owned();
            icon.push(",0");
            store.set(RELAUNCH_ICON, &icon);
        }
        if store.set(ID, OsStr::new(&who.aumid)) && store.commit() {
            changed += 1;
        }
    }
    changed
}

// ---- Shortcuts in the Start menu ----

pub fn ico_path(paths: &Paths, id: &str) -> PathBuf {
    paths.root().join("icons").join(format!("{id}.ico"))
}

pub fn launcher_path(paths: &Paths, name: &str) -> PathBuf {
    paths.applications.join(format!("Claude {name}.lnk"))
}

/// What a shortcut points to.
#[derive(Debug, PartialEq)]
pub struct Link {
    pub target: PathBuf,
    pub args: String,
    pub icon: PathBuf,
    pub aumid: Option<String>,
}

fn shortcuts(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))).collect()
}

fn launchers(paths: &Paths, id: &str) -> Vec<PathBuf> {
    let own = aumid(id);
    shortcuts(&paths.applications).into_iter().filter(|f| link::read(f).is_some_and(|l| l.aumid.as_deref() == Some(own.as_str()))).collect()
}

pub fn launcher_is_current(paths: &Paths, p: &Profile, exe: &Path) -> bool {
    let who = identity(paths, p, exe);
    link::read(&launcher_path(paths, &p.name)).is_some_and(|l| {
        same_path(&l.target, exe) && l.args == format!("app {}", p.id) && l.aumid.as_deref() == Some(who.aumid.as_str()) && (!who.icon.is_file() || same_path(&l.icon, &who.icon))
    })
}

/// "Claude <Name>" in the Start menu. It runs `claude-profile app <id>`.
pub fn write_launcher(paths: &Paths, p: &Profile, exe: &Path) -> Result<()> {
    let file = launcher_path(paths, &p.name);
    let own = launchers(paths, &p.id);
    if file.exists() && !own.iter().any(|f| same_path(f, &file)) {
        return err("launcher_exists", file.display());
    }
    for old in own {
        fs::remove_file(old)?;
    }
    fs::create_dir_all(&paths.applications)?;
    if paths.icon(&p.id).exists() {
        icon::to_ico(&paths.icon(&p.id), &ico_path(paths, &p.id))?;
    }
    let who = identity(paths, p, exe);
    let link = Link { target: exe.into(), args: format!("app {}", p.id), icon: who.icon, aumid: Some(who.aumid) };
    link::write(&file, &link, &who.name).or_else(|e| err("io", format!("{}: {e}", file.display())))
}

pub fn remove_launcher(paths: &Paths, id: &str) -> Result<()> {
    for f in launchers(paths, id) {
        fs::remove_file(f)?;
    }
    Ok(())
}

/// Opens a web page in the default browser.
pub fn open_url(url: &str) {
    let (op, file) = (wide("open"), wide(url));
    unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
}

/// `.lnk` files through IShellLinkW, IPersistFile and their property store.
mod link {
    use super::{Link, Store, wide};
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::Path;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};

    fn init() {
        // Already initialised on this thread is fine.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    }

    fn text(buf: &[u16]) -> OsString {
        OsString::from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
    }

    fn store(l: &IShellLinkW) -> Option<Store> {
        let unknown: windows::core::IUnknown = l.cast().ok()?;
        let mut p = std::ptr::null_mut();
        let iid = super::IID_PROPERTY_STORE;
        let qi: unsafe extern "system" fn(*mut std::ffi::c_void, *const super::Guid, *mut *mut std::ffi::c_void) -> i32 = unsafe {
            let vtable = *(unknown.as_raw() as *const *const usize);
            std::mem::transmute_copy(&*vtable)
        };
        (unsafe { qi(unknown.as_raw(), &iid, &mut p) } >= 0 && !p.is_null()).then_some(Store(p))
    }

    pub fn read(file: &Path) -> Option<Link> {
        init();
        let l: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let name = wide(file);
        unsafe { l.cast::<IPersistFile>().ok()?.Load(PCWSTR(name.as_ptr()), STGM_READ) }.ok()?;
        let mut target = [0u16; 1024];
        let mut args = [0u16; 2048];
        let mut icon = [0u16; 1024];
        let mut index = 0;
        unsafe {
            l.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
            l.GetArguments(&mut args).ok()?;
            let _ = l.GetIconLocation(&mut icon, &mut index);
        }
        let aumid = store(&l).and_then(|s| s.get(super::ID));
        Some(Link { target: text(&target).into(), args: text(&args).to_string_lossy().into_owned(), icon: text(&icon).into(), aumid })
    }

    pub fn write(file: &Path, link: &Link, description: &str) -> windows::core::Result<()> {
        init();
        let l: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
        let (target, args, desc) = (wide(&link.target), wide(&link.args), wide(description));
        unsafe {
            l.SetPath(PCWSTR(target.as_ptr()))?;
            l.SetArguments(PCWSTR(args.as_ptr()))?;
            l.SetDescription(PCWSTR(desc.as_ptr()))?;
            if link.icon.is_file() {
                let icon = wide(&link.icon);
                l.SetIconLocation(PCWSTR(icon.as_ptr()), 0)?;
            }
        }
        if let (Some(aumid), Some(store)) = (&link.aumid, store(&l)) {
            store.set(super::ID, std::ffi::OsStr::new(aumid));
            store.commit();
        }
        let name = wide(file);
        unsafe { l.cast::<IPersistFile>()?.Save(PCWSTR(name.as_ptr()), true) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testing::*;

    #[test]
    fn newest_package_wins() {
        let names = ["Claude_18.35363.2.0_x64__pzs8sxrjxfjjc", "Claude_18.57950.1.0_x64__pzs8sxrjxfjjc", "Claude_9.99999.9.0_x64__pzs8sxrjxfjjc"];
        assert_eq!(names.iter().max_by_key(|n| version_of(n)), Some(&names[1]));
    }

    #[test]
    fn short_names_are_the_same_file() {
        let d = tempfile::tempdir().unwrap();
        let long = d.path().join("dossier tres long");
        fs::create_dir(&long).unwrap();
        let mut buf = [0u16; 260];
        let n = unsafe { GetShortPathNameW(wide(&long).as_ptr(), buf.as_mut_ptr(), 260) } as usize;
        let short = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        assert!(same_path(&short, &long), "{} / {}", short.display(), long.display());
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, len: u32) -> u32;
    }

    #[test]
    fn paths_compare_like_windows() {
        assert!(same_path(Path::new(r"C:\Users\A\x\"), Path::new("c:/users/a/X")));
        assert!(!same_path(Path::new(r"C:\Users\A\x"), Path::new(r"C:\Users\A\xy")));
    }

    #[test]
    fn shortcut_lifecycle() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let exe = d.path().join("claude-profile.exe");
        fs::write(&exe, b"").unwrap();
        let mut x = profile(&p, "client", "Client");
        write_launcher(&p, &x, &exe).unwrap();
        let file = launcher_path(&p, "Client");
        let l = link::read(&file).unwrap();
        assert_eq!((l.args.as_str(), l.aumid.as_deref()), ("app client", Some("claude-profile.client")));
        assert!(same_path(&l.target, &exe));
        assert!(launcher_is_current(&p, &x, &exe));

        // Renamed: the old shortcut goes, a foreign one is never replaced.
        x.name = "Client B".into();
        assert!(!launcher_is_current(&p, &x, &exe));
        write_launcher(&p, &x, &exe).unwrap();
        assert!(!file.exists() && launcher_path(&p, "Client B").exists());
        fs::write(launcher_path(&p, "Other"), b"not mine").unwrap();
        let other = profile(&p, "other", "Other");
        assert_eq!(write_launcher(&p, &other, &exe).unwrap_err().code, "launcher_exists");

        remove_launcher(&p, "client").unwrap();
        assert!(!launcher_path(&p, "Client B").exists() && launcher_path(&p, "Other").exists());
    }
}
