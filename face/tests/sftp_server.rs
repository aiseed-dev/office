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
fn files_and_folders_go_down_and_up_and_a_change_behind_is_refused() {
    let root = std::env::temp_dir().join(format!("sftp-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let Some(server) = start(&root) else {
        eprintln!("no sshd here: skipped");
        std::fs::remove_dir_all(&root).ok();
        return;
    };
    let docs = root.join("srv/docs");
    std::fs::create_dir_all(docs.join("書式/deep")).unwrap();
    std::fs::write(docs.join("書式/a.txt"), "format").unwrap();
    std::fs::write(docs.join("書式/deep/b.txt"), "deep").unwrap();
    std::fs::write(docs.join("書式/.hidden"), "x").unwrap();
    std::fs::write(docs.join("報告 1.adoc"), "= 報告\n\n一行目\n").unwrap();
    std::fs::write(docs.join("note.md"), "# n\n").unwrap();
    std::env::set_var(sftp::CONFIG_ENV, root.join("client_config"));
    std::env::set_var(sftp::ORIGINS_ENV, root.join("origins.tsv"));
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

    // download one file (File > Download from Server)
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let file = dir.join("報告 1.adoc");
    let local = work.join("報告 1.adoc");
    let got = sftp::download(&file, &local).unwrap();
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "= 報告\n\n一行目\n");
    assert_eq!(sftp::came_from(&local).unwrap(), file);
    assert!(std::fs::read_dir(&work).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".downloading")));
    // nothing of this is written into the user's folder
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 1);

    // an edit and an upload: the server file changes by the edited lines only
    std::fs::write(&local, "= 報告\n\n一行目\n\n二行目\n").unwrap();
    let plan = sftp::plan_upload(&local, &file).unwrap();
    let t = sftp::upload_plan(&plan);
    assert_eq!((t.done, t.failed.len()), (1, 0), "{t:?}");
    assert_eq!(std::fs::read_to_string(docs.join("報告 1.adoc")).unwrap(), "= 報告\n\n一行目\n\n二行目\n");
    assert!(std::fs::read_dir(&docs).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".uploading")));
    let now = sftp::origin_of(&local).unwrap();
    assert_ne!(now, got);

    // conflict: somebody else changes the file (same size, same minute) after the download
    std::fs::write(docs.join("報告 1.adoc"), "= 報告\n\n別の人\n\n二行目\n").unwrap();
    std::fs::write(&local, "= 報告\n\n一行目\n\n三行目\n").unwrap();
    let e = sftp::upload(&file, &local, Some(&now)).unwrap_err();
    assert_eq!(e, SftpErr::Changed);
    assert!(std::fs::read_to_string(docs.join("報告 1.adoc")).unwrap().contains("別の人"));
    // ... and by the plan too, with the file named in the failures
    let t = sftp::upload_plan(&sftp::plan_upload(&local, &file).unwrap());
    assert_eq!((t.done, t.failed.len()), (0, 1));
    assert_eq!(t.failed[0].1, SftpErr::Changed);

    // a new local file goes to an asked folder; a name that is there is not replaced
    let fresh = work.join("neu.adoc");
    std::fs::write(&fresh, "= neu\n").unwrap();
    let to = dir.join("neu.adoc");
    assert_eq!(sftp::came_from(&fresh), None);
    let t = sftp::upload_plan(&sftp::plan_upload(&fresh, &to).unwrap());
    assert_eq!(t.done, 1);
    assert_eq!(std::fs::read_to_string(docs.join("neu.adoc")).unwrap(), "= neu\n");
    std::fs::write(&fresh, "= other\n").unwrap();
    std::fs::remove_file(root.join("origins.tsv")).unwrap();
    let e = sftp::upload(&to, &fresh, None).unwrap_err();
    assert_eq!(e, SftpErr::Exists);
    assert_eq!(std::fs::read_to_string(docs.join("neu.adoc")).unwrap(), "= neu\n");

    // Get: a folder is downloaded with everything below it (no dot names), a file with it
    let panel = root.join("panel");
    std::fs::create_dir_all(&panel).unwrap();
    let plan = sftp::plan_download(&[(dir.join("書式"), true), (dir.join("note.md"), false)]).unwrap();
    let rels: Vec<String> = plan.iter().map(|e| e.rel.to_string_lossy().to_string()).collect();
    assert_eq!(rels, ["書式", "書式/deep", "書式/deep/b.txt", "書式/a.txt", "note.md"]);
    assert!(sftp::existing(&plan, &panel).is_empty());
    let t = sftp::download_plan(&plan, &panel);
    assert_eq!((t.done, t.failed.len()), (3, 0), "{t:?}");
    assert_eq!(std::fs::read_to_string(panel.join("書式/deep/b.txt")).unwrap(), "deep");
    assert!(!panel.join("書式/.hidden").exists());
    assert_eq!(sftp::existing(&plan, &panel), ["書式/deep/b.txt", "書式/a.txt", "note.md"]);
    // the folder knows where it came from
    assert_eq!(sftp::came_from(&panel.join("書式")).unwrap(), dir.join("書式"));

    // upload of the folder: the files that were downloaded are compared, a new file is sent,
    // a changed one on the server is refused
    std::fs::write(panel.join("書式/a.txt"), "format 2").unwrap();
    std::fs::write(panel.join("書式/deep/new.txt"), "new").unwrap();
    std::fs::write(docs.join("書式/deep/b.txt"), "DEEP").unwrap();
    let to = sftp::came_from(&panel.join("書式")).unwrap();
    let t = sftp::upload_plan(&sftp::plan_upload(&panel.join("書式"), &to).unwrap());
    assert_eq!(t.done, 2, "{t:?}");
    assert_eq!(t.failed.len(), 1);
    assert_eq!(t.failed[0].0, "b.txt");
    assert_eq!(std::fs::read_to_string(docs.join("書式/a.txt")).unwrap(), "format 2");
    assert_eq!(std::fs::read_to_string(docs.join("書式/deep/new.txt")).unwrap(), "new");
    assert_eq!(std::fs::read_to_string(docs.join("書式/deep/b.txt")).unwrap(), "DEEP");

    // names with the signs of patterns, quotes and backslashes, on both sides and in the folders
    let odd = ["a[1]*?.adoc", "b \"c\" 'd'.adoc", "e\\f\\*g.adoc", "-h.adoc", "#i%20.adoc"];
    let (there, here) = (docs.join("x[1]\\*"), root.join("y[2]\\?* \"z\""));
    std::fs::create_dir_all(&there).unwrap();
    for n in odd {
        std::fs::write(there.join(n), n).unwrap();
    }
    let far = dir.join("x[1]\\*");
    let seen: std::collections::BTreeSet<String> = sftp::list(&far).unwrap().1.into_iter().map(|i| i.name).collect();
    assert_eq!(seen, odd.iter().map(|n| n.to_string()).collect());
    for n in odd {
        let (at, to) = (here.join(n), far.join(n));
        sftp::download(&to, &at).unwrap_or_else(|e| panic!("{n}: {e:?}"));
        assert_eq!(std::fs::read_to_string(&at).unwrap(), n);
        std::fs::write(&at, "new").unwrap();
        let t = sftp::upload_plan(&sftp::plan_upload(&at, &to).unwrap());
        assert_eq!((t.done, t.failed.len()), (1, 0), "{n}: {t:?}");
        assert_eq!(std::fs::read_to_string(there.join(n)).unwrap(), "new");
    }
    assert_eq!((std::fs::read_dir(&here).unwrap().count(), std::fs::read_dir(&there).unwrap().count()), (odd.len(), odd.len()));
    // a new folder of such a name
    let t = sftp::upload_plan(&sftp::plan_upload(&here, &dir.join("k[3]\\*")).unwrap());
    assert_eq!((t.done, t.failed.len()), (odd.len(), 0), "{t:?}");
    assert_eq!(std::fs::read_dir(docs.join("k[3]\\*")).unwrap().count(), odd.len());

    // the server goes away: a reason, not a hang
    drop(server);
    let e = sftp::list(&dir).unwrap_err();
    assert!(matches!(e, SftpErr::Connect(_)), "{e:?}");
    std::fs::remove_dir_all(&root).ok();
}
