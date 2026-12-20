//! writer の Python の裏方(main.rs から純移動 2026-08-08。部屋割りの4歩目)。
//! Python を探す・マクロの置き場。
//! 探す・置き場は 2026-08-12 に pyrun へ(calc と同じ物を使う)。

/// Python の探し方(calc と同じ — 正は pyrun)。JO_PYTHON > .venv > python3。
/// 前はここに写しがあり、**実行ファイルから遡って .venv を探す直し
/// (2026-08-07)が入っていなかった** — 写経のずれの実物。共有で自然に直る
pub(crate) use pyrun::find_python;

/// The binder as code: the folder whose macros are in use, which is the open
/// folder once the user trusted it. None while no folder is known (an unsaved
/// document) or while the folder is not trusted.
pub(crate) fn binder() -> Option<std::path::PathBuf> {
    pyrun::trusted_work_dir().filter(|d| d.is_dir())
}

/// The binder as data: the open folder, trusted or not. A macro the user pressed
/// writes its files there, and the sandbox shows it.
pub(crate) fn data_dir() -> Option<std::path::PathBuf> {
    pyrun::work_dir().filter(|d| d.is_dir())
}

/// What the status line says when there is no binder to use: the macros of the
/// open folder are stopped, or no folder is known yet.
pub(crate) fn no_binder_message() -> String {
    if pyrun::stopped_work_dir().is_some() {
        ui::t!("macros_folder_stopped").to_string()
    } else {
        ui::t!("macros_save_document_first").to_string()
    }
}

/// What formulas are laid out with right now (the text shown in the status bar).
/// **Fixed to typst in the engine.** The owner decided this on 2026-09-02; before that
/// it was TeX or matplotlib in Python.
pub(crate) fn suushiki_no_kumi_kata() -> String {
    "typst".into()
}

/// **数式を組む。** 打った LaTeX をエンジン(typst + mitex)に渡し、絵と
/// 寸法(mm)をもらう。Python は使わない。`font` は文書の書体の名前で、
/// 数式の中の日本語をその書体で出すために渡す。
/// 組めなければ**理由をそのまま**返す(黙って何も起きない、をしない)。
pub(crate) fn kumu_suushiki(tex: &str, size_pt: f32, font: Option<&str>) -> Result<(Vec<u8>, f32, f32), String> {
    let bytes = typeset::font::for_document(font)
        .ok()
        .and_then(|(f, _)| typeset::font::load(f).ok());
    let k = typeset::math::kumu(tex, size_pt, bytes.as_deref())?;
    Ok((k.png, k.w_mm, k.h_mm))
}

impl crate::Writer {
    /// The notice "the macros of this folder are stopped": the folder to show it
    /// for, unless the user closed it for this folder in this window. A closed
    /// notice comes back when a new macro was refused after the close.
    pub(crate) fn folder_notice(&self) -> Option<std::path::PathBuf> {
        let d = pyrun::stopped_work_dir()?;
        match &self.folder_notice_closed {
            Some((c, n)) if *c == d && *n == pyrun::refusals() => None,
            _ => Some(d),
        }
    }

    /// The close mark of the notice.
    pub(crate) fn close_folder_notice(&mut self) {
        self.folder_notice_closed = pyrun::stopped_work_dir().map(|d| (d, pyrun::refusals()));
    }

    /// The button of the notice: trusts the open folder and makes the lists
    /// follow at once (the ribbon buttons, the dialog).
    pub(crate) fn trust_open_folder(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(d) = pyrun::stopped_work_dir() else { return };
        match pyrun::trust::trust(&d) {
            Ok(()) => {
                self.status = ui::tf!("folder_trusted", d.display().to_string()).into();
                ui::ribbon::refresh_user_cmds();
                if let Some(dlg) = self.macro_dlg.as_mut() {
                    dlg.reload_from(binder());
                }
            }
            Err(e) => self.status = e.into(),
        }
        cx.notify();
    }

    /// Opens the macros dialog (View > Macros), on the macro `select` when
    /// that name is given. The functions list is not shown in writer (the
    /// custom functions are cells' functions). Works on a document that is only
    /// shown, and on an .adoc in the code view: a macro there may run, and what
    /// it would change in the document is refused by the usual rule.
    pub(crate) fn open_macros(&mut self, select: Option<&str>) {
        self.ensure_binder();
        let mut d = ui::macrodlg::MacroDialog::open(false, binder());
        if let Some(name) = select.filter(|n| !n.is_empty()) {
            if let Some(i) = d.items.iter().position(|i| i.name == name) {
                d.sel = Some(i);
            }
        }
        self.macro_dlg = Some(d);
        self.open_list = None;
        self.menu_at = None;
    }

    /// A document opened by its path and no folder opened: its own folder is the binder
    pub(crate) fn ensure_binder(&self) {
        if data_dir().is_none() {
            // A working copy of a server folder never makes its folder the binder: its Python
            // is not run
            if let Some(dir) = self.path.as_ref().filter(|p| !ui::sftp::is_cached(p)).and_then(|p| p.parent()).filter(|d| d.is_dir()) {
                pyrun::set_work_dir(Some(dir.to_path_buf()));
            }
        }
    }

    /// Runs the entry `name` of a group of the binder (the ribbon buttons come here).
    pub(crate) fn run_macro_named(&mut self, group: &str, name: &str, cx: &mut gpui::Context<Self>) {
        self.ensure_binder();
        self.flush_target();
        match pyrun::entry::discover_here().get(group, name).cloned() {
            Some(e) => self.run_macro_entry(e.module, e.attr, name.to_string(), None, cx),
            None => {
                self.status = match binder() {
                    Some(b) => ui::tf!("there_no_py_files", name, b.display().to_string()).into(),
                    None => no_binder_message().into(),
                }
            }
        }
    }

    /// One press or key of the dialog.
    pub(crate) fn macro_act(&mut self, a: ui::macrodlg::Act, cx: &mut gpui::Context<Self>) {
        let fx = self.macro_dlg.as_mut().map(|d| d.act(a)).unwrap_or_default();
        self.macro_effects(fx, cx);
    }

    /// `md:…` of the API's `press`: a part of the dialog by name (checks only)
    pub(crate) fn macro_drive(&mut self, id: &str, cx: &mut gpui::Context<Self>) {
        let Some(d) = self.macro_dlg.as_mut() else {
            self.status = "the macros dialog is not open".into();
            return;
        };
        match ui::macrodlg::drive(d, id) {
            Ok(fx) => self.macro_effects(fx, cx),
            Err(e) => self.status = e.into(),
        }
    }

    pub(crate) fn macro_key_escape(&mut self, cx: &mut gpui::Context<Self>) {
        let fx = self.macro_dlg.as_mut().map(|d| d.escape()).unwrap_or_default();
        self.macro_effects(fx, cx);
    }

    /// Does what the dialog asked of the application.
    pub(crate) fn macro_effects(&mut self, fx: Vec<ui::macrodlg::Eff>, cx: &mut gpui::Context<Self>) {
        use ui::macrodlg::Eff;
        for e in fx {
            match e {
                Eff::Close => self.macro_dlg = None,
                Eff::Status(s) => self.status = s.into(),
                Eff::Saved => {
                    ui::ribbon::refresh_user_cmds();
                }
                Eff::Run { entry, debug } => self.run_macro_file(*entry, Some(debug), cx),
            }
        }
    }
}
