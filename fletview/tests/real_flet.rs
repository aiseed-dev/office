//! **Against the real Flet.** A Flet program (Python) is started with
//! `FLET_VIEW_PATH` pointing at a script that, instead of a Flutter window,
//! writes the page URL to a file and waits. This crate then connects as the
//! client: it registers, receives the control tree, clicks the button and
//! sees the text change. This is where a new Flet version shows what it
//! changed in the protocol.
//!
//! Needs a Python with `flet` (the one named by `FLET_PYTHON`, else
//! `python3`). Without one the test says so and passes; it is not a failure
//! of this crate. Unix only (the stand-in client is a shell script).

#![cfg(unix)]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fletview::client::page_props;
use fletview::{Client, Incoming, Tree, Value};

const APP: &str = r#"
import flet as ft

def main(page: ft.Page):
    page.title = "fletview test"
    t = ft.Text("押す前")
    def click(e):
        t.value = "押した"
        page.update()
    page.add(ft.Column([t, ft.Button("押す", on_click=click), ft.TextField(label="名前")]))

ft.run(main)
"#;

fn python_with_flet() -> Option<String> {
    let py = std::env::var("FLET_PYTHON").unwrap_or_else(|_| "python3".to_string());
    let ok = Command::new(&py)
        .args(["-c", "import flet"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    ok.then_some(py)
}

/// Runs the Python program `app` with a stand-in client, connects to it as the
/// client and calls `check` with the connection and the tree of its page.
/// Without a Python that has flet it says so and returns.
fn with_real_flet(app: &str, check: impl FnOnce(&mut Client, &mut Tree) + std::panic::UnwindSafe) {
    let Some(py) = python_with_flet() else {
        eprintln!("flet の入った Python が無いので、この検査は飛ばした(FLET_PYTHON で指定できます)");
        return;
    };
    let dir: PathBuf = std::env::temp_dir().join(format!("fletview-test-{}-{}", std::process::id(), app.len()));
    let view = dir.join("view");
    fs::create_dir_all(&view).unwrap();
    fs::write(dir.join("app.py"), app).unwrap();
    let url_file = dir.join("url");
    fs::write(
        view.join("flet"),
        format!(
            "#!/bin/sh\necho \"$1\" > \"{}\"\necho $$ > \"$2\"\necho $$ > \"{}\"\nexec sleep 120\n",
            url_file.display(),
            dir.join("view.pid").display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(view.join("flet"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut proc = Command::new(&py)
        .arg(dir.join("app.py"))
        .current_dir(&dir)
        .env("FLET_VIEW_PATH", &view)
        .stdout(fs::File::create(dir.join("out.txt")).unwrap())
        .stderr(fs::File::create(dir.join("err.txt")).unwrap())
        .spawn()
        .expect("Python が起動できない");
    let result = std::panic::catch_unwind(move || {
        let start = Instant::now();
        let url = loop {
            if let Ok(u) = fs::read_to_string(&url_file) {
                let u = u.trim().to_string();
                if !u.is_empty() {
                    break u;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(20), "Flet が画面側を起動しませんでした");
            std::thread::sleep(Duration::from_millis(100));
        };
        let mut c = Client::connect(&url).expect("つなげない");
        let r = c.register(page_props(800.0, 600.0, "linux", "light")).expect("登録できない");
        let mut tree = Tree::new();
        tree.set_root(&r.page_patch).expect("Page が読めない");
        check(&mut c, &mut tree);
    });
    let _ = proc.kill();
    let _ = proc.wait();
    for f in fs::read_dir(&dir).into_iter().flatten().flatten() {
        if f.path().extension().is_some_and(|e| e == "pid") {
            if let Ok(pid) = fs::read_to_string(f.path()) {
                let _ = Command::new("kill").arg(pid.trim()).status();
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

const CANVAS_APP: &str = r##"
import flet as ft
import flet.canvas as cv

def main(page: ft.Page):
    page.add(ft.Stack([
        ft.Container(width=100, height=50, bgcolor="white"),
        cv.Canvas(shapes=[
            cv.Rect(1, 2, 3, 4, border_radius=2, paint=ft.Paint(color="#ff000080")),
            cv.Line(0, 0, 5, 5, paint=ft.Paint(color="red", stroke_width=2, stroke_dash_pattern=[2, 3])),
            cv.Path([cv.Path.MoveTo(1, 1), cv.Path.LineTo(2, 2), cv.Path.CubicTo(1, 2, 3, 4, 5, 6), cv.Path.Close()],
                    paint=ft.Paint(color="blue")),
            cv.Text(3, 4, "hi", style=ft.TextStyle(size=12, font_family="ow-abc", weight=ft.FontWeight.BOLD)),
            cv.Image(src=b"\x89PNG", x=1, y=2, width=3, height=4),
            cv.Circle(5, 5, 3, paint=ft.Paint(color="green")),
        ], width=100, height=50),
        ft.Container(left=3, top=4, width=10, height=10, bgcolor="red"),
        ft.GestureDetector(content=ft.Container(width=5, height=5), on_tap_down=lambda e: None, left=1, top=1),
    ], width=100, height=50))

ft.run(main)
"##;

/// The wire shapes the window's Stack and Canvas read: the shapes are child
/// controls of the property `shapes`, a Paint and the elements of a Path are
/// plain maps, and a picture is bytes.
#[test]
fn a_real_stack_and_canvas_have_the_shapes_the_window_reads() {
    with_real_flet(CANVAS_APP, |c, tree| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while tree.find_type("Canvas").is_none() {
            assert!(Instant::now() < deadline, "待ちきれませんでした");
            let incoming = c.next().expect("受け取れない");
            if let Incoming::Patch(_) = &incoming {
                fletview::client::apply(tree, &incoming).expect("差分が当てられない");
            }
        }
        let canvas = tree.find_type("Canvas").unwrap().id;
        let kinds: Vec<String> = tree.children(canvas, "shapes").iter().map(|i| tree.get(*i).unwrap().ctype.clone()).collect();
        assert_eq!(kinds, ["Rect", "Line", "Path", "Text", "Image", "Circle"]);
        let shapes = tree.children(canvas, "shapes");
        let rect = tree.get(shapes[0]).unwrap();
        assert_eq!(rect.get_f64("width"), Some(3.0));
        assert_eq!(rect.get("paint").and_then(|p| p.get("color")).and_then(|v| v.as_value()).and_then(Value::as_str), Some("#ff000080"));
        let line = tree.get(shapes[1]).unwrap();
        assert_eq!(line.get_f64("x2"), Some(5.0));
        assert!(line.get("paint").and_then(|p| p.get("stroke_dash_pattern")).is_some());
        let path = tree.get(shapes[2]).unwrap();
        match path.get("elements") {
            Some(fletview::Prop::List(l)) => {
                let kinds: Vec<&str> = l.iter().filter_map(|e| e.get("_type").and_then(|v| v.as_value()).and_then(Value::as_str)).collect();
                assert_eq!(kinds, ["MoveTo", "LineTo", "CubicTo", "Close"]);
            }
            other => panic!("elements: {other:?}"),
        }
        let text = tree.get(shapes[3]).unwrap();
        assert_eq!(text.get_str("value"), Some("hi"));
        assert_eq!(text.get("style").and_then(|s| s.get("font_family")).and_then(|v| v.as_value()).and_then(Value::as_str), Some("ow-abc"));
        assert!(matches!(tree.get(shapes[4]).unwrap().get_value("src"), Some(Value::Bin(b)) if b.starts_with(b"\x89PNG")));
        assert_eq!(tree.get(shapes[5]).unwrap().get_f64("radius"), Some(3.0));
        // The positioned children carry their own left and top
        let stack = tree.find_type("Stack").unwrap();
        let kids = tree.children(stack.id, "controls");
        assert_eq!(kids.len(), 4);
        assert_eq!(tree.get(kids[2]).unwrap().get_f64("left"), Some(3.0));
        assert_eq!(tree.get(kids[3]).unwrap().ctype, "GestureDetector");
        assert!(tree.get(kids[3]).unwrap().has_event("tap_down"));
    });
}

#[test]
fn a_real_flet_program_registers_patches_and_answers_a_click() {
    let Some(py) = python_with_flet() else {
        eprintln!("flet の入った Python が無いので、この検査は飛ばした(FLET_PYTHON で指定できます)");
        return;
    };
    let dir: PathBuf = std::env::temp_dir().join(format!("fletview-test-{}", std::process::id()));
    let view = dir.join("view");
    fs::create_dir_all(&view).unwrap();
    fs::write(dir.join("app.py"), APP).unwrap();
    let url_file = dir.join("url");
    // The stand-in client: tell us the URL, write the pid Flet waits for, stay alive
    fs::write(
        view.join("flet"),
        format!(
            "#!/bin/sh\necho \"$1\" > \"{}\"\necho $$ > \"$2\"\necho $$ > \"{}\"\nexec sleep 120\n",
            url_file.display(),
            dir.join("view.pid").display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(view.join("flet"), fs::Permissions::from_mode(0o755)).unwrap();

    let mut app = Command::new(&py)
        .arg(dir.join("app.py"))
        .current_dir(&dir)
        .env("FLET_VIEW_PATH", &view)
        .stdout(fs::File::create(dir.join("out.txt")).unwrap())
        .stderr(fs::File::create(dir.join("err.txt")).unwrap())
        .spawn()
        .expect("Python が起動できない");

    let result = std::panic::catch_unwind(|| {
        let start = Instant::now();
        let url = loop {
            if let Ok(u) = fs::read_to_string(&url_file) {
                let u = u.trim().to_string();
                if !u.is_empty() {
                    break u;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(20), "Flet が画面側を起動しませんでした");
            std::thread::sleep(Duration::from_millis(100));
        };
        let mut c = Client::connect(&url).expect("つなげない");
        let r = c.register(page_props(800.0, 600.0, "linux", "light")).expect("登録できない");
        assert!(r.session_id.is_some());
        let mut tree = Tree::new();
        let root = tree.set_root(&r.page_patch).expect("Page が読めない");
        assert_eq!(tree.get(root).unwrap().ctype, "Page");
        let sender = c.sender();

        let mut clicked = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < deadline, "待ちきれませんでした");
            let incoming = c.next().expect("受け取れない");
            match &incoming {
                Incoming::Patch(_) => {
                    fletview::client::apply(&mut tree, &incoming).expect("差分が当てられない");
                    if !clicked {
                        if let Some(b) = tree.find_type("Button") {
                            assert!(b.has_event("click"));
                            sender.send_event(b.id, "click", Value::Nil).unwrap();
                            clicked = true;
                        }
                    } else if tree.find_type("Text").is_some_and(|t| t.get_str("value") == Some("押した")) {
                        break;
                    }
                }
                Incoming::Crashed(m) => panic!("Python が落ちました: {m}"),
                _ => {}
            }
        }
        assert_eq!(tree.get(root).unwrap().get_str("title"), Some("fletview test"));
        assert!(tree.find_type("TextField").is_some());
    });

    let _ = app.kill();
    let _ = app.wait();
    // the stand-in client sleeps; stop it too
    for f in fs::read_dir(&dir).into_iter().flatten().flatten() {
        if f.path().extension().is_some_and(|e| e == "pid") {
            if let Ok(pid) = fs::read_to_string(f.path()) {
                let _ = Command::new("kill").arg(pid.trim()).status();
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
