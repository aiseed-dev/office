//! **エージェント**(agent.ja.adoc の段10。2026-09-04)。
//!
//! 発注者「Word の方にもいれて。こちらの差がもっと大きくなる」。
//! 表計算にあるものを文章の画面にも付けます。
//!
//! *表計算との違いは道具と、その実行の道だけ*です。表は `ops` の語彙を
//! 直に呼びますが、文章は **`crate::rpc::handle` の動詞**へ流します
//! (`agent::tools::doc_line_for` が道具の名前と引数を1行の JSON に直します)。
//! 受け口は前からあり、`officework-mcp` の `doc_*` も同じ所を通ります。
//!
//! **読みは黙って、書きは実行してから1手として見せます** — 事前の
//! 「よろしいですか」は出しません(agent.ja.adoc「対話の画面の決め」)。
//! 確認を取るのは保存だけです。

use crate::{AgentState, ChatRow, Writer};
use gpui::Context;
use kumihan::Editor;

/// エージェントに渡す、この画面の説明。
const AGENT_SYSTEM: &str = "\
あなたは文書を作るアプリの中で働く助手です。開いている文書を道具で読み書きします。\
本文は AsciiDoc で、見出し・段落・表・記入欄という意味の単位(ブロック)で並んでいます。\
まず doc_outline でブロックの並びを見て、必要な所だけ doc_read_blocks で読みます。\
書き替えは doc_replace_blocks / doc_insert_blocks / doc_delete_blocks で、\
番号で指します。\
文書の全部を読み直さないでください。長い文書ではトークンが尽きます。\
**値を自分で作らないでください。** 記入欄・数値・日付・氏名のような\
「決まっている値」は、人が言った物か、人が指した資料にある物だけを入れます。\
分からなければ聞き返してください。\
保存は人の確認が要ります。求められたときだけ doc_save を呼んでください。";

/// The system text for the "Claude Code" destination. We hand it no tools and let
/// Claude Code edit the document file with its own tools. The owner asked on 2026-09-08
/// to rebuild it this way, as option 1. The path of the file is appended at the end
/// when we start it
const AGENT_SYSTEM_FILE: &str = "\
あなたは文書を作るアプリの中で働く助手です。開いている文書は AsciiDoc の字で、\
下に書いたファイルにあります。読めるのも直せるのも、このファイル1つだけです。\
Read で読み、Edit で直します(Write で丸ごと書き直しても構いません)。見出しは = と ==、段落は空行で区切り、表は |=== で囲みます。\
直した分は本体がすぐ読み直して文書に入れ、利用者が Ctrl+Z で戻せます。\
長い文書は必要な所だけ読んでください。\
**値を自分で作らないでください。** 記入欄・数値・日付・氏名のような\
「決まっている値」は、人が言った物か、人が指した資料にある物だけを入れます。\
分からなければ聞き返してください。\
答えは利用者の言語に合わせて、短く書きます。\n文書のファイル: ";

/// What [`Writer::macro_prepare`] made: the command of a macro an agent wrote,
/// and the work folder to remove afterwards
pub(crate) struct MacroPrep {
    pub(crate) dir: std::path::PathBuf,
    pub(crate) cmd: std::process::Command,
    /// The socket of this run; it goes away with the value, after the run
    pub(crate) sock: Option<ops::MacroSock>,
}

/// One macro started from the socket (`Writer::macro_jobs`). The result is what
/// it printed; its edits were made to the open document while it ran
pub(crate) struct MacroJob {
    rx: std::sync::mpsc::Receiver<Result<String, String>>,
    done: Option<ops::MacroStatus>,
}

impl Writer {
    /// **文章の画面が名乗る道具**: 文書の9つ(受け口へ直結)。
    ///
    /// Besides them, the macro tool: Python that reads and writes the open document
    /// by block (`officework.writer`), in the sandbox
    fn agent_tools() -> Vec<lang::model::ToolDef> {
        let mut v = agent::tools::doc_tools();
        v.push(agent::tools::doc_macro_tool());
        v
    }

    /// いまの宛先の行(種類で分岐するため。`agent_dest` は Endpoint の形)
    pub(crate) fn agent_dest_row(&self) -> Option<face::settings::AiDest> {
        let rows = face::settings::ai_list();
        let last = face::settings::ai_last();
        rows.iter()
            .find(|r| Some(r.name.as_str()) == last.as_deref())
            .or(rows.first())
            .cloned()
    }

    /// いまの宛先(名前と繋ぎ先)。表計算と同じ一覧を見ます
    pub(crate) fn agent_dest(&self) -> Option<(String, lang::model::Endpoint)> {
        let rows = face::settings::ai_list();
        if rows.is_empty() {
            if std::env::var("OFFICE_URL").is_ok() || std::env::var("OFFICE_HOST").is_ok() {
                let ep = lang::model::Endpoint::default();
                return Some((ep.host.clone(), ep));
            }
            return None;
        }
        let last = face::settings::ai_last();
        let row = rows
            .iter()
            .find(|r| Some(r.name.as_str()) == last.as_deref())
            .unwrap_or(&rows[0]);
        Some((row.name.clone(), row.endpoint()))
    }

    /// パネルに1行積む(記録にも1行書く)。
    pub(crate) fn chat_push(&mut self, row: ChatRow) {
        self.record_row(&row);
        self.ai_chat_log.push(row);
    }

    // ── 会話の記録(表計算と同じ形。2026-09-05)──
    // 文書の隣の `<名前>.agent.txt` に1行1件。名前の無い文書は記録しない

    fn record_path(&self) -> Option<std::path::PathBuf> {
        let p = self.path.as_ref()?;
        let stem = p.file_stem()?.to_string_lossy().to_string();
        Some(p.with_file_name(format!("{stem}.agent.txt")))
    }

    fn record_row(&mut self, row: &ChatRow) {
        let Some(p) = self.record_path() else { return };
        let esc = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n");
        let line = match row {
            ChatRow::Me(t) => format!("人: {}", esc(t)),
            ChatRow::Ai(t) => format!("答え: {}", esc(t)),
            ChatRow::Tool(t, one) => format!("道具: {}{}", esc(t), if *one { "(1手)" } else { "" }),
        };
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            let _ = writeln!(f, "{line}");
        }
    }

    fn record_header(&mut self) {
        let Some(p) = self.record_path() else { return };
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let off: i64 = std::env::var("JO_TZ_OFF_HOURS").ok().and_then(|v| v.parse().ok()).unwrap_or(9);
        let (y, m, d) = book::calc::civil_from_days((secs + off * 3600).div_euclid(86400));
        let hm = (secs + off * 3600).rem_euclid(86400);
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            let _ = writeln!(f, "== {y}-{m:02}-{d:02} {:02}:{:02}", hm / 3600, hm % 3600 / 60);
        }
    }

    /// 記録の読み直し — 最後の会話ぶんを欄へ戻す(左パネルを開いたとき、欄が
    /// 空なら)。モデルの履歴は戻さない — 見えるのは控え
    pub(crate) fn agent_load_record(&mut self) {
        if !self.ai_chat_log.is_empty() {
            return;
        }
        let Some(p) = self.record_path() else { return };
        let Ok(s) = std::fs::read_to_string(&p) else { return };
        let lines: Vec<&str> = s.lines().collect();
        let from = lines.iter().rposition(|l| l.starts_with("== ")).map(|i| i + 1).unwrap_or(0);
        let un = |s: &str| s.replace("\\n", "\n").replace("\\\\", "\\");
        let mut rows = Vec::new();
        for l in &lines[from..] {
            if let Some(t) = l.strip_prefix("人: ") {
                rows.push(ChatRow::Me(un(t)));
            } else if let Some(t) = l.strip_prefix("答え: ") {
                rows.push(ChatRow::Ai(un(t)));
            } else if let Some(t) = l.strip_prefix("道具: ") {
                let one = t.ends_with("(1手)");
                rows.push(ChatRow::Tool(un(t.trim_end_matches("(1手)")), one));
            }
        }
        if rows.is_empty() {
            return;
        }
        self.ai_chat_log.push(ChatRow::Tool(ui::t!("previous_record").to_string(), false));
        self.ai_chat_log.extend(rows);
    }

    /// **新しい会話にする。** やりとりも履歴も捨てます(文書は触りません)
    pub(crate) fn chat_reset(&mut self) {
        self.ai_chat_log.clear();
        self.agent = None;
        if let Some(mut cc) = self.agent_cc.take() {
            cc.stop();
        }
        self.agent_forget_file();
        self.agent_shown = 0;
        self.agent_calls.clear();
        self.agent_save = None;
        self.ai_chat_in = Editor::new("");
        self.status = ui::t!("started_new_conversation_sheet").into();
    }

    /// 欄の字を送る。
    pub(crate) fn ai_chat_send(&mut self, cx: &mut Context<Self>) {
        let t = self.ai_chat_in.text().trim().to_string();
        if t.is_empty() {
            self.status = ui::t!("nothing_ask").into();
            return;
        }
        self.ai_chat_in = Editor::new("");
        self.agent_send(t, cx);
    }

    /// 会話を1つ送る(エージェントのループの入り口)。
    pub(crate) fn agent_send(&mut self, purpose: String, cx: &mut Context<Self>) {
        if self.ai_busy {
            self.status = ui::t!("still_thinking_please_wait").into();
            return;
        }
        let Some((name, ep)) = self.agent_dest() else {
            self.agent_state = AgentState::Unset;
            self.status = ui::t!("agent_no_destination").into();
            return;
        };
        if self.agent.is_none() {
            // 新しい会話 — 記録に日付つきの見出しを置く
            self.record_header();
        }
        self.chat_push(ChatRow::Me(purpose.clone()));
        // **選んでいる所は付け合わせ**(表計算が選んだ範囲を付けるのと同じ)。
        // 画面には用件だけを出します — 付け足しまで見せると読みづらいので
        let sel = self.ed.selection();
        let user = if sel.is_empty() {
            purpose
        } else {
            let t = self.ed.text()[sel].to_string();
            format!("{purpose}\n\n---\nいま選んでいるのは次の所です。\n{t}")
        };
        let agent = self.agent.get_or_insert_with(|| agent::Agent::new(AGENT_SYSTEM));
        let msgs = agent.begin(&user);
        self.agent_shown = agent.log.len();
        self.ai_busy = true;
        self.agent_state = AgentState::Connecting;
        self.status = ui::tf!("asking_ai", name, ui::t!("conversation")).into();
        // **宛先「Claude Code」**は、改変していない claude を子プロセスで(定額の道)。
        // 道具は officework-mcp が受け口へ運ぶので、ここでは道具を回さない
        if self.agent_dest_row().is_some_and(|r| r.kind() == face::settings::AiKind::ClaudeCode) {
            self.agent_send_cc(user, cx);
            return;
        }
        self.agent_step(ep, msgs, cx);
    }

    /// 宛先「Claude Code」に1つ送り、返りを刻みで拾う(agent::claude_code)
    fn agent_send_cc(&mut self, user: String, cx: &mut Context<Self>) {
        use agent::claude_code as cc;
        if self.agent_cc.is_none() {
            if !cc::logged_in("claude") {
                self.ai_busy = false;
                self.agent_state = AgentState::Unset;
                self.status = ui::t!("claude_code_login_in_terminal").into();
                return;
            }
            let model = self.agent_dest_row().map(|r| r.model).unwrap_or_default();
            let path = match self.agent_file_write() {
                Ok(p) => p,
                Err(e) => {
                    self.agent_forget_file();
                    self.ai_busy = false;
                    self.agent_state = AgentState::Failed;
                    self.chat_push(ChatRow::Ai(format!("({e})")));
                    self.status = format!("AI: {e}").into();
                    return;
                }
            };
            let conv = self.agent_conv.clone().expect("agent_file_write made the folder");
            let system = format!("{AGENT_SYSTEM_FILE}{}", path.display());
            let launch = match cc::launch_for(&model, &system, None, cc::Give::File(path), conv.clone()) {
                Ok(l) => l,
                Err(e) => {
                    self.agent_forget_file();
                    self.ai_busy = false;
                    self.agent_state = AgentState::Failed;
                    self.chat_push(ChatRow::Ai(format!("({e})")));
                    self.status = format!("AI: {e}").into();
                    return;
                }
            };
            match cc::ClaudeCode::spawn(&launch) {
                Ok(mut p) => {
                    p.remove_at_end(conv);
                    self.agent_cc = Some(p);
                }
                Err(e) => {
                    self.agent_forget_file();
                    self.ai_busy = false;
                    self.agent_state = AgentState::Failed;
                    self.chat_push(ChatRow::Ai(format!("({e})")));
                    self.status = format!("AI: {e}").into();
                    return;
                }
            }
        }
        // 続きの会話でも、人が触った分をファイルに写してから頼む
        if let Err(e) = self.agent_file_write() {
            self.ai_busy = false;
            self.agent_state = AgentState::Failed;
            self.chat_push(ChatRow::Ai(format!("({e})")));
            return;
        }
        if let Err(e) = self.agent_cc.as_mut().expect("上で置いた").send(&user) {
            self.ai_busy = false;
            self.agent_state = AgentState::Failed;
            self.chat_push(ChatRow::Ai(format!("({e})")));
            return;
        }
        // 100ms ごとに拾う(rpc の 30ms と同じ作法。往復が終わるまで)
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                let done = this.update(cx, |this, cx| {
                    let d = this.agent_cc_poll();
                    cx.notify();
                    d
                });
                match done {
                    Ok(false) => continue,
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// 子プロセスの返りを拾って画面へ。1往復が終わったら true
    fn agent_cc_poll(&mut self) -> bool {
        use agent::claude_code::Cc;
        let Some(cc) = self.agent_cc.as_mut() else { return true };
        let got = cc.try_recv();
        let mut done = false;
        for c in got {
            match c {
                Cc::Init { .. } => self.agent_state = AgentState::Connected,
                Cc::Event(e) => {
                    // Edit / Write が済んだら、その場で読み直して1手として入れる
                    let touched = matches!(&e, agent::Event::ToolResult { name, ok: true, .. }
                        if matches!(name.as_str(), "Edit" | "Write" | "MultiEdit"));
                    if let Some(ag) = self.agent.as_mut() {
                        ag.log.push(e);
                    }
                    self.agent_drain_log();
                    if touched {
                        self.agent_file_reload();
                    }
                }
                Cc::Retry(_) => self.agent_state = AgentState::Connecting,
                Cc::Done { ok, text, .. } => {
                    self.agent_file_reload();
                    if !ok {
                        self.chat_push(ChatRow::Ai(format!("({text})")));
                        self.agent_state = AgentState::Failed;
                    } else {
                        self.agent_state = AgentState::Connected;
                        self.status = ui::t!("answered_left_panel").into();
                    }
                    self.ai_busy = false;
                    done = true;
                }
                Cc::Exit(code) => {
                    self.chat_push(ChatRow::Ai(ui::tf!("claude_code_exited", code.unwrap_or(-1)).to_string()));
                    self.agent_state = AgentState::Failed;
                    self.ai_busy = false;
                    self.agent_cc = None;
                    self.agent_forget_file();
                    done = true;
                }
            }
        }
        done
    }

    /// **Copies the document to the work file of Claude Code.** The file is
    /// `document.adoc` in the folder of this conversation (a private folder made
    /// at the first round and removed when the conversation ends; it is not the
    /// settings folder). The text written is remembered, to see later whether it
    /// changed.
    pub(crate) fn agent_file_write(&mut self) -> Result<std::path::PathBuf, String> {
        self.flush_target();
        let dir = match &self.agent_conv {
            Some(d) => d.clone(),
            None => {
                let d = agent::claude_code::conversation_dir()?;
                self.agent_conv = Some(d.clone());
                d
            }
        };
        // The name is fixed. The path goes into a permission rule of Claude Code
        // (`Read(//path)`), whose text is a pattern: a document named
        // `report (1)` or `a*b` would break the rule or widen it
        let path = dir.join("document.adoc");
        let text = self.adoc_text();
        std::fs::write(&path, &text).map_err(|e| format!("文書を渡せません: {e}"))?;
        self.agent_file = Some((path.clone(), text));
        Ok(path)
    }

    /// Forgets the work file and its folder, so that a new conversation starts
    /// with a new folder. The folder itself is removed by the `ClaudeCode` that
    /// owns it; when no conversation was started (the start failed) it is
    /// removed here.
    pub(crate) fn agent_forget_file(&mut self) {
        self.agent_file = None;
        if let Some(d) = self.agent_conv.take() {
            if self.agent_cc.is_none() {
                let _ = std::fs::remove_dir_all(&d);
            }
        }
    }

    /// **Claude Code が直したファイルを読み直す。** 字が変わっていれば、
    /// 本文だけを差し替えて1手として入れる(Ctrl+Z で戻る)。AsciiDoc として
    /// 読めなければ、そう言って入れない(元の字はそのまま)
    pub(crate) fn agent_file_reload(&mut self) {
        let Some((path, last)) = self.agent_file.clone() else { return };
        let Ok(now) = std::fs::read_to_string(&path) else { return };
        if now == last {
            return;
        }
        match self.macro_apply(&now, String::new()) {
            Ok(_) => {
                self.agent_file = Some((path, now));
                self.status = ui::t!("answered_left_panel").into();
            }
            Err(e) => self.chat_push(ChatRow::Tool(e, false)),
        }
    }

    /// モデルとの1往復を裏で待ち、道具はメインスレッドで実行して続けます。
    /// 道具呼びが無くなるまで、これと [`Self::agent_run_calls`] が回し合います
    fn agent_step(
        &mut self,
        ep: lang::model::Endpoint,
        msgs: Vec<lang::model::Msg>,
        cx: &mut Context<Self>,
    ) {
        let tools = Self::agent_tools();
        let task = cx
            .background_executor()
            .spawn(async move { lang::model::chat_tools(&ep, &msgs, &tools, 0.2) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Err(e) => {
                        this.ai_busy = false;
                        this.agent_state = AgentState::Failed;
                        this.chat_push(ChatRow::Ai(format!("({e})")));
                        this.status = format!("AI: {e}").into();
                    }
                    Ok(out) => {
                        this.agent_state = AgentState::Connected;
                        if out.tool_calls.is_empty() {
                            let ag = this.agent.as_mut().expect("agent_send が置いた");
                            ag.finish(&out.content);
                            this.agent_drain_log();
                            this.ai_busy = false;
                            this.status = ui::t!("answered_left_panel").into();
                        } else {
                            let ag = this.agent.as_mut().expect("agent_send が置いた");
                            ag.note_calls(&out.tool_calls);
                            this.agent_calls = out.tool_calls;
                            this.agent_run_calls(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 途中の道具呼びを順に実行します。保存だけは人の確認で止まります
    fn agent_run_calls(&mut self, cx: &mut Context<Self>) {
        while let Some(c) = self.agent_calls.first().cloned() {
            {
                let ag = self.agent.as_mut().expect("agent_send が置いた");
                if let Err(e) = ag.count_call() {
                    self.agent_calls.clear();
                    self.ai_busy = false;
                    self.chat_push(ChatRow::Ai(format!("({e})")));
                    self.status = format!("AI: {e}").into();
                    return;
                }
                ag.note_call(&c);
            }
            // 呼びの行を**実行の前に**出します — 黙って動かしません
            self.agent_drain_log();
            if c.name == "doc_save" {
                // 保存は実行せず、確認のボタンを出して人を待ちます
                let args = if c.arguments.trim().is_empty() { "{}" } else { c.arguments.as_str() };
                let path = ops::Jobj::parse(args).and_then(|o| o.str("path"));
                self.agent_save = Some((c, path));
                cx.notify();
                return;
            }
            if c.name == "run_macro" {
                // マクロは裏の糸で走る(終わりの callback が続きを呼ぶ)
                self.agent_run_macro(c, cx);
                return;
            }
            let r = self.agent_call_tool(&c);
            let ag = self.agent.as_mut().expect("agent_send が置いた");
            ag.tool_result(&c, r);
            self.agent_drain_log();
            self.agent_calls.remove(0);
        }
        // 全部済んだ — 次の往復
        match self.agent_dest() {
            Some((_, ep)) => {
                let msgs = self.agent.as_ref().expect("agent_send が置いた").msgs();
                self.agent_step(ep, msgs, cx);
            }
            None => {
                self.ai_busy = false;
                self.agent_state = AgentState::Unset;
            }
        }
    }

    /// **道具を1つ実行する。** 受け口(`rpc`)の動詞へ流します —
    /// `officework-mcp` の `doc_*` と同じ道で、書き替えは1手として入ります
    pub(crate) fn agent_call_tool(&mut self, c: &lang::model::ToolCall) -> Result<String, String> {
        let args = if c.arguments.trim().is_empty() { "{}" } else { c.arguments.as_str() };
        let o = ops::Jobj::parse(args).ok_or_else(|| "引数が読めません".to_string())?;
        let line = agent::tools::doc_line_for(&c.name, &o)?;
        // **捌き手はどの OS でも組みます**(2026-09-04。ソケットを開く
        // `rpc::start` だけが `#[cfg(unix)]`)。道具の呼びはここを通り、
        // `officework-mcp` の `doc_*` と同じ動詞に届きます
        let reply = crate::rpc::handle(self, &line);
        // 受け口は `{"ok":true,…}` か `{"err":"…"}` を返します
        match ops::Jobj::parse(&reply).and_then(|r| r.str("err")) {
            Some(e) => Err(e),
            None => Ok(reply),
        }
    }

    /// 会話の記録を画面の行に写します。
    pub(crate) fn agent_drain_log(&mut self) {
        let Some(ag) = &self.agent else { return };
        let mut rows: Vec<ChatRow> = Vec::new();
        for e in &ag.log[self.agent_shown.min(ag.log.len())..] {
            match e {
                // 人の行は agent_send が積みます
                agent::Event::User(_) => {}
                agent::Event::Assistant(t) => rows.push(ChatRow::Ai(t.clone())),
                agent::Event::ToolCall { name, arguments } => {
                    let place = ops::Jobj::parse(arguments).and_then(|o| {
                        o.str("text").or_else(|| o.str("path")).or_else(|| {
                            o.num("start").map(|n| format!("{}", n as i64))
                        })
                    });
                    let line = match place {
                        Some(a) => format!("{name} {a}"),
                        None => name.clone(),
                    };
                    // **書き替えには「1手」の印**(Ctrl+Z で戻せる印)
                    let writes = matches!(
                        name.as_str(),
                        "doc_replace_blocks"
                            | "doc_insert_blocks"
                            | "doc_delete_blocks"
                            | "doc_fill_fields"
                    );
                    rows.push(ChatRow::Tool(line, writes));
                }
                agent::Event::ToolResult { ok, content, .. } => {
                    // 中身は見せません(字の山になる)。しくじりだけ出します
                    if !ok {
                        rows.push(ChatRow::Tool(content.clone(), false));
                    }
                }
            }
        }
        self.agent_shown = ag.log.len();
        for r in rows {
            self.chat_push(r);
        }
    }

    /// 裏に跨った道具(マクロ)が終わった。結果を入れて、残りを続ける
    fn agent_finish_call(&mut self, c: lang::model::ToolCall, r: Result<String, String>, cx: &mut Context<Self>) {
        let ag = self.agent.as_mut().expect("agent_send が置いた");
        ag.tool_result(&c, r);
        self.agent_drain_log();
        if !self.agent_calls.is_empty() {
            self.agent_calls.remove(0);
        }
        self.agent_run_calls(cx);
    }

    /// **The macro of the agent.** The code is kept as a visible .py next to the
    /// document (code that cannot be seen is not carried), and runs in the sandbox
    /// (no network, 60 seconds) with the document attached as `d`
    /// (`officework.writer`): it reads and writes the open document by block, and
    /// the whole run is one step of Ctrl+Z. The tail of an error goes back to the
    /// model so that it can mend the code.
    fn agent_run_macro(&mut self, c: lang::model::ToolCall, cx: &mut Context<Self>) {
        let args = if c.arguments.trim().is_empty() { "{}" } else { c.arguments.as_str() };
        let o = ops::Jobj::parse(args);
        let Some(code) = o.as_ref().and_then(|o| o.str("code")) else {
            self.agent_finish_call(c, Err("code がありません".into()), cx);
            return;
        };
        let name = o.as_ref().and_then(|o| o.str("name")).unwrap_or_else(|| "agent_macro".into());
        let prep = match self.macro_prepare(&code, &name) {
            Ok(p) => p,
            Err(e) => {
                self.agent_finish_call(c, Err(e), cx);
                return;
            }
        };
        let task: gpui::Task<Result<String, String>> =
            cx.background_executor().spawn(async move { Self::macro_run(prep) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                this.macro_finished();
                this.agent_finish_call(c, r, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The macro is over: its edits are one step of Ctrl+Z, and the next edit is a
    /// step of its own
    pub(crate) fn macro_finished(&mut self) {
        self.macro_batch = None;
        self.acted = false;
        self.rec_resync();
    }

    /// **What a macro of an agent needs** (shared by the panel's `run_macro` and
    /// the socket's `macro_start`). The code goes next to the document as a visible
    /// .py; the script is `officework.writer` attached as `d`, then the code; the
    /// command is the sandbox with the binder read-only (code an agent wrote reads
    /// the binder, never writes it). Without a sandbox it does not run. Everything
    /// it changes until [`Self::macro_finished`] is one undo step.
    pub(crate) fn macro_prepare(&mut self, code: &str, name: &str) -> Result<MacroPrep, String> {
        if self.macro_batch.is_some() {
            return Err("マクロが動いています。終わってから頼んでください".into());
        }
        let name: String =
            name.chars().map(|ch| if ch.is_alphanumeric() || ch == '_' || ch == '-' { ch } else { '_' }).collect();
        self.flush_target();
        let script = doc_macro_script(code);
        let dir = pyrun::cage_work_dir(&format!("jo-wagent{}", crate::doc::next_macro_run()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let py_path = dir.join("run.py");
        std::fs::write(&py_path, script).map_err(|e| e.to_string())?;
        let py = pyrun::find_python();
        // Code an agent wrote reaches only this document, and never saves to a path
        let sock = ops::MacroSock::open(ops::Scope { tab: self.tab_id, agent: true, folder: None }).ok();
        let rw: Vec<std::path::PathBuf> = sock.iter().map(|s| s.dir().to_path_buf()).collect();
        let Some(mut cmd) = pyrun::binder_command_caged(&py, &dir, pyrun::work_dir().as_deref(), false, &rw) else {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(if cfg!(target_os = "linux") {
                ui::t!("cant_build_sandbox_code").to_string()
            } else {
                ui::t!("os_no_sandbox_code").to_string()
            });
        };
        // The visible .py is written only now that the sandbox exists, and a file
        // the agent did not write is never overwritten
        if let Some(folder) = self.path.as_ref().and_then(|p| p.parent()) {
            if let Err(e) = pyrun::write_agent_macro(&folder.join(format!("{name}.py")), code.as_bytes()) {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(match e {
                    pyrun::AgentMacroErr::Exists => format!(
                        "同じ名前のファイル {name}.py がフォルダーに既にあります。別の名前を選んでください"
                    ),
                    pyrun::AgentMacroErr::Io(e) => format!("マクロを置けません: {e}"),
                });
            }
        }
        cmd.arg(&py_path);
        if let Some(s) = &sock {
            cmd.env("OFFICEWORK_SOCK", s.path());
        }
        if let Some(p) = &self.path {
            cmd.env("OFFICEWORK_DOC", p);
        }
        self.macro_batch = Some(std::time::Instant::now());
        self.acted = false;
        self.status = ui::t!("running_python").into();
        Ok(MacroPrep { dir, cmd, sock })
    }

    /// **Run the macro** (waits: not on the main thread, which has to answer the
    /// macro's requests). Returns what it printed.
    pub(crate) fn macro_run(mut p: MacroPrep) -> Result<String, String> {
        let r = pyrun::run_with_timeout(&mut p.cmd, crate::doc::MACRO_LIMIT_SECS).map_err(|e| match e {
            pyrun::RunErr::Spawn(e) => format!("Python が起動できません: {e}"),
            pyrun::RunErr::Timeout(s) => ui::tf!("stopped_after_seconds_endless", s).to_string(),
            pyrun::RunErr::Wait(e) => e,
        });
        let _ = std::fs::remove_dir_all(&p.dir);
        let (ok, out, err) = r?;
        let out = out.trim().to_string();
        if !ok {
            // The sandbox stopped by a setting of the machine (the limit on user
            // namespaces of Ubuntu 24.04 and later) is said as that, not as an error of the code
            if pyrun::userns_blocked(&err) {
                return Err(ui::t!("sandbox_blocked_by_userns").to_string());
            }
            let tail = err.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            return Err(if tail.trim().is_empty() { "原因不明".into() } else { tail });
        }
        Ok(if out.is_empty() { "終わりました".to_string() } else { out })
    }

    /// **Start a macro from the socket** (the verb `macro_start`). It runs on
    /// another thread, and the socket (the main thread) does not wait for it. How
    /// it goes is read with [`Self::macro_poll`]
    pub(crate) fn macro_start_job(&mut self, code: &str, name: &str) -> Result<u64, String> {
        let prep = self.macro_prepare(code, name)?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Self::macro_run(prep));
        });
        self.macro_jobs.retain(|_, j| j.done.is_none());
        self.macro_next += 1;
        let id = self.macro_next;
        self.macro_jobs.insert(id, MacroJob { rx, done: None });
        Ok(id)
    }

    /// **How a started macro is going** (the verb `macro_status`). When it is
    /// over, the group of edits is closed and the answer is kept
    pub(crate) fn macro_poll(&mut self, id: u64) -> ops::MacroStatus {
        use ops::MacroStatus as M;
        let Some(job) = self.macro_jobs.get_mut(&id) else { return M::Unknown };
        if let Some(d) = &job.done {
            return d.clone();
        }
        let r = match job.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return M::Running,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("マクロのスレッドが落ちました".to_string()),
        };
        self.macro_finished();
        let st = match r {
            Ok(t) => M::Done(t),
            Err(e) => M::Failed(e),
        };
        self.status = match &st {
            M::Done(t) => t.lines().next().unwrap_or("").to_string().into(),
            M::Failed(e) => e.lines().last().unwrap_or("").to_string().into(),
            _ => self.status.clone(),
        };
        if let Some(job) = self.macro_jobs.get_mut(&id) {
            job.done = Some(st.clone());
        }
        st
    }

    /// **Take in the text a file-editing agent left**: the body is replaced, the
    /// attributes of the head stay, and it is one step of Ctrl+Z. Returns what to say.
    pub(crate) fn macro_apply(&mut self, adoc: &str, out: String) -> Result<String, String> {
        let (d, _notes) =
            kumihan::adoc::parse_full(adoc).map_err(|e| format!("直した字が AsciiDoc として読めません: {e}"))?;
        self.acted = false;
        self.checkpoint(false);
        if self.code.is_some() {
            // In the split view the text is the file: it goes in as it is
            let text = kumihan::Document::plain(&adoc.replace("\r\n", "\n")).body_text();
            self.doc.set_body_text(&text);
        } else {
            self.doc.blocks = d.blocks;
        }
        self.after_block_edit();
        Ok(if out.is_empty() { "終わりました".to_string() } else { out })
    }

    /// 保存の確認に人が答えた。答えは道具の結果としてモデルにも返り、
    /// ループは続きから回ります
    pub(crate) fn agent_confirm_save(&mut self, yes: bool, cx: &mut Context<Self>) {
        let Some((c, path)) = self.agent_save.take() else { return };
        let r = if !yes {
            self.status = ui::t!("save_declined").into();
            // 断りはしくじりではありません — モデルにはそのまま伝えます
            Ok("保存はしていません(人が断りました)".to_string())
        } else {
            let line = match &path {
                Some(p) => format!("{{\"cmd\":\"save\",\"path\":{}}}", ops::J::S(p.clone()).to_json()),
                None => "{\"cmd\":\"save\"}".to_string(),
            };
            let reply = crate::rpc::handle(self, &line);
            match ops::Jobj::parse(&reply).and_then(|x| x.str("err")) {
                Some(e) => Err(e),
                None => Ok(reply),
            }
        };
        let ag = self.agent.as_mut().expect("agent_send が置いた");
        ag.tool_result(&c, r);
        self.agent_drain_log();
        if !self.agent_calls.is_empty() {
            self.agent_calls.remove(0);
        }
        self.agent_run_calls(cx);
    }



    /// **宛先を足す・直す画面へ**(2026-09-04)。ファイルのページの詳細設定に
    /// AI の宛先の一覧があります。パネルからそこへ跳びます
    fn open_ai_settings(&mut self) {
        self.agent_picking = None;
        self.prev_tab = self.tab.max(1);
        self.tab = 0;
        self.file_view = 2;
        self.status = ui::t!("add_or_edit_destination").into();
    }

    /// **宛先の一覧を画面の行に直す**(2026-09-04)。
    ///
    /// いま使っている物に印を付けます。細かい字はモデル名 — 同じ提供元に
    /// 別のモデルを並べたときに見分けが付きません
    pub(crate) fn dest_rows(&self) -> Option<Vec<ui::agentpanel::DestRow>> {
        let rows = self.agent_picking.as_ref()?;
        let now = self.agent_dest().map(|(n, _)| n);
        Some(
            rows.iter()
                .map(|d| ui::agentpanel::DestRow {
                    name: d.name.clone(),
                    detail: if d.model.is_empty() { d.url.clone() } else { d.model.clone() },
                    now: Some(&d.name) == now.as_ref(),
                })
                .collect(),
        )
    }

    /// パネルの物が押されたとき(描きは [`ui::agentpanel::body`] と共通)。
    pub(crate) fn agent_panel_click(&mut self, id: &str, cx: &mut Context<Self>) {
        use ui::agentpanel::id as pid;
        // **宛先の一覧の行**(`dest:3`)。番号で選びます
        if let Some(n) = id.strip_prefix(pid::DEST) {
            if let (Ok(i), Some(rows)) = (n.parse::<usize>(), self.agent_picking.clone()) {
                if let Some(d) = rows.get(i) {
                    face::settings::set_ai_last(&d.name);
                    self.agent_state = ui::agentpanel::AgentState::Idle;
                    self.status = ui::tf!("ai_destination_remembered", d.name.clone()).into();
                }
            }
            self.agent_picking = None;
            return;
        }
        match id {
            pid::NEW => self.chat_reset(),
            pid::INPUT => self.ai_chat_focus = true,
            pid::SEND => self.ai_chat_send(cx),
            // **押すと一覧が開きます**(前は次へ回るだけでした)。
            // 手元のモデルを探すのはここだけ — 描くたびに港は叩きません
            pid::WHERE => {
                self.agent_picking = match self.agent_picking {
                    Some(_) => None,
                    None => Some(face::settings::ai_list_all()),
                };
            }
            pid::DEST_EDIT => self.open_ai_settings(),
            pid::SAVE_OK => self.agent_confirm_save(true, cx),
            pid::SAVE_NO => self.agent_confirm_save(false, cx),
            _ => {}
        }
    }
}

/// The script of a macro an agent wrote: the open document is attached as `d`
/// (`officework.writer`), then the agent's code. Only the lines around the code
/// are ours.
pub(crate) fn doc_macro_script(code: &str) -> String {
    format!(
        concat!(
            "import io, sys\n",
            "sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding='utf-8')\n",
            "from officework import writer\n",
            "d = writer.Doc.attach()\n",
            "# ---- the agent's code ----\n",
            "{code}\n",
        ),
        code = code
    )
}

#[cfg(test)]
mod tests {
    use crate::*;
    use lang::model::ToolCall;

    /// The script attaches the open document as `d` before the agent's code, and
    /// no longer hands the text over as `src` and takes `out`
    #[test]
    fn the_document_macro_script_attaches_the_document() {
        let s = crate::agentloop::doc_macro_script("d.replace_blocks(1, 1, 'x')");
        assert!(s.contains("from officework import writer") && s.contains("d = writer.Doc.attach()"));
        assert!(s.find("Doc.attach()").unwrap() < s.find("d.replace_blocks").unwrap());
        assert!(!s.contains("src =") && !s.contains("out is None") && !s.contains("docx"));
    }

    /// 会話の記録: 名前のある文書なら隣の .agent.txt に残り、開き直すと戻る
    #[gpui::test]
    fn the_conversation_is_recorded_next_to_the_document(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("aiseed-office-wrec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("報告.adoc");
        std::fs::write(&p, "本文。\n").unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(kumihan::adoc::parse("本文。\n").unwrap());
            this.path = Some(p.clone());
            this.chat_push(ChatRow::Me("短くして".into()));
            this.chat_push(ChatRow::Tool("doc_replace_blocks 2".into(), true));
            this.chat_push(ChatRow::Ai("直しました".into()));
            let rec = std::fs::read_to_string(dir.join("報告.agent.txt")).unwrap();
            assert!(rec.contains("人: 短くして") && rec.contains("道具: doc_replace_blocks 2(1手)") && rec.contains("答え: 直しました"), "{rec}");
            this.ai_chat_log.clear();
            this.agent_load_record();
            assert_eq!(this.ai_chat_log.len(), 4, "控えの印 + 3 行: {:?}", this.ai_chat_log);
            assert_eq!(this.ai_chat_log[3], ChatRow::Ai("直しました".into()));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn call(name: &str, args: &str) -> ToolCall {
        ToolCall { id: "c1".into(), name: name.into(), arguments: args.into() }
    }

    /// **道具は受け口の動詞へ届き、書き替えは1手で戻る**(2026-09-04。
    /// agent.ja.adoc の段10)。モデルは要りません — 道具呼びを直に渡します
    #[gpui::test]
    fn a_document_tool_reaches_the_verb_and_undoes_in_one_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            let d = kumihan::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n").unwrap();
            this.set_doc(d);

            // 読みの道具。名前は doc_* で、受け口の動詞は outline
            let r = this.agent_call_tool(&call("doc_outline", "{}")).expect("地図が読めない");
            assert!(r.contains("\"count\":"), "地図の形が違う: {r}");

            // 書きの道具。**引数の名前は道具の物**(start / end / adoc)で、
            // 受け口の名前(from / to)へは doc_line_for が直します
            let r = this
                .agent_call_tool(&call(
                    "doc_replace_blocks",
                    r#"{"start":2,"end":2,"adoc":"受注は4件。\n"}"#,
                ))
                .expect("書き替えられない");
            assert!(r.contains("\"replaced\""), "答えの形が違う: {r}");
            assert!(this.doc.body_text().contains("受注は4件"), "本文が変わっていない");

            // **1手で戻ります**(道具で直しても、人が打ったのと同じ扱い)
            this.undo_step();
            assert!(!this.doc.body_text().contains("受注は4件"), "1手で戻らない");
        });
    }

    /// 知らない道具と、壊れた引数は**断ります**(黙って何もしない、をやめる)
    #[gpui::test]
    fn an_unknown_tool_and_broken_arguments_are_refused(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            assert!(this.agent_call_tool(&call("sheet_read_range", "{}")).is_err(), "知らない道具を通した");
            assert!(this.agent_call_tool(&call("doc_read_blocks", "{}")).is_err(), "start が無いのに通した");
            assert!(this.agent_call_tool(&call("doc_find", "{\"text\":")).is_err(), "壊れた引数を通した");
        });
    }

    /// パネルの押しが、それぞれの動きに繋がっている
    #[gpui::test]
    fn the_panel_buttons_are_wired(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.chat_push(ChatRow::Me("こんにちは".into()));
            this.ai_chat_focus = false;
            this.agent_panel_click(ui::agentpanel::id::INPUT, cx);
            assert!(this.ai_chat_focus, "欄に焦点が移らない");
            this.agent_panel_click(ui::agentpanel::id::NEW, cx);
            assert!(this.ai_chat_log.is_empty(), "新しい会話でやりとりが消えない");
            // 宛先が決まっていなければ、送りは断って状態を言う
            this.ai_chat_in = Editor::new("直して");
            this.agent_panel_click(ui::agentpanel::id::SEND, cx);
            // この機械の宛先の一覧で答えが変わる(宛先「Claude Code」なら、
            // officework-mcp が無い試験の環境では Failed と言って止まる)
            assert!(
                this.ai_busy || matches!(this.agent_state, AgentState::Unset | AgentState::Failed),
                "送りが何も起こさない"
            );
        });
    }
}
