//! **Download from and upload to a server over SFTP** (File > Download from Server, File > Upload to Server).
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

/// For tests only: the file that keeps the origins of downloaded files, in place of the one in
/// the settings folder.
pub const ORIGINS_ENV: &str = "OFFICEWORK_SFTP_ORIGINS";

/// The seconds `ConnectTimeout` waits for the server.
const CONNECT_SECS: u64 = 10;
/// The longest a listing or a check may take in all.
pub const SHORT: Duration = Duration::from_secs(45);
/// The longest a transfer of documents may take in all.
pub const LONG: Duration = Duration::from_secs(300);
/// A file up to this size is read again, when an upload checks that the server file is unchanged.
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
    /// A character or a beginning that no server, user or file name of an address has
    BadName,
}

impl Addr {
    /// Reads either form. The ssh form needs a `:` (`host:` alone is the home folder); a
    /// plain word is not an address.
    pub fn parse(text: &str) -> Result<Addr, AddrErr> {
        let a = Addr::parts(text)?;
        let user = a.user.as_deref().unwrap_or("u");
        if !plain_name(&a.host, &['\\']) || !plain_name(user, &[]) || a.path.chars().any(char::is_control) {
            return Err(AddrErr::BadName);
        }
        Ok(a)
    }

    fn parts(text: &str) -> Result<Addr, AddrErr> {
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

/// Whether `s` can be the name of a server or a user on the command line of `sftp` and `ssh`:
/// it does not begin like an option, and has no blank and no sign that a shell reads.
fn plain_name(s: &str, also: &[char]) -> bool {
    const SIGNS: &str = "'`\"$;&<>|(){}";
    !s.is_empty() && !s.starts_with('-') && !s.chars().any(|c| c.is_control() || c.is_whitespace() || SIGNS.contains(c) || also.contains(&c))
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
        if let (b'%', Some(&[h, l])) = (b[i], b.get(i + 1..i + 3)) {
            if let (Some(h), Some(l)) = ((h as char).to_digit(16), (l as char).to_digit(16)) {
                out.push((h * 16 + l) as u8);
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
    /// The file on the server changed after it was downloaded (or is gone)
    Changed,
    /// A file of that name is on the server, and this file was not downloaded from there
    Exists,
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
    if batch.contains(UNSENDABLE) {
        return Err(SftpErr::Failed("a name with a line break cannot be used".into()));
    }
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
    cmd.arg("--").arg(addr.target());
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
            // The threads are not waited for: the `ssh` that `sftp` started may live on for a
            // while with the other end of the pipes in its hands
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

/// Stands in a batch where a name has a line break: a batch has one command per line, so
/// [`run`] refuses the whole of it.
const UNSENDABLE: char = '\0';

/// A name for `sftp` in double quotes. In them `* ? [ ]` are plain letters for every command
/// (tried with OpenSSH 10.0 for `ls`, `cd`, `get`, `put`, `rename`, `mkdir` and `rm`): with a
/// backslash of their own the file is not found.
fn quote(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '\\') {
            q.push('\\');
        }
        q.push(if matches!(c, '\n' | '\r') { UNSENDABLE } else { c });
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
    let batch = format!("cd {}\npwd\nls -l\n", quote(&dir));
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
    let batch = format!("-ls -l {}\n", quote(&file.path));
    let r = run(file, &batch, SHORT)?;
    let name = file.name();
    Ok(parse_ls(&r.stdout).into_iter().find(|i| i.name == name || file.path.ends_with(&i.name)).map(|i| Seen { size: i.size, date: i.date }))
}

// ---- Downloaded files and what they were --------------------------------------

/// A 64-bit FNV-1a hash of some bytes (to tell whether a file is the one that was downloaded;
/// it is no protection against anybody who changes a file on purpose).
pub fn hash_bytes(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn hash_file(p: &Path) -> Result<u64, SftpErr> {
    std::fs::read(p).map(|b| hash_bytes(&b)).map_err(|e| SftpErr::Failed(e.to_string()))
}

/// Where a file came from and how it looked on the server at that time (kept, per local path,
/// in a small file of the app, so that the upload can go back there and can tell whether the
/// file on the server changed in the meantime).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The file on the server (`sftp://…`)
    pub url: String,
    pub seen: Seen,
    /// The hash of the content that was downloaded (or uploaded last)
    pub hash: u64,
}

impl Origin {
    /// The file on the server.
    pub fn addr(&self) -> Option<Addr> {
        Addr::parse(&self.url).ok()
    }
}

/// How many local files the origin file remembers (the oldest are dropped).
const KEEP_ORIGINS: usize = 500;

/// The file that keeps the origins: in the app's data folder (never in the user's folder, so
/// that a folder under git stays clean).
pub fn origins_path() -> PathBuf {
    if let Some(f) = std::env::var_os(ORIGINS_ENV).filter(|f| !f.is_empty()) {
        return PathBuf::from(f);
    }
    lang::config_dir().join("sftp-origins.tsv")
}

fn clean_path(p: &Path) -> Option<String> {
    let s = p.to_string_lossy().to_string();
    (!s.contains(['\t', '\n', '\r'])).then_some(s)
}

fn read_origins(file: &Path) -> Vec<(String, Origin)> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() != 5 {
                return None;
            }
            Some((
                f[0].to_string(),
                Origin { url: f[1].to_string(), seen: Seen { size: f[2].parse().ok()?, date: f[3].to_string() }, hash: u64::from_str_radix(f[4], 16).ok()? },
            ))
        })
        .collect()
}

/// What is known of a local file that was downloaded.
pub fn origin_of(local: &Path) -> Option<Origin> {
    origin_in(&origins_path(), local)
}

/// Remembers where a local file came from.
pub fn set_origin(local: &Path, o: &Origin) {
    set_origin_in(&origins_path(), local, o)
}

/// [`origin_of`] with the origin file given.
pub fn origin_in(file: &Path, local: &Path) -> Option<Origin> {
    let key = clean_path(local)?;
    read_origins(file).into_iter().rev().find(|(k, _)| *k == key).map(|(_, o)| o)
}

/// [`set_origin`] with the origin file given.
pub fn set_origin_in(file: &Path, local: &Path, o: &Origin) {
    let Some(key) = clean_path(local) else { return };
    if o.url.contains(['\t', '\n', '\r']) || o.seen.date.contains(['\t', '\n', '\r']) {
        return;
    }
    let mut all = read_origins(file);
    all.retain(|(k, _)| *k != key);
    all.push((key, o.clone()));
    let skip = all.len().saturating_sub(KEEP_ORIGINS);
    let mut text = String::new();
    for (k, o) in all.into_iter().skip(skip) {
        text.push_str(&format!("{k}\t{}\t{}\t{}\t{:x}\n", o.url, o.seen.size, o.seen.date, o.hash));
    }
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = crate::settings::write_whole(file, &text);
}

// ---- Folders and many files (the folder panel) --------------------------------

/// One thing to download: a file or a folder of the server, and where it goes below the folder
/// that the folder panel shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub remote: Addr,
    /// The path below the local folder
    pub rel: PathBuf,
    pub is_dir: bool,
    /// How the file looked in the listing
    pub seen: Seen,
}

/// The most entries one transfer may hold (a larger tree is a mistake, not a project).
pub const MAX_ENTRIES: usize = 2000;

/// What a transfer did: the number of files that were sent or fetched, and those that were not,
/// with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Transfer {
    pub done: usize,
    pub failed: Vec<(String, SftpErr)>,
}

/// The tree of the chosen files and folders of the server: the folders are read one by one
/// (names that begin with `.` are left out, as the lock files of other programs are).
pub fn plan_download(sources: &[(Addr, bool)]) -> Result<Vec<Entry>, SftpErr> {
    let mut out: Vec<Entry> = Vec::new();
    for (addr, is_dir) in sources {
        let name = local_name(addr);
        if *is_dir {
            walk_remote(addr, PathBuf::from(&name), &mut out)?;
        } else {
            let seen = stat(addr)?.ok_or_else(|| SftpErr::Failed(format!("{name}: No such file")))?;
            out.push(Entry { remote: addr.clone(), rel: PathBuf::from(&name), is_dir: false, seen });
        }
        if out.len() > MAX_ENTRIES {
            return Err(SftpErr::Failed(format!("more than {MAX_ENTRIES} files")));
        }
    }
    Ok(out)
}

fn walk_remote(dir: &Addr, rel: PathBuf, out: &mut Vec<Entry>) -> Result<(), SftpErr> {
    out.push(Entry { remote: dir.clone(), rel: rel.clone(), is_dir: true, seen: Seen { size: 0, date: String::new() } });
    let (real, items) = list(dir)?;
    for i in items.into_iter().filter(|i| !i.name.starts_with('.')) {
        let at = real.join(&i.name);
        let r = rel.join(local_name(&at));
        if i.is_dir {
            walk_remote(&at, r, out)?;
        } else {
            out.push(Entry { remote: at, rel: r, is_dir: false, seen: Seen { size: i.size, date: i.date } });
        }
        if out.len() > MAX_ENTRIES {
            return Err(SftpErr::Failed(format!("more than {MAX_ENTRIES} files")));
        }
    }
    Ok(())
}

/// The files of the plan that already exist below `into` (their paths below it, in order).
pub fn existing(plan: &[Entry], into: &Path) -> Vec<String> {
    plan.iter().filter(|e| !e.is_dir && into.join(&e.rel).exists()).map(|e| e.rel.to_string_lossy().to_string()).collect()
}

/// Downloads the plan into `into`. A file that fails does not stop the others. The origin of
/// each file is kept, and that of each folder too (so that the folder can be sent back).
pub fn download_plan(plan: &[Entry], into: &Path) -> Transfer {
    let mut t = Transfer::default();
    for e in plan {
        let at = into.join(&e.rel);
        if e.is_dir {
            match std::fs::create_dir_all(&at) {
                Ok(()) => set_origin(&at, &Origin { url: e.remote.url(), seen: e.seen.clone(), hash: 0 }),
                Err(err) => t.failed.push((e.rel.to_string_lossy().to_string(), SftpErr::Failed(err.to_string()))),
            }
            continue;
        }
        match download(&e.remote, &at) {
            Ok(_) => t.done += 1,
            Err(err) => t.failed.push((e.rel.to_string_lossy().to_string(), err)),
        }
    }
    t
}

/// One thing to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpEntry {
    pub local: PathBuf,
    pub remote: Addr,
    pub is_dir: bool,
}

/// What is sent for a local file or folder: the file itself, or the files below the folder
/// (names that begin with `.` are left out, so `.git` and the temporary files stay at home).
/// `to` is the place of the item itself on the server.
pub fn plan_upload(local: &Path, to: &Addr) -> Result<Vec<UpEntry>, SftpErr> {
    let mut out = Vec::new();
    if local.is_dir() {
        walk_local(local, to, &mut out)?;
    } else {
        out.push(UpEntry { local: local.to_path_buf(), remote: to.clone(), is_dir: false });
    }
    Ok(out)
}

fn walk_local(dir: &Path, to: &Addr, out: &mut Vec<UpEntry>) -> Result<(), SftpErr> {
    out.push(UpEntry { local: dir.to_path_buf(), remote: to.clone(), is_dir: true });
    let mut names: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map_err(|e| SftpErr::Failed(e.to_string()))?
        .filter_map(|e| e.ok())
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .filter(|(n, _)| !n.starts_with('.'))
        .collect();
    names.sort();
    for (n, p) in names {
        let at = to.join(&n);
        if p.is_dir() {
            walk_local(&p, &at, out)?;
        } else if p.is_file() {
            out.push(UpEntry { local: p, remote: at, is_dir: false });
        }
        if out.len() > MAX_ENTRIES {
            return Err(SftpErr::Failed(format!("more than {MAX_ENTRIES} files")));
        }
    }
    Ok(())
}

/// Where a local file or folder goes back to: the place it was downloaded from.
pub fn came_from(local: &Path) -> Option<Addr> {
    origin_of(local).and_then(|o| o.addr())
}

/// Sends the plan. The folders are made on the server first (one that is there is no error).
/// A file that was downloaded from the place it goes to is compared with its origin; any other
/// file never replaces a file of the server. A file that is refused or fails does not stop the
/// others.
pub fn upload_plan(plan: &[UpEntry]) -> Transfer {
    let mut t = Transfer::default();
    for e in plan {
        if e.is_dir {
            let _ = run(&e.remote, &format!("-mkdir {}\n", quote(&e.remote.path)), SHORT);
            continue;
        }
        let origin = origin_of(&e.local).filter(|o| o.url == e.remote.url());
        match upload(&e.remote, &e.local, origin.as_ref()) {
            Ok(_) => t.done += 1,
            Err(err) => t.failed.push((e.local.file_name().unwrap_or_default().to_string_lossy().to_string(), err)),
        }
    }
    t
}

/// What to type after `ssh` in a terminal to reach the server once (`-p 2222 user@host`).
pub fn ssh_args(addr: &Addr) -> String {
    match addr.port {
        Some(p) => format!("-p {p} {}", addr.target()),
        None => addr.target(),
    }
}

/// The name a downloaded file or folder gets on this computer: its name on the server, but
/// never a path, and never the folder itself or the one above it.
pub fn local_name(file: &Addr) -> String {
    let bad = |c: char| c.is_control() || matches!(c, '/' | '\\') || cfg!(windows) && matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|');
    let n: String = file.name().chars().map(|c| if bad(c) { '_' } else { c }).collect();
    if matches!(n.as_str(), "" | "." | "..") { "_".to_string() } else { n }
}

/// Downloads one file to `dest` (a name that is already free or that the caller has asked
/// about). The file is written under a temporary name and then renamed, so a cut call leaves
/// the old `dest` as it was. The origin of the file is remembered.
pub fn download(file: &Addr, dest: &Path) -> Result<Origin, SftpErr> {
    let dir = dest.parent().map(|d| d.to_path_buf()).ok_or_else(|| SftpErr::Failed("path".into()))?;
    std::fs::create_dir_all(&dir).map_err(|e| SftpErr::Failed(e.to_string()))?;
    let tmp = dir.join(format!(".{}.{}.downloading", local_name(file), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let batch = format!("get {} {}\n-ls -l {}\n", quote(&file.path), quote(&local_str(&tmp)), quote(&file.path));
    let r = run(file, &batch, LONG)?;
    if !tmp.is_file() {
        // The first command failed: its reason is the last line of what the server said
        let why = r.stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        return Err(SftpErr::Failed(why));
    }
    let name = file.name();
    let seen = parse_ls(&r.stdout)
        .into_iter()
        .find(|i| i.name == name || file.path.ends_with(&i.name))
        .map(|i| Seen { size: i.size, date: i.date });
    let hash = hash_file(&tmp);
    let size = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    let (seen, hash) = match (seen, hash) {
        (Some(s), Ok(h)) => (s, h),
        (_, Err(e)) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        (None, Ok(h)) => (Seen { size, date: String::new() }, h),
    };
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        SftpErr::Failed(e.to_string())
    })?;
    let o = Origin { url: file.url(), seen, hash };
    set_origin(dest, &o);
    Ok(o)
}

/// Sends the local file to the server. It is sent under a temporary name and renamed over the
/// original, so a cut upload never leaves the original half written.
///
/// With the `origin` of a downloaded file, the file on the server is compared with how it
/// looked at the download (size, date and, for a file of up to 8 MiB, the content read again):
/// when it changed or is gone, nothing is written and [`SftpErr::Changed`] comes back. Without
/// an origin a file of that name on the server is never replaced ([`SftpErr::Exists`]).
/// The origin of the file is remembered after a good upload.
pub fn upload(file: &Addr, local: &Path, origin: Option<&Origin>) -> Result<Origin, SftpErr> {
    let now = stat(file)?;
    match (origin, &now) {
        (Some(o), Some(n)) if *n == o.seen => {}
        (Some(_), _) => return Err(SftpErr::Changed),
        (None, Some(_)) => return Err(SftpErr::Exists),
        (None, None) => {}
    }
    // The date is only to the minute, so a small file is also read again and compared with
    // the content that was downloaded
    if let Some(o) = origin.filter(|o| o.seen.size <= COMPARE_BYTES) {
        let probe = pyrun::private_tmp().join(format!("probe-{:x}", hash_bytes(file.url().as_bytes())));
        let _ = std::fs::remove_file(&probe);
        let got = run(file, &format!("-get {} {}\n", quote(&file.path), quote(&local_str(&probe))), LONG);
        let same = got.is_ok() && std::fs::read(&probe).map(|b| hash_bytes(&b) == o.hash).unwrap_or(false);
        let _ = std::fs::remove_file(&probe);
        got?;
        if !same {
            return Err(SftpErr::Changed);
        }
    }
    let hash = hash_file(local)?;
    let name = file.name();
    let tmp_name = format!(".{name}.{}.uploading", std::process::id());
    let tmp = file.parent().map(|d| d.join(&tmp_name)).unwrap_or_else(|| file.with_path(&tmp_name));
    let batch = format!(
        "put {} {}\nrename {} {}\n",
        quote(&local_str(local)),
        quote(&tmp.path),
        quote(&tmp.path),
        quote(&file.path)
    );
    if let Err(e) = run_ok(file, &batch, LONG) {
        // The upload under the temporary name may be left: remove it, whatever the reason
        let _ = run(file, &format!("-rm {}\n", quote(&tmp.path)), SHORT);
        return Err(e);
    }
    let seen = stat(file)?.ok_or_else(|| SftpErr::Failed("stat".into()))?;
    let o = Origin { url: file.url(), seen, hash };
    set_origin(local, &o);
    Ok(o)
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
        // Names that `sftp`, `ssh` or a shell would read as something else
        for t in ["sftp://-oX=y/x", "-oX=y:x", "sftp://-l@h/x", "sftp://a b/x", "h;x:y", "$(x)@h:y", "sftp://h/a%0Ab", "h:a\nb"] {
            assert_eq!(Addr::parse(t), Err(AddrErr::BadName), "{t}");
        }
        assert_eq!(Addr::parse("dom\\hana@my_host-1:x").unwrap().target(), "dom\\hana@my_host-1");
    }

    #[test]
    fn a_percent_sign_that_is_no_code_stays() {
        for (t, want) in [("%あ", "%あ"), ("%+1", "%+1"), ("100%", "100%"), ("%4", "%4"), ("a%20b%E3%81%82", "a bあ")] {
            assert_eq!(percent_decode(t), want);
        }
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
        assert_eq!(quote("a \"b\".adoc"), "\"a \\\"b\\\".adoc\"");
        assert_eq!(quote("x[1].adoc"), "\"x[1].adoc\"");
        // A batch has one command per line: a name with a line break is refused before a start
        let a = Addr::parse("sftp://h.invalid/x").unwrap();
        assert!(matches!(run(&a, &format!("ls {}\n", quote("a\nb")), SHORT), Err(SftpErr::Failed(_))));
    }

    #[test]
    fn the_origin_of_a_download_is_kept_apart_from_the_folder() {
        let dir = std::env::temp_dir().join(format!("sftp-origin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("data/origins.tsv");
        let a = Path::new("/home/hana/work/報告 1.adoc");
        let b = Path::new("/home/hana/work/note.md");
        let o = Origin { url: "sftp://hana@h:2222/srv/docs/報告 1.adoc".replace(' ', "%20"), seen: Seen { size: 812, date: "Dec 20 12:34".into() }, hash: 0xdead_beef };
        assert_eq!(origin_in(&file, a), None);
        set_origin_in(&file, a, &o);
        set_origin_in(&file, b, &Origin { hash: 1, ..o.clone() });
        assert_eq!(origin_in(&file, a), Some(o.clone()));
        assert_eq!(origin_in(&file, b).unwrap().hash, 1);
        // the same file again replaces its line
        set_origin_in(&file, a, &Origin { hash: 2, ..o.clone() });
        assert_eq!(origin_in(&file, a).unwrap().hash, 2);
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 2);
        assert_eq!(o.addr().unwrap().path, "/srv/docs/報告 1.adoc");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_hash_tells_a_changed_file() {
        assert_eq!(hash_bytes(b"abc"), hash_bytes(b"abc"));
        assert_ne!(hash_bytes(b"abc"), hash_bytes(b"abd"));
        assert_ne!(hash_bytes(b""), hash_bytes(b"\0"));
    }

    #[test]
    fn a_server_name_is_never_a_path() {
        let a = Addr::parse("sftp://h/srv/docs/報告 1.adoc").unwrap();
        assert_eq!(local_name(&a), "報告 1.adoc");
        let weird = Addr { user: None, host: "h".into(), port: None, path: "/srv/a\\b.adoc".into() };
        assert!(!local_name(&weird).contains('\\'));
        for p in ["/srv/..", "/srv/.", "/", "", ".."] {
            assert_eq!(local_name(&a.with_path(p)), "_", "{p}");
        }
    }

    #[test]
    fn an_upload_plan_walks_the_folder_and_leaves_dot_names() {
        let dir = std::env::temp_dir().join(format!("sftp-plan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs/sub")).unwrap();
        std::fs::create_dir_all(dir.join("docs/.git")).unwrap();
        std::fs::write(dir.join("docs/a.adoc"), "a").unwrap();
        std::fs::write(dir.join("docs/sub/b.md"), "b").unwrap();
        std::fs::write(dir.join("docs/.a.adoc.1.uploading"), "x").unwrap();
        std::fs::write(dir.join("docs/.git/config"), "x").unwrap();
        let to = Addr::parse("sftp://h/srv/docs").unwrap();
        let plan = plan_upload(&dir.join("docs"), &to).unwrap();
        let shown: Vec<(String, bool)> = plan.iter().map(|e| (e.remote.path.clone(), e.is_dir)).collect();
        assert_eq!(
            shown,
            [("/srv/docs".to_string(), true), ("/srv/docs/a.adoc".into(), false), ("/srv/docs/sub".into(), true), ("/srv/docs/sub/b.md".into(), false)]
        );
        let one = plan_upload(&dir.join("docs/a.adoc"), &to.join("a.adoc")).unwrap();
        assert_eq!(one.len(), 1);
        assert!(!one[0].is_dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_files_that_would_be_replaced_are_named() {
        let dir = std::env::temp_dir().join(format!("sftp-exist-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/a.adoc"), "a").unwrap();
        let seen = Seen { size: 1, date: String::new() };
        let e = |rel: &str, is_dir: bool| Entry { remote: Addr::parse("sftp://h/x").unwrap(), rel: PathBuf::from(rel), is_dir, seen: seen.clone() };
        let plan = vec![e("docs", true), e("docs/a.adoc", false), e("docs/new.adoc", false)];
        assert_eq!(existing(&plan, &dir), ["docs/a.adoc"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
