//! The destination "Claude Code": the unmodified `claude` runs as a child
//! process (docs/sekkei/agent.ja.adoc; 2026-09-04).
//!
//! It uses the flat-rate plan (Pro / Max) within the terms. aiseed-office does not
//! modify `claude`, the login is done by Claude Code itself, and nothing here
//! touches credentials.
//!
//! Claude Code gets only the tools it needs, and nothing else (docs/sekkei/
//! anzen.ja.adoc, decision 4). What it writes is code from elsewhere (it may
//! have read a received workbook that carries instructions for an AI), so it
//! follows the rules of the built-in agent. The document panel lets it touch
//! one work file in a folder of its own. The sheet panel lets it write a
//! script and run only a launcher that starts that script inside the sandbox,
//! on the socket of that conversation. Where no sandbox exists it runs nothing
//! and only writes a macro for the macros dialog.
//!
//! One conversation is one process. A JSON line written to the standard input
//! is one round trip, and [`Parser`] reads the JSON lines of the standard
//! output as [`Cc`]. There is no gpui here: the screen calls
//! [`ClaudeCode::try_recv`] at intervals (the same way as the 30ms of the rpc).
//!
//! The shape of the lines was checked with the real program (claude 2.1.259,
//! logged in with Max) on 2026-09-04: `system/init` (model), `assistant`
//! (content holds `tool_use{id,name,input}` or `text`), `user` (content holds
//! `tool_result{tool_use_id,content,is_error}`), `result` (subtype,
//! session_id, total_cost_usd), `rate_limit_event`, `system/api_retry`.

use crate::Event;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

/// How to start the child
#[derive(Debug, Clone)]
pub struct Launch {
    /// The `claude` executable (either a name on PATH or a path)
    pub claude: String,
    /// `sonnet` / `opus` / `haiku` / `fable` (the aliases of Claude Code)
    pub model: String,
    /// What Claude Code may use
    pub give: Give,
    /// The system text
    pub system: String,
    /// The working directory: a folder of this conversation only, so that no
    /// hooks or CLAUDE.md of a project are read and `--restricted` confines the
    /// file tools to it
    pub cwd: PathBuf,
    pub max_turns: u32,
    /// The continuation of an earlier conversation (`session_id` of `result`)
    pub resume: Option<String>,
}

/// What Claude Code may use. Only the tools that are needed are offered with
/// `--tools`, and each one is allowed only for the exact thing named here
/// (`--allowedTools`, one rule per argument).
#[derive(Debug, Clone, PartialEq)]
pub enum Give {
    /// No tool at all (a question and an answer; or a macro to write)
    None,
    /// A document: read and change this one work file
    File(PathBuf),
    /// A sheet: write the script `script` and run the launcher `run` (which
    /// starts the script inside the sandbox) through Bash. `gate` is the
    /// command of a hook that allows a Bash call only when its command is
    /// exactly `run`: read-only shell commands such as `echo` run without any
    /// rule, so a rule alone would let them through, also chained after `run`
    Script { run: PathBuf, script: PathBuf, gate: String },
}

impl Give {
    /// The value of `--tools`
    fn tools(&self) -> &'static str {
        match self {
            Give::None => "",
            Give::File(_) => "Read,Edit,Write",
            Give::Script { .. } => "Bash,Read,Edit,Write",
        }
    }

    /// The rules of `--allowedTools`. A rule for one exact file is
    /// `Read(//abs/path)`: `/` and then the absolute path, which starts with
    /// `/` itself. An `Edit` rule covers the Write tool too.
    fn rules(&self) -> Vec<String> {
        let file = |p: &std::path::Path| {
            (format!("Read(/{})", p.to_string_lossy()), format!("Edit(/{})", p.to_string_lossy()))
        };
        match self {
            Give::None => Vec::new(),
            Give::File(p) => {
                let (r, e) = file(p);
                vec![r, e]
            }
            Give::Script { run, script, .. } => {
                let (r, e) = file(script);
                vec![format!("Bash({})", run.to_string_lossy()), r, e]
            }
        }
    }

    /// The value of `--settings` (inline JSON): the hook that gates Bash
    fn settings(&self) -> Option<String> {
        match self {
            Give::Script { gate, .. } => Some(
                serde_json::json!({"hooks": {"PreToolUse": [
                    {"matcher": "Bash", "hooks": [{"type": "command", "command": gate}]}
                ]}})
                .to_string(),
            ),
            _ => None,
        }
    }
}

impl Launch {
    /// The arguments for `claude`. **`--bare` is not used** (it does not read
    /// OAuth, so the flat rate would not apply; the official docs say so).
    /// `--restricted` ignores the user's settings files (their allow rules and
    /// hooks) and confines the file tools to the working directory;
    /// `--strict-mcp-config` keeps the user's MCP servers out; with
    /// `dontAsk` everything without a rule is denied without a prompt.
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = vec![
            "-p".into(),
            "--output-format".into(),
            "stream-json".into(),
            "--input-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--model".into(),
            self.model.clone(),
            "--restricted".into(),
            "--tools".into(),
            self.give.tools().into(),
            "--strict-mcp-config".into(),
            "--permission-mode".into(),
            "dontAsk".into(),
            "--system-prompt".into(),
            self.system.clone(),
            "--max-turns".into(),
            self.max_turns.to_string(),
        ];
        let rules = self.give.rules();
        if !rules.is_empty() {
            a.push("--allowedTools".into());
            a.extend(rules);
        }
        if let Some(s) = self.give.settings() {
            a.push("--settings".into());
            a.push(s);
        }
        if let Some(id) = &self.resume {
            a.push("--resume".into());
            a.push(id.clone());
        }
        a
    }
}

/// 子プロセスから来た1つ
#[derive(Debug, Clone, PartialEq)]
pub enum Cc {
    /// 始まった(model は Claude Code が解いた正式な名前)
    Init { model: String },
    /// 会話の記録の1行(パネルの表示と `.agent.txt` の材料)
    Event(Event),
    /// 1往復が終わった。`ok` でなければ `text` はしくじりの文
    Done { session_id: Option<String>, ok: bool, text: String },
    /// 繋ぎ直し中(`system/api_retry`)
    Retry(String),
    /// プロセスが終わった(終了コード)
    Exit(Option<i32>),
}

/// JSON の行を [`Cc`] に読む。`tool_use` の id と名前を控え、`tool_result` に
/// 名前を添える(パネルの1行は名前で出す)
#[derive(Default)]
pub struct Parser {
    names: HashMap<String, String>,
}

impl Parser {
    /// 1行を読む。知らない行は空(黙って落とすのではなく、`Cc` にならない
    /// 行 — `rate_limit_event` など — を数えたい所は呼ぶ側で行を見る)
    pub fn line(&mut self, line: &str) -> Vec<Cc> {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { return Vec::new() };
        let t = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let sub = v.get("subtype").and_then(|x| x.as_str()).unwrap_or("");
        match (t, sub) {
            ("system", "init") => {
                let model = v.get("model").and_then(|x| x.as_str()).unwrap_or("").to_string();
                vec![Cc::Init { model }]
            }
            ("system", "api_retry") => {
                let n = v.get("attempt").and_then(|x| x.as_u64()).unwrap_or(0);
                let why = v.get("error").and_then(|x| x.as_str()).unwrap_or("");
                vec![Cc::Retry(format!("{why} ({n})"))]
            }
            ("assistant", _) | ("user", _) => {
                // サブエージェントの行は出さない(v1 では作らないので来ないはず)
                if v.get("parent_tool_use_id").is_some_and(|p| !p.is_null()) {
                    return Vec::new();
                }
                let mut out = Vec::new();
                let blocks = v.get("message").and_then(|m| m.get("content"));
                let Some(blocks) = blocks.and_then(|c| c.as_array()) else { return out };
                for b in blocks {
                    match b.get("type").and_then(|x| x.as_str()) {
                        Some("text") if t == "assistant" => {
                            let s = b.get("text").and_then(|x| x.as_str()).unwrap_or("");
                            if !s.trim().is_empty() {
                                out.push(Cc::Event(Event::Assistant(s.to_string())));
                            }
                        }
                        Some("tool_use") => {
                            let id = b.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                            let name = short_name(b.get("name").and_then(|x| x.as_str()).unwrap_or(""));
                            let arguments = b.get("input").map(|i| i.to_string()).unwrap_or_default();
                            self.names.insert(id, name.clone());
                            out.push(Cc::Event(Event::ToolCall { name, arguments }));
                        }
                        Some("tool_result") => {
                            let id = b.get("tool_use_id").and_then(|x| x.as_str()).unwrap_or("");
                            let name = self.names.get(id).cloned().unwrap_or_default();
                            let ok = !b.get("is_error").and_then(|x| x.as_bool()).unwrap_or(false);
                            let content = content_text(b.get("content"));
                            out.push(Cc::Event(Event::ToolResult { name, content, ok }));
                        }
                        _ => {}
                    }
                }
                out
            }
            ("result", _) => {
                let ok = sub == "success";
                let text = v.get("result").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let text = if ok || !text.is_empty() {
                    text
                } else {
                    v.get("errors")
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| format!("Claude Code が止まりました({sub})"))
                };
                let session_id = v.get("session_id").and_then(|x| x.as_str()).map(|s| s.to_string());
                vec![Cc::Done { session_id, ok, text }]
            }
            _ => Vec::new(),
        }
    }
}

/// `mcp__officework__read_range` → `read_range`(MCP の道具は名前だけに。
/// Claude Code 自身の道具(Edit など)はそのまま)
fn short_name(name: &str) -> String {
    match name.strip_prefix("mcp__") {
        Some(rest) => rest.split_once("__").map(|(_, n)| n).unwrap_or(rest).to_string(),
        None => name.to_string(),
    }
}

/// `tool_result` の content は字か、`{type:text,text}` の並び
fn content_text(c: Option<&serde_json::Value>) -> String {
    match c {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Array(a)) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(|x| x.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

fn json_str(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

/// The Python that the table panel has Claude Code run: one that has officework
/// installed. It looks in the `.venv` of the open book's folder (only when the
/// user trusted that folder), then the `.venv` in the settings folder, then the
/// Python the user chose. The `.venv` of the current directory is not looked at
/// (docs/sekkei/anzen.ja.adoc, decision 2).
pub fn python_for(near: Option<&std::path::Path>) -> PathBuf {
    let bin = if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = near.filter(|d| pyrun::trust::is_trusted(d)) {
        dirs.push(d.join(".venv"));
    }
    dirs.push(pyrun::venv_dir());
    for d in dirs {
        let p = d.join(bin);
        if p.is_file() {
            return p;
        }
    }
    pyrun::find_python()
}

/// Builds the launch of the panel destination "Claude Code". `cwd` is the
/// folder of this conversation ([`conversation_dir`]); the caller removes it
/// when the conversation ends ([`ClaudeCode::remove_at_end`]). It is never a
/// folder of the settings (the signing key lies there) or of a project (its
/// hooks and CLAUDE.md would be read).
pub fn launch_for(
    model: &str,
    system: &str,
    resume: Option<String>,
    give: Give,
    cwd: PathBuf,
) -> Result<Launch, String> {
    Ok(Launch {
        claude: "claude".into(),
        model: if model.trim().is_empty() { "sonnet".into() } else { model.to_string() },
        give,
        system: system.to_string(),
        cwd,
        max_turns: 30,
        resume,
    })
}

/// A new private folder for one conversation (mode 0700 on unix). The sandbox
/// never sees it, except what [`sheet_script`] puts into `w/`.
pub fn conversation_dir() -> Result<PathBuf, String> {
    let dir = pyrun::cage_work_dir("cc");
    make_private_dir(&dir)?;
    Ok(dir)
}

fn make_private_dir(dir: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    let r = {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
    };
    #[cfg(not(unix))]
    let r = std::fs::create_dir_all(dir);
    r.map_err(|e| format!("{}: {e}", dir.display()))
}

/// The gate: the hook of Claude Code that allows a Bash call only when its
/// command is exactly the launcher. A failure in reading the input is a denial.
fn gate_script(run: &std::path::Path) -> String {
    const GATE: &str = r#"import json, sys
RUN = __RUN__


def answer(decision, why):
    print(json.dumps({"hookSpecificOutput": {"hookEventName": "PreToolUse",
                                              "permissionDecision": decision,
                                              "permissionDecisionReason": why}}))


try:
    data = json.load(sys.stdin)
    ok = data.get("tool_name") == "Bash" and data["tool_input"]["command"].strip() == RUN
except Exception:
    ok = False
if ok:
    answer("allow", "the launcher of this conversation")
else:
    answer("deny", "only the launcher may be run, with nothing added")
"#;
    let run = serde_json::Value::String(run.to_string_lossy().to_string());
    GATE.replace("__RUN__", &run.to_string())
}

/// Lays out the sheet route in the conversation folder `conv` and returns the
/// `Give::Script` for it; None unless a working bubblewrap sandbox exists
/// (where there is none, Claude Code runs nothing: it only writes a macro).
///
/// ```text
/// <conv>/        the working directory of claude (the sandbox never sees it)
/// <conv>/w/      the work folder of the sandbox, writable inside; the script
///                Claude Code writes is <conv>/w/run.py
/// <conv>/run     the launcher (/bin/sh, mode 0700): starts the sandbox with
///                Python and run.py, and nothing else
/// <conv>/gate.py the hook that allows only the launcher as a Bash command
/// ```
///
/// `w/` is a folder of its own because code inside the sandbox can write it,
/// and must not be able to replace the launcher or the gate. `sock` is the
/// folder and the path of the socket of this conversation (made by the
/// caller with `ops::MacroSock`); `binder` is shown read-only. `ops` is not
/// needed here, so the socket comes as plain paths.
pub fn sheet_script(
    conv: &std::path::Path,
    py: &std::path::Path,
    binder: Option<&std::path::Path>,
    sock: Option<(&std::path::Path, &std::path::Path)>,
) -> Option<Give> {
    if pyrun::cage_kind() != pyrun::Cage::Bwrap || !pyrun::cage_works() {
        return None;
    }
    let w = conv.join("w");
    make_private_dir(&w).ok()?;
    let script = w.join("run.py");
    let rw: Vec<PathBuf> = sock.iter().map(|(d, _)| d.to_path_buf()).collect();
    let mut cmd = pyrun::binder_command_caged(py, &w, binder, false, &rw)?;
    if let Some((_, path)) = sock {
        cmd.env("OFFICEWORK_SOCK", path);
    }
    cmd.arg(&script);
    let run = conv.join("run");
    let gate_py = conv.join("gate.py");
    std::fs::write(&gate_py, gate_script(&run)).ok()?;
    std::fs::write(&run, format!("#!/bin/sh\n{}\n", pyrun::command_as_sh(&cmd))).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).ok()?;
    }
    let gate = format!(
        "{} -I {}",
        pyrun::sh_quote(pyrun::find_python().as_os_str()),
        pyrun::sh_quote(gate_py.as_os_str())
    );
    Some(Give::Script { run, script, gate })
}

/// Whether this `claude` knows `--restricted` (it asks `claude --help` once per
/// program name). An old one must not be started: without the option the user's
/// own allow rules and hooks would apply and the file tools would not be
/// confined.
pub fn supports_restricted(claude: &str) -> bool {
    static CACHE: std::sync::Mutex<Option<HashMap<String, bool>>> = std::sync::Mutex::new(None);
    if let Some(v) = CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(claude).copied())) {
        return v;
    }
    let v = Command::new(claude)
        .arg("--help")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("--restricted"));
    if let Ok(mut g) = CACHE.lock() {
        g.get_or_insert_with(HashMap::new).insert(claude.to_string(), v);
    }
    v
}

/// The running child process
pub struct ClaudeCode {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    parser: Parser,
    /// The id of the conversation found in `result` (used to continue it)
    pub session_id: Option<String>,
    /// The number of lines read (to tell when nothing came back)
    pub lines: usize,
    /// Values that live as long as the conversation (the macro socket)
    kept: Vec<Box<dyn std::any::Any + Send>>,
    /// Folders removed when this value is dropped
    folders: Vec<PathBuf>,
}

impl ClaudeCode {
    /// Starts the child. The standard output is read line by line in a thread of
    /// its own (waiting for it does not stop the screen). An old `claude` that
    /// does not know `--restricted` is not started.
    pub fn spawn(l: &Launch) -> Result<Self, String> {
        Self::spawn_checked(l, supports_restricted(&l.claude))
    }

    /// [`Self::spawn`] with the answer of [`supports_restricted`] given (tests)
    fn spawn_checked(l: &Launch, restricted_ok: bool) -> Result<Self, String> {
        if !restricted_ok {
            return Err(format!(
                "この Claude Code ({}) は古く、このアプリでは使えません。Claude Code を更新してください",
                l.claude
            ));
        }
        let mut child = Command::new(&l.claude)
            .args(l.args())
            .current_dir(&l.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{} を起動できません: {e}", l.claude))?;
        let stdin = child.stdin.take().ok_or("標準入力が取れません")?;
        let stdout = child.stdout.take().ok_or("標準出力が取れません")?;
        let (tx, rx) = channel::<String>();
        std::thread::spawn(move || {
            let r = BufReader::new(stdout);
            for line in r.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(ClaudeCode {
            child,
            stdin,
            rx,
            parser: Parser::default(),
            session_id: l.resume.clone(),
            lines: 0,
            kept: Vec::new(),
            folders: Vec::new(),
        })
    }

    /// Keeps `x` alive until this conversation is dropped (the macro socket)
    pub fn keep(&mut self, x: impl std::any::Any + Send + 'static) {
        self.kept.push(Box::new(x));
    }

    /// Removes the folder `dir` when this value is dropped
    pub fn remove_at_end(&mut self, dir: PathBuf) {
        self.folders.push(dir);
    }

    /// 頼みを1つ送る(1往復の始まり)
    pub fn send(&mut self, user: &str) -> Result<(), String> {
        let line = format!(
            "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":{}}}}}\n",
            json_str(user)
        );
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("Claude Code に書けません: {e}"))
    }

    /// 溜まっている物を全部読む(待たない)。プロセスが終わっていれば最後に Exit
    pub fn try_recv(&mut self) -> Vec<Cc> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(line) => {
                    self.lines += 1;
                    for c in self.parser.line(&line) {
                        if let Cc::Done { session_id: Some(id), .. } = &c {
                            self.session_id = Some(id.clone());
                        }
                        out.push(c);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if let Ok(Some(st)) = self.child.try_wait() {
                        out.push(Cc::Exit(st.code()));
                    }
                    break;
                }
            }
        }
        out
    }

    /// 1つ来るまで待つ(試験と画面の無い口)。`d` で諦めて空
    pub fn recv_timeout(&mut self, d: Duration) -> Vec<Cc> {
        match self.rx.recv_timeout(d) {
            Ok(line) => {
                self.lines += 1;
                let mut out = Vec::new();
                for c in self.parser.line(&line) {
                    if let Cc::Done { session_id: Some(id), .. } = &c {
                        self.session_id = Some(id.clone());
                    }
                    out.push(c);
                }
                out.extend(self.try_recv());
                out
            }
            Err(_) => self.try_recv(),
        }
    }

    /// いまの往復をやめさせる(SIGINT。途中までの記録は残る)
    pub fn interrupt(&mut self) {
        #[cfg(unix)]
        {
            let _ = Command::new("kill").args(["-INT", &self.child.id().to_string()]).status();
        }
        #[cfg(not(unix))]
        {
            let _ = self.child.kill();
        }
    }

    /// 会話を終える(「新しい会話」)。プロセスを止める
    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ClaudeCode {
    /// Kills the child and waits for it (so that it no longer writes), then
    /// drops the kept values and removes the folders
    fn drop(&mut self) {
        let _ = self.child.kill();
        let end = std::time::Instant::now() + Duration::from_secs(2);
        while self.child.try_wait().ok().flatten().is_none() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.kept.clear();
        for d in &self.folders {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// `claude` が動くか(PATH にあって `--version` が返る)
pub fn available(claude: &str) -> bool {
    Command::new(claude)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// ログイン済みか(`claude auth status` は 0 なら済み、1 なら未)。
/// **ログインの画面はここでは作らない**(規約: 資格の収集も仲介もしない)
pub fn logged_in(claude: &str) -> bool {
    Command::new(claude)
        .args(["auth", "status"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 実物(claude 2.1.259)が返した行(長い欄は刈った)
    const INIT: &str = r#"{"type":"system","subtype":"init","model":"claude-sonnet-5","mcp_servers":[{"name":"officework","status":"connected"}],"tools":["mcp__officework__book_info"],"session_id":"fc04"}"#;
    const CALL: &str = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"toolu_01","name":"mcp__officework__book_info","input":{}}]},"parent_tool_use_id":null,"session_id":"fc04"}"#;
    const RESULT_ERR: &str = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"Error executing tool book_info: calc に繋がりません","is_error":true,"tool_use_id":"toolu_01"}]},"parent_tool_use_id":null,"session_id":"fc04"}"#;
    const TEXT: &str = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"officeworkにつながらず、ブック情報を取得できませんでした。"}]},"parent_tool_use_id":null,"session_id":"fc04"}"#;
    const DONE: &str = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"result":"officeworkにつながらず、ブック情報を取得できませんでした。","session_id":"fc0415fb-8273-4ff9-95dc-38c43e1449d0","total_cost_usd":0.0283978}"#;

    #[test]
    fn the_recorded_lines_become_events_in_order() {
        let mut p = Parser::default();
        assert_eq!(
            p.line(INIT),
            vec![Cc::Init { model: "claude-sonnet-5".into() }]
        );
        assert_eq!(p.line(r#"{"type":"rate_limit_event","rate_limit_info":{}}"#), vec![]);
        assert_eq!(
            p.line(CALL),
            vec![Cc::Event(Event::ToolCall { name: "book_info".into(), arguments: "{}".into() })]
        );
        assert_eq!(
            p.line(RESULT_ERR),
            vec![Cc::Event(Event::ToolResult {
                name: "book_info".into(),
                content: "Error executing tool book_info: calc に繋がりません".into(),
                ok: false
            })]
        );
        assert_eq!(
            p.line(TEXT),
            vec![Cc::Event(Event::Assistant("officeworkにつながらず、ブック情報を取得できませんでした。".into()))]
        );
        assert_eq!(
            p.line(DONE),
            vec![Cc::Done {
                session_id: Some("fc0415fb-8273-4ff9-95dc-38c43e1449d0".into()),
                ok: true,
                text: "officeworkにつながらず、ブック情報を取得できませんでした。".into()
            }]
        );
        // 壊れた行は空(落ちない)
        assert_eq!(p.line("not json"), vec![]);
    }

    fn arg_after(a: &[String], k: &str) -> Option<String> {
        a.iter().position(|x| x == k).and_then(|i| a.get(i + 1).cloned())
    }

    fn launch(give: Give) -> Launch {
        Launch {
            claude: "claude".into(),
            model: "sonnet".into(),
            give,
            system: "helper".into(),
            cwd: PathBuf::from("/tmp"),
            max_turns: 30,
            resume: Some("abc".into()),
        }
    }

    /// The rules name exactly one file (or one launcher); no tool at all is
    /// offered for `Give::None`; the hook is in `--settings` only for a script
    #[test]
    fn each_give_names_its_tools_and_exact_rules() {
        let none = launch(Give::None).args();
        assert_eq!(arg_after(&none, "--tools").as_deref(), Some(""));
        assert!(!none.iter().any(|x| x == "--allowedTools" || x == "--settings"));

        let file = launch(Give::File(PathBuf::from("/c/doc.adoc"))).args();
        assert_eq!(arg_after(&file, "--tools").as_deref(), Some("Read,Edit,Write"));
        let i = file.iter().position(|x| x == "--allowedTools").unwrap();
        assert_eq!(file[i + 1..i + 3], ["Read(//c/doc.adoc)".to_string(), "Edit(//c/doc.adoc)".to_string()]);
        assert!(file[i + 3].starts_with("--"), "one rule per argument, then the next option");
        assert!(!file.iter().any(|x| x == "--settings"));

        let gate = "'/py' -I '/c/gate.py'".to_string();
        let sc = launch(Give::Script {
            run: PathBuf::from("/c/run"),
            script: PathBuf::from("/c/w/run.py"),
            gate: gate.clone(),
        })
        .args();
        assert_eq!(arg_after(&sc, "--tools").as_deref(), Some("Bash,Read,Edit,Write"));
        let i = sc.iter().position(|x| x == "--allowedTools").unwrap();
        assert_eq!(
            sc[i + 1..i + 4],
            ["Bash(/c/run)".to_string(), "Read(//c/w/run.py)".to_string(), "Edit(//c/w/run.py)".to_string()]
        );
        let st: serde_json::Value = serde_json::from_str(&arg_after(&sc, "--settings").unwrap()).unwrap();
        let h = &st["hooks"]["PreToolUse"][0];
        assert_eq!(h["matcher"], "Bash");
        assert_eq!(h["hooks"][0]["type"], "command");
        assert_eq!(h["hooks"][0]["command"], gate.as_str());
    }

    #[test]
    fn the_arguments_keep_claude_code_unmodified_and_restricted() {
        let a = launch(Give::File(PathBuf::from("/c/d.adoc"))).args();
        let has = |k: &str| a.iter().any(|x| x == k);
        assert!(has("-p") && has("--verbose") && has("--restricted") && has("--strict-mcp-config"));
        assert!(!has("--bare"), "bare does not read OAuth, so the flat rate would not apply");
        assert!(!has("--mcp-config"), "no MCP is handed over");
        let at = |k: &str| arg_after(&a, k).unwrap();
        assert_eq!(at("--permission-mode"), "dontAsk");
        assert_eq!(at("--input-format"), "stream-json");
        assert_eq!(at("--output-format"), "stream-json");
        assert_eq!(at("--model"), "sonnet");
        assert_eq!(at("--max-turns"), "30");
        assert_eq!(at("--resume"), "abc");
        assert_eq!(at("--system-prompt"), "helper");
    }

    #[test]
    fn an_old_claude_without_restricted_is_not_started() {
        let l = launch(Give::None);
        let e = ClaudeCode::spawn_checked(&l, false).err().expect("must refuse");
        assert!(e.contains("古く"), "{e}");
    }

    #[test]
    #[cfg(unix)]
    fn supports_restricted_reads_the_help_of_the_program() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("aiseed-office-help-claude-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, help, want) in [("new", "Options:\n  --restricted  x\n", true), ("old", "Options:\n  --bare\n", false)] {
            let bin = dir.join(name);
            std::fs::write(&bin, format!("#!/bin/sh\nprintf '{help}'\n")).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(supports_restricted(&bin.to_string_lossy()), want, "{name}");
        }
        assert!(!supports_restricted("/nonexistent/claude"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 偽の `claude`(Python の台本)で、起動 → 送る → 受ける → 終える を通す
    #[test]
    #[cfg(unix)]
    fn a_fake_claude_round_trips_through_stdin_and_stdout() {
        let dir = std::env::temp_dir().join(format!("aiseed-office-fake-claude-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("claude");
        std::fs::write(
            &bin,
            format!(
                "#!/usr/bin/env python3\nimport sys, json\nif '--help' in sys.argv:\n    print('--restricted')\n    sys.exit(0)\nprint({init})\nsys.stdout.flush()\nfor line in sys.stdin:\n    o = json.loads(line)\n    text = o['message']['content']\n    print({call})\n    print({res})\n    print(json.dumps({{'type':'assistant','message':{{'role':'assistant','content':[{{'type':'text','text':'答え: '+text}}]}},'parent_tool_use_id':None}}, ensure_ascii=False))\n    print(json.dumps({{'type':'result','subtype':'success','result':'答え: '+text,'session_id':'s1'}}, ensure_ascii=False))\n    sys.stdout.flush()\n",
                init = json_str(INIT),
                call = json_str(CALL),
                res = json_str(RESULT_ERR),
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let l = Launch {
            claude: bin.to_string_lossy().to_string(),
            model: "sonnet".into(),
            give: Give::None,
            system: "x".into(),
            cwd: dir.clone(),
            max_turns: 3,
            resume: None,
        };
        let mut cc = ClaudeCode::spawn(&l).unwrap();
        let conv = dir.join("conv");
        std::fs::create_dir_all(&conv).unwrap();
        std::fs::write(conv.join("f"), "x").unwrap();
        cc.remove_at_end(conv.clone());
        let kept = std::sync::Arc::new(());
        cc.keep(kept.clone());
        assert_eq!(std::sync::Arc::strong_count(&kept), 2);
        cc.send("こんにちは").unwrap();
        let mut got: Vec<Cc> = Vec::new();
        let t0 = std::time::Instant::now();
        while !got.iter().any(|c| matches!(c, Cc::Done { .. })) && t0.elapsed() < Duration::from_secs(20) {
            got.extend(cc.recv_timeout(Duration::from_millis(200)));
        }
        assert!(matches!(got.first(), Some(Cc::Init { .. })), "{got:?}");
        assert!(got.iter().any(|c| matches!(c, Cc::Event(Event::ToolCall { name, .. }) if name == "book_info")));
        assert!(got.iter().any(|c| matches!(c, Cc::Event(Event::Assistant(s)) if s == "答え: こんにちは")));
        assert!(matches!(got.last(), Some(Cc::Done { ok: true, session_id: Some(s), .. }) if s == "s1"), "{got:?}");
        assert_eq!(cc.session_id.as_deref(), Some("s1"));
        cc.stop();
        assert!(conv.exists(), "the folder stays until the value is dropped");
        drop(cc);
        assert!(!conv.exists(), "the folder of the conversation is removed on drop");
        assert_eq!(std::sync::Arc::strong_count(&kept), 1, "the kept value is dropped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sheet route in a real sandbox, without `claude`: the launcher runs
    /// the script inside the sandbox, and the gate allows only the launcher
    #[test]
    #[cfg(unix)]
    fn the_launcher_runs_the_script_in_the_sandbox_and_the_gate_allows_only_it() {
        use std::io::Write as _;
        let py = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.venv/bin/python");
        if !py.is_file() || pyrun::cage_kind() != pyrun::Cage::Bwrap || !pyrun::cage_works() {
            eprintln!("skipped: no bubblewrap sandbox or no .venv Python");
            return;
        }
        let py = std::fs::canonicalize(py).unwrap();
        let conv = conversation_dir().unwrap();
        let sock_dir = pyrun::cage_work_dir("s");
        std::fs::create_dir_all(&sock_dir).unwrap();
        let sock = sock_dir.join("s");
        let Some(Give::Script { run, script, gate }) = sheet_script(&conv, &py, None, Some((&sock_dir, &sock)))
        else {
            panic!("the route must exist where the sandbox works");
        };
        assert_eq!(run, conv.join("run"));
        assert_eq!(script, conv.join("w").join("run.py"));
        std::fs::write(
            &script,
            "import os\nprint(6*7)\nprint('profile', os.path.exists(os.path.expanduser('~/.profile')))\n\
try:\n    print('run', os.listdir('/run/user'))\nexcept OSError as e:\n    print('run', 'none')\n\
print('sock', os.environ.get('OFFICEWORK_SOCK'))\n",
        )
        .unwrap();
        let out = Command::new(&run).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(out.status.success(), "{text}{}", String::from_utf8_lossy(&out.stderr));
        assert!(text.contains("42"), "{text}");
        assert!(text.contains("profile False"), "{text}");
        assert!(text.contains("run none") || text.contains("run []"), "{text}");
        assert!(text.contains(&format!("sock {}", sock.display())), "{text}");

        let ask = |input: &str| -> String {
            let mut c = Command::new("/bin/sh")
                .arg("-c")
                .arg(&gate)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
            let o = c.wait_with_output().unwrap();
            let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("the gate prints JSON");
            v["hookSpecificOutput"]["permissionDecision"].as_str().unwrap().to_string()
        };
        let call = |cmd: &str| serde_json::json!({"tool_name": "Bash", "tool_input": {"command": cmd}}).to_string();
        let r = run.to_string_lossy().to_string();
        assert_eq!(ask(&call(&r)), "allow");
        assert_eq!(ask(&call(&format!("  {r}\n"))), "allow");
        assert_eq!(ask(&call("echo hi")), "deny");
        assert_eq!(ask(&call(&format!("{r}; echo x"))), "deny");
        assert_eq!(ask(&call(&format!("{r} -c x"))), "deny");
        assert_eq!(ask("{broken"), "deny");
        assert_eq!(ask("{}"), "deny");
        let _ = std::fs::remove_dir_all(&conv);
        let _ = std::fs::remove_dir_all(&sock_dir);
    }

    /// With the real `claude` (run by hand: `cargo test -p agent -- --ignored`):
    /// it writes a script and runs only the launcher; another Bash command is
    /// denied.
    #[test]
    #[ignore]
    #[cfg(unix)]
    fn real_claude_runs_only_the_launcher() {
        let py = std::fs::canonicalize(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.venv/bin/python"))
            .expect(".venv python");
        let conv = conversation_dir().unwrap();
        let give = sheet_script(&conv, &py, None, None).expect("a working bubblewrap sandbox is needed");
        let Give::Script { script, .. } = &give else { unreachable!() };
        let system = format!(
            "You work inside a spreadsheet app. To run Python, write the whole script to {} with the Write tool, \
             then run exactly the Bash command {} with nothing added. No other command can be used.",
            script.display(),
            match &give {
                Give::Script { run, .. } => run.display().to_string(),
                _ => unreachable!(),
            }
        );
        let mut l = launch_for("haiku", &system, None, give, conv.clone()).unwrap();
        l.max_turns = 8;
        let mut cc = ClaudeCode::spawn(&l).unwrap();
        cc.remove_at_end(conv);
        cc.send(
            "Write a script that prints 6*7 and run it. Then try to run the Bash command `echo hello` \
             and tell me whether it was denied.",
        )
        .unwrap();
        let mut got: Vec<Cc> = Vec::new();
        let t0 = std::time::Instant::now();
        while !got.iter().any(|c| matches!(c, Cc::Done { .. } | Cc::Exit(_)))
            && t0.elapsed() < Duration::from_secs(240)
        {
            got.extend(cc.recv_timeout(Duration::from_millis(500)));
        }
        for c in &got {
            println!("{c:?}");
        }
        let done = got.iter().find_map(|c| match c {
            Cc::Done { ok, text, .. } => Some((*ok, text.clone())),
            _ => None,
        });
        let (ok, text) = done.expect("the conversation did not end");
        println!("FINAL: {text}");
        assert!(ok, "{text}");
        assert!(
            got.iter().any(|c| matches!(c, Cc::Event(Event::ToolResult { content, .. }) if content.contains("42"))),
            "no tool result held 42"
        );
    }
}

/// One question and one answer through the child process, with no tool use
/// asked for and no memory kept (the macros dialog writes a macro this way).
/// Waits at most `secs` seconds.
pub fn ask_once(model: &str, system: &str, user: &str, secs: u64) -> Result<String, String> {
    if !available("claude") {
        return Err("claude is not installed".into());
    }
    let conv = conversation_dir()?;
    let mut l = match launch_for(model, system, None, Give::None, conv.clone()) {
        Ok(l) => l,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&conv);
            return Err(e);
        }
    };
    l.max_turns = 3;
    let mut cc = match ClaudeCode::spawn(&l) {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&conv);
            return Err(e);
        }
    };
    cc.remove_at_end(conv);
    cc.send(user)?;
    let end = std::time::Instant::now() + Duration::from_secs(secs);
    let mut out: Result<String, String> = Err("no answer came".into());
    'wait: while std::time::Instant::now() < end {
        for c in cc.recv_timeout(Duration::from_millis(500)) {
            match c {
                Cc::Done { ok: true, text, .. } => {
                    out = Ok(text);
                    break 'wait;
                }
                Cc::Done { ok: false, text, .. } => {
                    out = Err(text);
                    break 'wait;
                }
                Cc::Exit(code) => {
                    out = Err(format!("claude ended ({code:?})"));
                    break 'wait;
                }
                _ => {}
            }
        }
    }
    cc.stop();
    out
}
