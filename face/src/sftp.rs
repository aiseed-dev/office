//! **Open a folder on a server over SFTP** (the decision "Open a folder on a server over SFTP").
//!
//! The connection is made by the machine's own OpenSSH `sftp` command, run in batch mode
//! (`-b -`, `-o BatchMode=yes`). So `~/.ssh/config`, the keys, ssh-agent and known_hosts are
//! the user's own, and this program never asks for, holds or stores a password or a key.
//!
//! Nothing here draws or talks to the window: the caller runs these functions off the UI
//! thread. Every call starts one `sftp` process, ends it by a timeout when the server hangs,
//! and returns [`SftpErr`] with a reason the caller can turn into a sentence.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// For tests only: a config file given to `sftp` as `-F <file>`, so that a test server can be
/// used without touching the user's `~/.ssh`.
pub const CONFIG_ENV: &str = "OFFICEWORK_SSH_CONFIG";

/// The seconds `ConnectTimeout` waits for the server.
const CONNECT_SECS: u64 = 10;
/// The longest a listing or a lock call may take in all.
pub const SHORT: Duration = Duration::from_secs(45);
/// The longest a transfer of documents may take in all.
pub const LONG: Duration = Duration::from_secs(300);
/// A file up to this size is read again, when a save checks that the server file is unchanged.
const COMPARE_BYTES: u64 = 8 * 1024 * 1024;

// ---- Addresses ------------------------------------------------------------

/// A place on a server: `sftp://user@host:port/path` or `user@host:path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addr {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    /// The path on the server. A path without a leading `/` is relative to the home folder.
    pub path: String,
}

/// Why a text is not an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddrErr {
    Empty,
    NoHost,
    BadPort,
}

impl Addr {
    /// Reads either form. The ssh form needs a `:` (`host:` alone is the home folder); a
    /// plain word is not an address.
    pub fn parse(text: &str) -> Result<Addr, AddrErr> {
        let t = text.trim();
        if t.is_empty() {
            return Err(AddrErr::Empty);
        }
        if let Some(rest) = strip_scheme(t) {
            let (auth, path) = match rest.find('/') {
                Some(i) => (&rest[..i], rest[i..].to_string()),
                None => (rest, String::new()),
            };
            let (user, hostport) = split_user(auth);
            let (host, port) = split_port(hostport)?;
            if host.is_empty() {
                return Err(AddrErr::NoHost);
            }
            // `sftp://host/~/dir` is the home folder, as in the other tools
            let path = match path.strip_prefix("/~/") {
                Some(r) => r.to_string(),
                None if path == "/~" => String::new(),
                None => path,
            };
            return Ok(Addr { user, host, port, path: percent_decode(&path) });
        }
        // user@host:path (the colon after the host; an IPv6 host is written [::1])
        let (user, rest) = split_user(t);
        let (host, path) = if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']').ok_or(AddrErr::NoHost)?;
            let after = &r[end + 1..];
            (r[..end].to_string(), after.strip_prefix(':').ok_or(AddrErr::NoHost)?.to_string())
        } else {
            let i = rest.find(':').ok_or(AddrErr::NoHost)?;
            (rest[..i].to_string(), rest[i + 1..].to_string())
        };
        if host.is_empty() || host.contains('/') {
            return Err(AddrErr::NoHost);
        }
        Ok(Addr { user, host, port: None, path })
    }

    /// The `user@host` (or `host`) argument of `sftp`.
    pub fn target(&self) -> String {
        match &self.user {
            Some(u) => format!("{u}@{}", self.host),
            None => self.host.clone(),
        }
    }

    /// `sftp://user@host:port/path`, the form that is remembered and shown.
    pub fn url(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        let port = self.port.map(|p| format!(":{p}")).unwrap_or_default();
        let path = if self.path.starts_with('/') {
            percent_encode(&self.path)
        } else if self.path.is_empty() {
            String::new()
        } else {
            format!("/~/{}", percent_encode(&self.path))
        };
        match &self.user {
            Some(u) => format!("sftp://{u}@{host}{port}{path}"),
            None => format!("sftp://{host}{port}{path}"),
        }
    }

    /// The same server with another path.
    pub fn with_path(&self, path: &str) -> Addr {
        Addr { path: path.to_string(), ..self.clone() }
    }

    /// An item of this folder.
    pub fn join(&self, name: &str) -> Addr {
        let p = if self.path.is_empty() || self.path == "." {
            name.to_string()
        } else if self.path.ends_with('/') {
            format!("{}{name}", self.path)
        } else {
            format!("{}/{name}", self.path)
        };
        self.with_path(&p)
    }

    /// The folder above, or none at the top (`/`).
    pub fn parent(&self) -> Option<Addr> {
        let p = self.path.trim_end_matches('/');
        if p.is_empty() {
            return None;
        }
        let i = p.rfind('/')?;
        Some(self.with_path(if i == 0 { "/" } else { &p[..i] }))
    }

    /// The last name of the path.
    pub fn name(&self) -> String {
        self.path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
    }

    /// `user@host:port`, the identity of the server (the name of its cache folder is made
    /// from it).
    pub fn server_id(&self) -> String {
        let port = self.port.map(|p| format!(":{p}")).unwrap_or_default();
        format!("{}{port}", self.target())
    }
}

fn strip_scheme(t: &str) -> Option<&str> {
    let l = t.get(..7)?;
    l.eq_ignore_ascii_case("sftp://").then(|| &t[7..])
}

fn split_user(s: &str) -> (Option<String>, &str) {
    match s.rfind('@') {
        Some(i) if i > 0 => (Some(s[..i].to_string()), &s[i + 1..]),
        _ => (None, s),
    }
}

fn split_port(s: &str) -> Result<(String, Option<u16>), AddrErr> {
    if let Some(r) = s.strip_prefix('[') {
        let end = r.find(']').ok_or(AddrErr::NoHost)?;
        let port = match r[end + 1..].strip_prefix(':') {
            Some(p) => Some(p.parse::<u16>().map_err(|_| AddrErr::BadPort)?),
            None => None,
        };
        return Ok((r[..end].to_string(), port));
    }
    match s.rsplit_once(':') {
        Some((h, p)) => Ok((h.to_string(), Some(p.parse::<u16>().map_err(|_| AddrErr::BadPort)?))),
        None => Ok((s.to_string(), None)),
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            ' ' | '%' | '#' | '?' => out.push_str(&format!("%{:02X}", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

// ---- The listing ----------------------------------------------------------

/// One line of `ls -l`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// The date as `ls -l` writes it (`Dec 20 12:34`, to the minute)
    pub date: String,
}

/// Reads the lines of `ls -l`. Lines that are not entries (the echo of the command, `total`)
/// are skipped, and so are `.` and `..`.
pub fn parse_ls(out: &str) -> Vec<Item> {
    out.lines().filter_map(parse_ls_line).filter(|i| i.name != "." && i.name != "..").collect()
}

fn parse_ls_line(line: &str) -> Option<Item> {
    let line = line.trim_end_matches(['\r', '\n']);
    let b = line.as_bytes();
    // `drwxr-xr-x` : the kind and nine permission characters
    if b.len() < 11 || !matches!(b[0], b'-' | b'd' | b'l' | b'b' | b'c' | b'p' | b's') {
        return None;
    }
    if !b[1..10].iter().all(|c| b"rwxsStT-".contains(c)) {
        return None;
    }
    // After the permissions: links, owner, group, size, month, day, time or year, name
    let mut rest = &line[10..];
    let mut fields: Vec<&str> = Vec::new();
    for _ in 0..7 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        fields.push(&rest[..end]);
        rest = &rest[end..];
    }
    let name = rest.trim_start_matches([' ', '\t']);
    if name.is_empty() {
        return None;
    }
    let size: u64 = fields[3].parse().ok()?;
    let date = format!("{} {} {}", fields[4], fields[5], fields[6]);
    // A link shows as `name -> target`; the name is what is listed
    let name = if b[0] == b'l' { name.split(" -> ").next().unwrap_or(name) } else { name };
    Some(Item { name: name.to_string(), is_dir: b[0] == b'd', size, date })
}

// ---- Errors ---------------------------------------------------------------

/// Why a call to the server failed. The words are the caller's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpErr {
    /// There is no `sftp` command on this machine
    NoSftp,
    /// The server wants a password (or the keys did not fit)
    Auth(String),
    /// The server is not in known_hosts, or its key changed
    HostKey(String),
    /// No name, no route, refused, no answer
    Connect(String),
    /// The call took too long and was cut
    Timeout,
    /// The server answered with an error (no such folder, no permission, …)
    Failed(String),
    /// The file on the server changed after it was opened
    Changed,
}

fn classify(stderr: &str) -> SftpErr {
    let t = stderr.trim();
    let lower = t.to_ascii_lowercase();
    if lower.contains("host key verification failed")
        || lower.contains("remote host identification has changed")
        || lower.contains("no matching host key")
    {
        SftpErr::HostKey(t.to_string())
    } else if lower.contains("permission denied (") || lower.contains("too many authentication failures") {
        SftpErr::Auth(t.to_string())
    } else if lower.contains("could not resolve")
        || lower.contains("connection refused")
        || lower.contains("connection timed out")
        || lower.contains("no route to host")
        || lower.contains("network is unreachable")
        || lower.contains("connection closed")
        || lower.contains("connection reset")
        || lower.contains("timed out")
    {
        SftpErr::Connect(t.to_string())
    } else {
        SftpErr::Failed(t.to_string())
    }
}

// ---- Running sftp ----------------------------------------------------------

/// The `sftp` command of this machine: found on PATH, and on Windows also in the system
/// OpenSSH folder.
pub fn find_sftp() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "sftp.exe" } else { "sftp" };
    if let Some(paths) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&paths) {
            let p = d.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let p = root.join("System32").join("OpenSSH").join(exe);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// What one `sftp` run gave.
pub struct Run {
    pub stdout: String,
    pub stderr: String,
    pub ok: bool,
}

/// Runs `sftp` against `addr` with the commands in `batch` (one per line). The run is cut
/// after `limit`.
pub fn run(addr: &Addr, batch: &str, limit: Duration) -> Result<Run, SftpErr> {
    let prog = find_sftp().ok_or(SftpErr::NoSftp)?;
    let mut cmd = Command::new(prog);
    cmd.arg("-b").arg("-").arg("-o").arg("BatchMode=yes");
    cmd.arg("-o").arg(format!("ConnectTimeout={CONNECT_SECS}"));
    cmd.arg("-o").arg("ServerAliveInterval=5").arg("-o").arg("ServerAliveCountMax=3");
    if let Some(cfg) = std::env::var_os(CONFIG_ENV).filter(|c| !c.is_empty()) {
        cmd.arg("-F").arg(cfg);
    }
    if let Some(p) = addr.port {
        cmd.arg("-P").arg(p.to_string());
    }
    cmd.arg(addr.target());
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let mut child = cmd.spawn().map_err(|_| SftpErr::NoSftp)?;
    let mut stdin = child.stdin.take().ok_or(SftpErr::NoSftp)?;
    let text = batch.to_string();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(text.as_bytes());
    });
    let mut out = child.stdout.take().ok_or(SftpErr::NoSftp)?;
    let mut err = child.stderr.take().ok_or(SftpErr::NoSftp)?;
    let rd_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let rd_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.read_to_end(&mut b);
        b
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(_) => break None,
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            let _ = writer.join();
            let _ = rd_out.join();
            let _ = rd_err.join();
            return Err(SftpErr::Timeout);
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let _ = writer.join();
    let stdout = String::from_utf8_lossy(&rd_out.join().unwrap_or_default()).to_string();
    let stderr = String::from_utf8_lossy(&rd_err.join().unwrap_or_default()).to_string();
    let ok = status.is_some_and(|s| s.success());
    if !ok {
        let c = classify(&stderr);
        // An error of one command is not a failure to connect: the caller reads it
        if !matches!(c, SftpErr::Failed(_)) {
            return Err(c);
        }
    }
    Ok(Run { stdout, stderr, ok })
}

/// Like [`run`], but a run that did not end well is an error with what the server said.
fn run_ok(addr: &Addr, batch: &str, limit: Duration) -> Result<Run, SftpErr> {
    let r = run(addr, batch, limit)?;
    if r.ok {
        Ok(r)
    } else {
        Err(SftpErr::Failed(r.stderr.trim().to_string()))
    }
}

/// A name for `sftp` in double quotes. `glob` also escapes `* ? [ ]`, for the commands that
/// expand patterns (`ls`, `get`, `rm`, and the source of `put`).
fn quote(s: &str, glob: bool) -> String {
    let mut g = String::new();
    for c in s.chars() {
        if glob && matches!(c, '\\' | '*' | '?' | '[' | ']') {
            g.push('\\');
        }
        g.push(c);
    }
    let mut q = String::from("\"");
    for c in g.chars() {
        if matches!(c, '"' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    q
}

fn local_str(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

// ---- Listing, fetching, saving ----------------------------------------------

/// The folder as the server has it: the real path (a relative path is resolved against the
/// home folder) and the entries, folders first by name.
pub fn list(addr: &Addr) -> Result<(Addr, Vec<Item>), SftpErr> {
    let dir = if addr.path.is_empty() { ".".to_string() } else { addr.path.clone() };
    let batch = format!("cd {}\npwd\nls -l\n", quote(&dir, false));
    let r = run_ok(addr, &batch, SHORT)?;
    let real = r
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("Remote working directory: "))
        .map(|s| s.trim().to_string())
        .unwrap_or(dir);
    let mut items = parse_ls(&r.stdout);
    items.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok((addr.with_path(&real), items))
}

/// What was seen of a file on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub size: u64,
    pub date: String,
}

/// Size and date of one file, or none when there is no such file.
pub fn stat(file: &Addr) -> Result<Option<Seen>, SftpErr> {
    let batch = format!("-ls -l {}\n", quote(&file.path, true));
    let r = run(file, &batch, SHORT)?;
    let name = file.name();
    Ok(parse_ls(&r.stdout).into_iter().find(|i| i.name == name || file.path.ends_with(&i.name)).map(|i| Seen { size: i.size, date: i.date }))
}

/// The name of the lock file on the server, the same as the lock file beside a local file.
pub fn lock_name(file_name: &str) -> String {
    format!(".~lock.{file_name}#")
}

/// What a fetch brought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// How the server file looked when it was fetched
    pub seen: Seen,
    /// The text of the lock file that was on the server, when there was one
    pub lock: Option<String>,
}

/// Where the working copies of a server are kept: `<cache>/sftp/<server>/`.
pub fn cache_root() -> PathBuf {
    let base = if let Some(d) = std::env::var_os("OFFICEWORK_CACHE_DIR").filter(|d| !d.is_empty()) {
        PathBuf::from(d)
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Caches").join("aiseed-office")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Local")).join("aiseed-office").join("Cache")
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".cache"))
            .join("aiseed-office")
    };
    base.join("sftp")
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn safe_part(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') { c } else { '_' }).collect()
}

/// The folder of the working copies of one server. A file `.addr` in it names the server, so
/// that a working copy found in the recent files can be tied to its server again.
pub fn server_dir(addr: &Addr) -> PathBuf {
    cache_root().join(safe_part(&addr.server_id()))
}

/// The working copy of a file on the server. The folders of the server's path are kept, so a
/// `書式` folder beside the document is found beside the copy too. A path relative to the
/// home folder lives under `~`.
pub fn local_path(addr: &Addr) -> PathBuf {
    let mut p = server_dir(addr);
    if !addr.path.starts_with('/') {
        p.push("~");
    }
    for part in addr.path.split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..") {
        p.push(part);
    }
    p
}

/// Writes `.addr` into the server's cache folder (the user, host and port, not a secret).
pub fn remember_server(addr: &Addr) {
    let d = server_dir(addr);
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(d.join(".addr"), format!("{}\n", addr.with_path("").url()));
}

/// Whether `p` is a working copy of a file on a server (so it is no folder of the user's own).
pub fn is_cached(p: &Path) -> bool {
    p.starts_with(cache_root())
}

/// What to type after `ssh` in a terminal to reach the server once (`-p 2222 user@host`).
pub fn ssh_args(addr: &Addr) -> String {
    match addr.port {
        Some(p) => format!("-p {p} {}", addr.target()),
        None => addr.target(),
    }
}

/// The server and the path of a working copy, when `p` is one.
pub fn addr_of_local(p: &Path) -> Option<Addr> {
    let rel = p.strip_prefix(cache_root()).ok()?;
    let mut parts = rel.components();
    let server = parts.next()?.as_os_str().to_owned();
    let text = std::fs::read_to_string(cache_root().join(&server).join(".addr")).ok()?;
    let base = Addr::parse(text.trim()).ok()?;
    let mut rest: Vec<String> = parts.map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    let relative = rest.first().is_some_and(|s| s == "~");
    if relative {
        rest.remove(0);
    }
    let path = if relative { rest.join("/") } else { format!("/{}", rest.join("/")) };
    Some(base.with_path(&path))
}

/// Fetches a document into its working copy, and the folders `書式` and `テンプレート` beside
/// it. The lock file of the server is read too. The working copy is written under a
/// temporary name and then renamed, so a cut call leaves the old copy as it was.
pub fn fetch(file: &Addr) -> Result<(PathBuf, Fetched), SftpErr> {
    let local = local_path(file);
    let dir = local.parent().map(|d| d.to_path_buf()).ok_or_else(|| SftpErr::Failed("path".into()))?;
    std::fs::create_dir_all(&dir).map_err(|e| SftpErr::Failed(e.to_string()))?;
    remember_server(file);
    let name = file.name();
    let remote_dir = file.parent().map(|d| d.path).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.fetching"));
    let lock_tmp = dir.join(format!(".{name}.lock-seen"));
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&lock_tmp);
    let at = |n: &str| if remote_dir.is_empty() { n.to_string() } else if remote_dir.ends_with('/') { format!("{remote_dir}{n}") } else { format!("{remote_dir}/{n}") };
    let mut batch = format!("get -p {} {}\n", quote(&file.path, true), quote(&local_str(&tmp), true));
    batch.push_str(&format!("-ls -l {}\n", quote(&file.path, true)));
    for sub in ["書式", "テンプレート"] {
        let into = dir.join(sub);
        let _ = std::fs::remove_dir_all(&into);
        // The folder is fetched into its parent; a server without the folder is no error
        batch.push_str(&format!("-get -pR {} {}\n", quote(&at(sub), true), quote(&local_str(&dir), true)));
    }
    batch.push_str(&format!("-get {} {}\n", quote(&at(&lock_name(&name)), true), quote(&local_str(&lock_tmp), true)));
    let r = run(file, &batch, LONG)?;
    if !tmp.is_file() {
        let _ = std::fs::remove_file(&lock_tmp);
        // The first command failed: its reason is the last line of what the server said
        let why = r.stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        return Err(SftpErr::Failed(why));
    }
    std::fs::rename(&tmp, &local).map_err(|e| SftpErr::Failed(e.to_string()))?;
    let _ = std::fs::copy(&local, base_path(&local));
    let lock = std::fs::read_to_string(&lock_tmp).ok().map(|s| s.trim().to_string());
    let _ = std::fs::remove_file(&lock_tmp);
    let seen = parse_ls(&r.stdout)
        .into_iter()
        .find(|i| i.name == name || file.path.ends_with(&i.name))
        .map(|i| Seen { size: i.size, date: i.date })
        .or_else(|| std::fs::metadata(&local).ok().map(|m| Seen { size: m.len(), date: String::new() }))
        .ok_or_else(|| SftpErr::Failed("stat".into()))?;
    Ok((local, Fetched { seen, lock }))
}

/// The copy of a working copy as it was on the server (kept for the check before a save).
pub fn base_path(local: &Path) -> PathBuf {
    local.with_file_name(format!(".{}.base", local.file_name().unwrap_or_default().to_string_lossy()))
}

/// Writes the working copy back to the server. The file is sent under a temporary name and
/// renamed over the original, so a cut upload never leaves the original half written.
///
/// Before that, the file on the server is compared with how it looked at opening (`seen`,
/// and the bytes of the copy kept at opening, [`base_path`], when the file is small): when it changed,
/// nothing is written and [`SftpErr::Changed`] comes back.
pub fn upload(file: &Addr, local: &Path, seen: &Seen) -> Result<Seen, SftpErr> {
    let opened = base_path(local);
    match stat(file)? {
        Some(now) if now != *seen => return Err(SftpErr::Changed),
        None => return Err(SftpErr::Changed),
        _ => {}
    }
    // The date is only to the minute, so a small file is also read again and compared with the
    // copy that was opened
    if opened.is_file() && seen.size <= COMPARE_BYTES {
        let probe = local.with_file_name(format!(".{}.probe", file.name()));
        let _ = std::fs::remove_file(&probe);
        let got = run(file, &format!("-get {} {}\n", quote(&file.path, true), quote(&local_str(&probe), true)), LONG)?;
        let same = match (std::fs::read(&probe), std::fs::read(&opened)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        let _ = std::fs::remove_file(&probe);
        if !same {
            let _ = got;
            return Err(SftpErr::Changed);
        }
    }
    let name = file.name();
    let tmp_name = format!(".{name}.{}.uploading", std::process::id());
    let tmp = file.parent().map(|d| d.join(&tmp_name)).unwrap_or_else(|| file.with_path(&tmp_name));
    let batch = format!(
        "put {} {}\nrename {} {}\n",
        quote(&local_str(local), true),
        quote(&tmp.path, false),
        quote(&tmp.path, false),
        quote(&file.path, false)
    );
    if let Err(e) = run_ok(file, &batch, LONG) {
        // The upload under the temporary name may be left: remove it, whatever the reason
        let _ = run(file, &format!("-rm {}\n", quote(&tmp.path, true)), SHORT);
        return Err(e);
    }
    // What the server has now is the copy that was sent
    if seen.size <= COMPARE_BYTES {
        let _ = std::fs::copy(local, &opened);
    }
    stat(file)?.ok_or_else(|| SftpErr::Failed("stat".into()))
}

/// Puts the edit lock file on the server (the same text as the local lock file).
pub fn lock_put(file: &Addr, content: &str) -> Result<(), SftpErr> {
    let name = file.name();
    let lock = file.parent().map(|d| d.join(&lock_name(&name))).unwrap_or_else(|| file.with_path(&lock_name(&name)));
    let tmp = std::env::temp_dir().join(format!("aiseed-office-lock-{}-{}", std::process::id(), safe_part(&name)));
    std::fs::write(&tmp, content).map_err(|e| SftpErr::Failed(e.to_string()))?;
    let r = run_ok(file, &format!("put {} {}\n", quote(&local_str(&tmp), true), quote(&lock.path, false)), SHORT);
    let _ = std::fs::remove_file(&tmp);
    r.map(|_| ())
}

/// Removes the edit lock file from the server.
pub fn lock_remove(file: &Addr) -> Result<(), SftpErr> {
    let name = file.name();
    let lock = file.parent().map(|d| d.join(&lock_name(&name))).unwrap_or_else(|| file.with_path(&lock_name(&name)));
    run(file, &format!("-rm {}\n", quote(&lock.path, true)), SHORT).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_url_form_is_read() {
        let a = Addr::parse("sftp://hana@files.example.jp:2222/srv/docs").unwrap();
        assert_eq!(a.user.as_deref(), Some("hana"));
        assert_eq!(a.host, "files.example.jp");
        assert_eq!(a.port, Some(2222));
        assert_eq!(a.path, "/srv/docs");
        assert_eq!(a.url(), "sftp://hana@files.example.jp:2222/srv/docs");
        assert_eq!(a.target(), "hana@files.example.jp");
    }

    #[test]
    fn the_ssh_form_is_read() {
        let a = Addr::parse("hana@files.example.jp:work/報告").unwrap();
        assert_eq!((a.user.as_deref(), a.host.as_str(), a.port, a.path.as_str()), (Some("hana"), "files.example.jp", None, "work/報告"));
        assert_eq!(a.url(), "sftp://hana@files.example.jp/~/work/報告");
        assert_eq!(Addr::parse(&a.url()).unwrap(), a);
        let home = Addr::parse("files.example.jp:").unwrap();
        assert_eq!(home.path, "");
        let abs = Addr::parse("hana@[::1]:/tmp").unwrap();
        assert_eq!((abs.host.as_str(), abs.path.as_str()), ("::1", "/tmp"));
    }

    #[test]
    fn a_text_that_is_not_an_address_is_refused() {
        assert_eq!(Addr::parse("  "), Err(AddrErr::Empty));
        assert_eq!(Addr::parse("just-a-word"), Err(AddrErr::NoHost));
        assert_eq!(Addr::parse("sftp:///x"), Err(AddrErr::NoHost));
        assert_eq!(Addr::parse("sftp://h:99999/x"), Err(AddrErr::BadPort));
        assert_eq!(Addr::parse("/local/path"), Err(AddrErr::NoHost));
    }

    #[test]
    fn a_path_is_joined_and_cut() {
        let a = Addr::parse("sftp://h/srv/docs").unwrap();
        assert_eq!(a.join("a b.adoc").path, "/srv/docs/a b.adoc");
        assert_eq!(a.parent().unwrap().path, "/srv");
        assert_eq!(a.parent().unwrap().parent().unwrap().path, "/");
        assert!(a.parent().unwrap().parent().unwrap().parent().is_none());
        assert_eq!(a.name(), "docs");
        // spaces survive the round trip through the URL
        let b = a.join("a b.adoc");
        assert_eq!(Addr::parse(&b.url()).unwrap(), b);
    }

    #[test]
    fn ls_lines_are_read() {
        let out = "sftp> ls -l\n\
drwxr-xr-x    2 hana     hana         4096 Dec 20 12:34 書式\n\
-rw-r--r--    1 hana     hana          812 Dec 20 12:34 報告 書.adoc\n\
-rw-r--r--    1 hana     hana           10 Jan  3  2024 note.md\n\
lrwxrwxrwx    1 hana     hana            4 Dec 20 12:34 link -> note.md\n\
drwxr-xr-x    2 hana     hana         4096 Dec 20 12:34 .\n\
drwxr-xr-x    2 hana     hana         4096 Dec 20 12:34 ..\n";
        let v = parse_ls(out);
        let names: Vec<&str> = v.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["書式", "報告 書.adoc", "note.md", "link"]);
        assert!(v[0].is_dir && !v[1].is_dir);
        assert_eq!(v[1].size, 812);
        assert_eq!(v[1].date, "Dec 20 12:34");
        assert_eq!(v[2].date, "Jan 3 2024");
    }

    #[test]
    fn the_errors_are_told_apart() {
        assert!(matches!(classify("hana@h: Permission denied (publickey,password)."), SftpErr::Auth(_)));
        assert!(matches!(classify("Host key verification failed."), SftpErr::HostKey(_)));
        assert!(matches!(classify("ssh: connect to host h port 22: Connection refused"), SftpErr::Connect(_)));
        assert!(matches!(classify("remote readdir(\"/x\"): No such file or directory"), SftpErr::Failed(_)));
    }

    #[test]
    fn names_are_quoted_for_sftp() {
        assert_eq!(quote("a \"b\".adoc", false), "\"a \\\"b\\\".adoc\"");
        assert_eq!(quote("x[1].adoc", true), "\"x\\\\[1\\\\].adoc\"");
    }

    #[test]
    fn a_working_copy_is_tied_back_to_its_server() {
        let dir = std::env::temp_dir().join(format!("sftp-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // The cache folder is given by the environment; this test only checks the shape
        let a = Addr::parse("sftp://hana@h:2222/srv/docs/報告.adoc").unwrap();
        let p = local_path(&a);
        assert!(p.ends_with("hana@h_2222/srv/docs/報告.adoc") || p.to_string_lossy().contains("hana@h_2222"), "{p:?}");
        let r = Addr::parse("hana@h:docs/x.adoc").unwrap();
        assert!(local_path(&r).to_string_lossy().contains("/~/docs/x.adoc") || cfg!(windows));
    }
}
