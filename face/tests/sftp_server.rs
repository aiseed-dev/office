//! Runs `face::sftp` against a throw-away sshd of the current user (no root, 127.0.0.1 only,
//! a scratch host key and client key, a scratch known_hosts). The user's `~/.ssh` is not read or
//! written: the client config is given through `OFFICEWORK_SSH_CONFIG`.
//!
//! Ignored by default (it starts a server); run it with
//! `cargo test -p face --test sftp_server -- --ignored`.
//! It does nothing when sshd, sftp-server or ssh-keygen is missing.

use face::sftp::{self, Addr, SftpErr};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

fn sshd() -> Option<PathBuf> {
    ["/usr/sbin/sshd", "/usr/local/sbin/sshd"].iter().map(PathBuf::from).find(|p| p.is_file())
}

fn sftp_server() -> Option<PathBuf> {
    ["/usr/lib/openssh/sftp-server", "/usr/libexec/openssh/sftp-server", "/usr/lib/ssh/sftp-server"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn keygen(path: &Path) {
    let ok = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", ""])
        .arg("-f")
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

fn start(root: &Path) -> Option<Server> {
    let (sshd, sftpd) = (sshd()?, sftp_server()?);
    Command::new("ssh-keygen").arg("-V").output().ok()?;
    let port = free_port();
    keygen(&root.join("hostkey"));
    keygen(&root.join("clientkey"));
    std::fs::copy(root.join("clientkey.pub"), root.join("authorized_keys")).unwrap();
    let hostpub = std::fs::read_to_string(root.join("hostkey.pub")).unwrap();
    let hp: Vec<&str> = hostpub.split_whitespace().take(2).collect();
    std::fs::write(root.join("known_hosts"), format!("[127.0.0.1]:{port} {} {}\n", hp[0], hp[1])).unwrap();
    std::fs::write(
        root.join("sshd_config"),
        format!(
            "ListenAddress 127.0.0.1\nHostKey {r}/hostkey\nAuthorizedKeysFile {r}/authorized_keys\nSubsystem sftp {s}\n\
UsePAM no\nStrictModes no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPidFile {r}/sshd.pid\n",
            r = root.display(),
            s = sftpd.display()
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("client_config"),
        format!(
            "Host *\n  IdentityFile {r}/clientkey\n  IdentitiesOnly yes\n  UserKnownHostsFile {r}/known_hosts\n  GlobalKnownHostsFile /dev/null\n",
            r = root.display()
        ),
    )
    .unwrap();
    let child = Command::new(sshd)
        .arg("-D")
        .arg("-f")
        .arg(root.join("sshd_config"))
        .arg("-p")
        .arg(port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let s = Server { child, port };
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some(s);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    None
}

#[test]
#[ignore = "starts a scratch sshd"]
fn the_folder_is_listed_fetched_saved_and_locked() {
    let root = std::env::temp_dir().join(format!("sftp-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let Some(server) = start(&root) else {
        eprintln!("no sshd here: skipped");
        std::fs::remove_dir_all(&root).ok();
        return;
    };
    let docs = root.join("srv/docs");
    std::fs::create_dir_all(docs.join("書式")).unwrap();
    std::fs::write(docs.join("書式/a.txt"), "format").unwrap();
    std::fs::write(docs.join("報告 1.adoc"), "= 報告\n\n一行目\n").unwrap();
    std::fs::write(docs.join("note.md"), "# n\n").unwrap();
    std::env::set_var(sftp::CONFIG_ENV, root.join("client_config"));
    std::env::set_var("OFFICEWORK_CACHE_DIR", root.join("cache"));
    let me = std::env::var("USER").unwrap_or_else(|_| "dev".into());
    let dir = Addr::parse(&format!("sftp://{me}@127.0.0.1:{}{}", server.port, docs.display())).unwrap();

    // list
    let (real, items) = sftp::list(&dir).unwrap();
    assert_eq!(real.path, docs.display().to_string());
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["書式", "note.md", "報告 1.adoc"]);
    assert!(items[0].is_dir);

    // a folder that is not there
    let e = sftp::list(&dir.join("nothing")).unwrap_err();
    assert!(matches!(e, SftpErr::Failed(_)), "{e:?}");

    // fetch: the document and the 書式 folder
    let file = dir.join("報告 1.adoc");
    let (local, got) = sftp::fetch(&file).unwrap();
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "= 報告\n\n一行目\n");
    assert!(local.parent().unwrap().join("書式/a.txt").is_file());
    assert_eq!(got.lock, None);
    assert_eq!(face::sftp::addr_of_local(&local).unwrap(), file);

    // lock: put, seen by the next fetch, removed
    sftp::lock_put(&file, "ann@pc,;").unwrap();
    assert_eq!(std::fs::read_to_string(docs.join(".~lock.報告 1.adoc#")).unwrap(), "ann@pc,;");
    let (_, again) = sftp::fetch(&file).unwrap();
    assert_eq!(again.lock.as_deref(), Some("ann@pc,;"));
    sftp::lock_remove(&file).unwrap();
    assert!(!docs.join(".~lock.報告 1.adoc#").exists());

    // save: upload under a temporary name and rename over the original
    std::fs::write(&local, "= 報告\n\n一行目\n\n二行目\n").unwrap();
    let now = sftp::upload(&file, &local, &got.seen).unwrap();
    assert_eq!(std::fs::read_to_string(docs.join("報告 1.adoc")).unwrap(), "= 報告\n\n一行目\n\n二行目\n");
    assert!(std::fs::read_dir(&docs).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".uploading")));

    // conflict: somebody else changes the file (same size, same minute) after it was opened
    std::fs::write(docs.join("報告 1.adoc"), "= 報告\n\n別の人\n\n二行目\n").unwrap();
    std::fs::write(&local, "= 報告\n\n一行目\n\n三行目\n").unwrap();
    let e = sftp::upload(&file, &local, &now).unwrap_err();
    assert_eq!(e, SftpErr::Changed);
    assert!(std::fs::read_to_string(docs.join("報告 1.adoc")).unwrap().contains("別の人"));

    // the server goes away: a reason, not a hang
    drop(server);
    let e = sftp::list(&dir).unwrap_err();
    assert!(matches!(e, SftpErr::Connect(_)), "{e:?}");
    std::fs::remove_dir_all(&root).ok();
}
