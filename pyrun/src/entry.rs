//! Where a binder's macros live and how they are found (stage 1 of
//! docs/design/python-macro.ja.adoc).
//!
//! A macro is an **entry point** of one of three groups:
//!
//! * `officework.plugins` — picked from a list and run
//! * `officework.ribbon`  — run, and also shown as a ribbon button
//! * `officework.funcs`   — called from a cell as `=name(...)`
//!
//! Entries are read without running Python, from two places:
//!
//! 1. the binder's `pyproject.toml`, table `[project.entry-points."officework.*"]`
//!    (the same result as `pip install -e .`, without needing pip)
//! 2. `*.dist-info/entry_points.txt` of the Python environment in use
//!    (the binder's `.venv`, then the user's `~/.config/aiseed-office/.venv`)
//!
//! The binder wins over an installed entry of the same group and name. When a
//! macro runs, the binder is put on `sys.path` (see [`run_script`]), so
//! `macros.x` imports without installing anything.
//!
//! The second half of this file writes: create, rename, copy and delete an
//! entry. Only the entry-points tables of `pyproject.toml` are edited; the rest
//! of the file (comments, order, spacing) is kept as it was.

use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Key, Table, TableLike};

pub const PLUGINS: &str = "officework.plugins";
pub const RIBBON: &str = "officework.ribbon";
pub const FUNCS: &str = "officework.funcs";
pub const GROUPS: [&str; 3] = [PLUGINS, RIBBON, FUNCS];

/// The package folder that new macros are written into.
pub const PACKAGE: &str = "macros";

/// One macro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub group: String,
    /// The name shown in lists (and used in a cell for `officework.funcs`).
    pub name: String,
    /// The dotted module path, e.g. `macros.月末の集計`.
    pub module: String,
    /// The attribute in the module, e.g. `main`. Empty when the entry names
    /// only a module (the module is imported, nothing is called).
    pub attr: String,
    /// The `.py` file, when it can be resolved without running Python.
    pub file: Option<PathBuf>,
    /// True when the entry comes from the binder's pyproject.toml.
    pub binder: bool,
}

/// The result of a discovery. `errors` are messages the screen can show (a
/// broken pyproject.toml, a value that is not a string); discovery never panics.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub entries: Vec<Entry>,
    pub errors: Vec<String>,
}

impl Found {
    pub fn group<'a>(&'a self, group: &'a str) -> impl Iterator<Item = &'a Entry> + 'a {
        self.entries.iter().filter(move |e| e.group == group)
    }

    pub fn get(&self, group: &str, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.group == group && e.name == name)
    }
}

/// Splits `module:attr [extras]` into (module, attr).
fn parse_target(v: &str) -> Option<(String, String)> {
    let v = v.split('[').next().unwrap_or(v).trim();
    let (m, a) = match v.split_once(':') {
        Some((m, a)) => (m.trim(), a.trim()),
        None => (v, ""),
    };
    if m.is_empty() {
        return None;
    }
    Some((m.to_string(), a.to_string()))
}

fn pyproject_path(binder: &Path) -> PathBuf {
    binder.join("pyproject.toml")
}

/// The entries of the three groups in `<binder>/pyproject.toml`, in file order.
/// A missing file is not an error. The second value is a message when the file
/// cannot be used.
pub fn binder_entries(binder: &Path) -> (Vec<Entry>, Option<String>) {
    let path = pyproject_path(binder);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(e) => return (Vec::new(), Some(format!("{}: {e}", path.display()))),
    };
    let doc = match text.parse::<DocumentMut>() {
        Ok(d) => d,
        Err(e) => {
            return (
                Vec::new(),
                Some(format!("{} is not valid TOML: {}", path.display(), e.to_string().trim())),
            )
        }
    };
    let mut out = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for group in GROUPS {
        let Some(tbl) = group_table(&doc, group) else { continue };
        for (name, item) in tbl.iter() {
            let Some(v) = item.as_str() else {
                bad.push(format!("{group} \"{name}\": the value must be a string like \"module:function\""));
                continue;
            };
            let Some((module, attr)) = parse_target(v) else {
                bad.push(format!("{group} \"{name}\": \"{v}\" has no module"));
                continue;
            };
            let file = resolve_module(&module, &[binder.to_path_buf(), binder.join("src")]);
            out.push(Entry {
                group: group.to_string(),
                name: name.to_string(),
                module,
                attr,
                file,
                binder: true,
            });
        }
    }
    let err = (!bad.is_empty()).then(|| format!("{}: {}", path.display(), bad.join(" / ")));
    (out, err)
}

fn group_table<'a>(doc: &'a DocumentMut, group: &str) -> Option<&'a dyn TableLike> {
    doc.get("project")?.as_table_like()?.get("entry-points")?.as_table_like()?.get(group)?.as_table_like()
}

/// `a.b` → `<root>/a/b.py` or `<root>/a/b/__init__.py`, first root that has it.
pub fn resolve_module(module: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    let rel: PathBuf = module.split('.').collect();
    if module.is_empty() || module.split('.').any(|p| p.is_empty() || p == "..") {
        return None;
    }
    for r in roots {
        let f = r.join(&rel).with_extension("py");
        if f.is_file() {
            return Some(f);
        }
        let f = r.join(&rel).join("__init__.py");
        if f.is_file() {
            return Some(f);
        }
    }
    None
}

/// The `site-packages` folders of a venv (`lib/pythonX.Y/...` or `Lib/...`).
pub fn site_packages(venv: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let win = venv.join("Lib").join("site-packages");
    if win.is_dir() {
        v.push(win);
    }
    if let Ok(libs) = std::fs::read_dir(venv.join("lib")) {
        let mut libs: Vec<PathBuf> = libs.flatten().map(|e| e.path()).collect();
        libs.sort();
        for l in libs {
            let sp = l.join("site-packages");
            if sp.is_dir() {
                v.push(sp);
            }
        }
    }
    v
}

/// The entries of the three groups installed in a venv. The INI file is read
/// as text; no Python runs.
pub fn installed_entries(venv: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let sps = site_packages(venv);
    let mut roots = sps.clone();
    roots.extend(crate::editable_paths(venv));
    for sp in &sps {
        let Ok(rd) = std::fs::read_dir(sp) else { continue };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| x == "dist-info" || x == "egg-info")
            })
            .collect();
        dirs.sort();
        for d in dirs {
            let Ok(text) = std::fs::read_to_string(d.join("entry_points.txt")) else { continue };
            let mut group = String::new();
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if let Some(g) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                    group = g.trim().to_string();
                    continue;
                }
                if !GROUPS.contains(&group.as_str()) {
                    continue;
                }
                let Some((name, target)) = line.split_once('=') else { continue };
                let Some((module, attr)) = parse_target(target) else { continue };
                let file = resolve_module(&module, &roots);
                out.push(Entry {
                    group: group.clone(),
                    name: name.trim().to_string(),
                    module,
                    attr,
                    file,
                    binder: false,
                });
            }
        }
    }
    out
}

/// Finds the entries for a binder and the Python environments in use (first
/// wins). Never panics; problems go to `errors`.
pub fn discover(binder: Option<&Path>, venvs: &[PathBuf]) -> Found {
    let mut f = Found::default();
    if let Some(b) = binder {
        let (es, err) = binder_entries(b);
        f.entries = es;
        f.errors.extend(err);
    }
    for v in venvs {
        for e in installed_entries(v) {
            if f.get(&e.group, &e.name).is_none() {
                f.entries.push(e);
            }
        }
    }
    f
}

/// The venvs that are searched for a binder: its own `.venv`, then the user's.
pub fn venvs_for(binder: Option<&Path>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(b) = binder {
        let own = b.join(".venv");
        if own.is_dir() {
            v.push(own);
        }
    }
    let user = crate::venv_dir();
    if user.is_dir() {
        v.push(user);
    }
    v
}

/// Discovery for the folder the app has open, when the user trusted it
/// ([`crate::trusted_work_dir`]). An untrusted folder declares nothing.
pub fn discover_here() -> Found {
    discover_here_in(crate::trusted_work_dir().as_deref())
}

/// Discovery for a given binder with the venvs that go with it (the user's
/// venv is searched too).
pub fn discover_here_in(binder: Option<&Path>) -> Found {
    discover(binder, &venvs_for(binder))
}

/// What the lists and the watchers look at: (path, size, modified) of the
/// pyproject.toml, of every file a binder entry resolves to, and of the
/// site-packages folders (a package installed or removed changes their time).
/// When any of them changes, the lists must be built again.
pub fn shape(binder: Option<&Path>) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut paths = Vec::new();
    if let Some(b) = binder {
        paths.push(pyproject_path(b));
        let (es, _) = binder_entries(b);
        paths.extend(es.into_iter().filter_map(|e| e.file));
    }
    for v in venvs_for(binder) {
        paths.extend(site_packages(&v));
    }
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .filter_map(|p| {
            let md = std::fs::metadata(&p).ok()?;
            Some((p, md.len(), md.modified().ok()?))
        })
        .collect()
}

/// The Python text that runs one entry: the binder goes first on `sys.path`, the
/// module is imported, and `attr` is called with no arguments (nothing is called
/// when `attr` is empty). The contract is the one macros had before.
pub fn run_script(binder: Option<&Path>, module: &str, attr: &str) -> String {
    let mut s = String::from("import sys\n");
    if let Some(b) = binder {
        s.push_str(&format!("sys.path.insert(0, {:?})\n", b.to_string_lossy()));
    }
    s.push_str(&format!(
        "import importlib\nm = importlib.import_module({module:?})\n"
    ));
    if !attr.is_empty() {
        s.push_str(&format!("getattr(m, {attr:?})()\n"));
    }
    s
}

// ---- writing ----------------------------------------------------------------

/// A name that is safe as a list name and as a file name.
fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.trim() != name {
        return Err("the name is empty or has a space at either end".into());
    }
    if name.chars().count() > 80 {
        return Err("the name is too long".into());
    }
    if let Some(c) = name
        .chars()
        .find(|c| c.is_control() || "/\\:.[]=\"'#%*?<>|".contains(*c))
    {
        return Err(format!("the name cannot contain \"{c}\""));
    }
    Ok(())
}

/// The file name (without `.py`) a name is stored under: spaces become `_`.
fn stem_of(name: &str) -> String {
    name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect()
}

fn is_identifier(s: &str) -> bool {
    let mut it = s.chars();
    match it.next() {
        Some(c) if c.is_alphabetic() || c == '_' => {}
        _ => return false,
    }
    it.all(|c| c.is_alphanumeric() || c == '_')
}

fn check_group(group: &str) -> Result<(), String> {
    GROUPS.contains(&group).then_some(()).ok_or_else(|| format!("unknown group {group}"))
}

/// The text of a new macro.
pub fn template(group: &str, name: &str) -> String {
    if group == FUNCS {
        format!(
            "# {name}: a function that a cell calls as ={name}(A1).\n\
             # It is computed again when this file is saved.\n\
             \n\
             def {name}(x):\n\
             \x20   return x * 2\n"
        )
    } else {
        format!(
            "# {name}: a macro of this folder. main() runs when the macro is run.\n\
             from officework.app import sheet as xw\n\
             \n\
             \n\
             def main():\n\
             \x20   book = xw.Book.attach()  # the book that is open now\n\
             \x20   print(\"{name}\")\n"
        )
    }
}

fn project_name(binder: &Path) -> String {
    let raw = binder.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ascii: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let t = ascii.trim_matches(|c| c == '-' || c == '_').to_string();
    if t.is_empty() || t.chars().all(|c| c == '-' || c == '_') {
        "officework-macros".into()
    } else {
        t
    }
}

fn load(binder: &Path) -> Result<(DocumentMut, String), String> {
    let path = pyproject_path(binder);
    match std::fs::read_to_string(&path) {
        Ok(t) => {
            let d = t
                .parse::<DocumentMut>()
                .map_err(|e| format!("{} is not valid TOML: {}", path.display(), e.to_string().trim()))?;
            Ok((d, t))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let t = format!("[project]\nname = \"{}\"\nversion = \"0.1.0\"\n", project_name(binder));
            let d = t.parse::<DocumentMut>().map_err(|e| e.to_string())?;
            Ok((d, String::new()))
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Saves through a temporary file so that a failure never leaves half a file.
fn save(binder: &Path, doc: &DocumentMut) -> Result<(), String> {
    let path = pyproject_path(binder);
    let tmp = binder.join(".pyproject.toml.officework-tmp");
    std::fs::write(&tmp, doc.to_string()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// The mutable table of a group, created when `create` is set. Parents that are
/// created are implicit, so the file shows only `[project.entry-points."…"]`.
fn group_table_mut<'a>(
    doc: &'a mut DocumentMut,
    group: &str,
    create: bool,
) -> Result<Option<&'a mut dyn TableLike>, String> {
    if create && doc.get("project").is_none() {
        doc.insert("project", Item::Table(Table::new()));
    }
    let Some(project) = doc.get_mut("project") else { return Ok(None) };
    let project = project.as_table_like_mut().ok_or("[project] is not a table")?;
    if create && project.get("entry-points").is_none() {
        let mut t = Table::new();
        t.set_implicit(true);
        project.insert("entry-points", Item::Table(t));
    }
    let Some(eps) = project.get_mut("entry-points") else { return Ok(None) };
    let eps = eps.as_table_like_mut().ok_or("entry-points is not a table")?;
    if create && eps.get(group).is_none() {
        eps.insert(group, Item::Table(Table::new()));
    }
    let Some(g) = eps.get_mut(group) else { return Ok(None) };
    Ok(Some(g.as_table_like_mut().ok_or_else(|| format!("{group} is not a table"))?))
}

/// Creates a macro: the `.py` from a template (or from `source`), the package
/// folder, `pyproject.toml` when absent, and one line in the group's table.
/// Refuses when the name or the file already exists.
pub fn add_entry(
    binder: &Path,
    group: &str,
    name: &str,
    source: Option<&str>,
) -> Result<Entry, String> {
    add_entry_at(binder, group, name, source, false)
}

/// Like [`add_entry`] for a script that runs from top to bottom (the entry
/// names only the module, no function). A document macro of writer is such a
/// script: `d` is a global of it.
pub fn add_script_entry(binder: &Path, group: &str, name: &str, source: &str) -> Result<Entry, String> {
    add_entry_at(binder, group, name, Some(source), true)
}

fn add_entry_at(
    binder: &Path,
    group: &str,
    name: &str,
    source: Option<&str>,
    top_level: bool,
) -> Result<Entry, String> {
    check_group(group)?;
    check_name(name)?;
    if group == FUNCS && !is_identifier(name) {
        return Err("a function name uses letters, digits and _ and does not start with a digit".into());
    }
    let (mut doc, orig) = load(binder)?;
    if let Some(t) = group_table_mut(&mut doc, group, false)? {
        if t.contains_key(name) {
            return Err(format!("\"{name}\" already exists"));
        }
    }
    let stem = stem_of(name);
    let module = format!("{PACKAGE}.{stem}");
    let attr = if top_level {
        String::new()
    } else if group == FUNCS {
        name.to_string()
    } else {
        "main".to_string()
    };
    let pkg = binder.join(PACKAGE);
    let file = pkg.join(format!("{stem}.py"));
    if file.exists() {
        return Err(format!("{} already exists", file.display()));
    }
    let text = source.map(str::to_string).unwrap_or_else(|| template(group, name));
    // Insert the line first: when the table cannot take it, nothing was written.
    let t = group_table_mut(&mut doc, group, true)?.ok_or("cannot create the table")?;
    let fresh = t.is_empty();
    let target = if attr.is_empty() { module.clone() } else { format!("{module}:{attr}") };
    t.insert(name, toml_edit::value(target));
    if fresh {
        if let Some(tab) = doc
            .get_mut("project")
            .and_then(|p| p.get_mut("entry-points"))
            .and_then(|e| e.get_mut(group))
            .and_then(|g| g.as_table_mut())
        {
            // A blank line before a new table header, unless the file is empty.
            if !orig.is_empty() && !orig.ends_with("\n\n") {
                tab.decor_mut().set_prefix("\n");
            }
        }
    }
    let mut made_init = false;
    std::fs::create_dir_all(&pkg).map_err(|e| format!("{}: {e}", pkg.display()))?;
    let init = pkg.join("__init__.py");
    if !init.exists() {
        std::fs::write(&init, "").map_err(|e| format!("{}: {e}", init.display()))?;
        made_init = true;
    }
    if let Err(e) = std::fs::write(&file, &text) {
        if made_init {
            let _ = std::fs::remove_file(&init);
        }
        return Err(format!("{}: {e}", file.display()));
    }
    if let Err(e) = save(binder, &doc) {
        let _ = std::fs::remove_file(&file);
        if made_init {
            let _ = std::fs::remove_file(&init);
        }
        return Err(e);
    }
    Ok(Entry {
        group: group.into(),
        name: name.into(),
        module,
        attr,
        file: Some(file),
        binder: true,
    })
}

/// Renames the key of a table entry in place (order, comments and the value are
/// kept; `new_value` replaces the value).
fn rename_key(
    t: &mut dyn TableLike,
    old: &str,
    new: &str,
    new_value: Option<String>,
) -> Result<(), String> {
    if old != new && t.contains_key(new) {
        return Err(format!("\"{new}\" already exists"));
    }
    let all: Vec<(Key, Item)> = t.iter().map(|(k, v)| (t.key(k).cloned().unwrap_or_else(|| Key::new(k)), v.clone())).collect();
    if !all.iter().any(|(k, _)| k.get() == old) {
        return Err(format!("\"{old}\" does not exist"));
    }
    t.clear();
    for (k, mut item) in all {
        let mut key = k.clone();
        if k.get() == old {
            key = Key::new(new).with_leaf_decor(k.leaf_decor().clone());
            if let Some(v) = &new_value {
                let decor = item.as_value().map(|x| x.decor().clone());
                item = toml_edit::value(v.clone());
                if let (Some(d), Some(x)) = (decor, item.as_value_mut()) {
                    *x.decor_mut() = d;
                }
            }
        }
        t.entry_format(&key).or_insert(item);
    }
    Ok(())
}

fn entry_of(doc: &DocumentMut, binder: &Path, group: &str, name: &str) -> Result<Entry, String> {
    let v = group_table(doc, group)
        .and_then(|t| t.get(name))
        .and_then(|i| i.as_str())
        .ok_or_else(|| format!("\"{name}\" is not in {group} of {}", pyproject_path(binder).display()))?;
    let (module, attr) = parse_target(v).ok_or_else(|| format!("\"{v}\" has no module"))?;
    let file = resolve_module(&module, &[binder.to_path_buf(), binder.join("src")]);
    Ok(Entry { group: group.into(), name: name.into(), module, attr, file, binder: true })
}

/// How many entries of the whole file use a module.
fn uses_of(doc: &DocumentMut, module: &str) -> usize {
    GROUPS
        .iter()
        .filter_map(|g| group_table(doc, g))
        .flat_map(|t| t.iter().filter_map(|(_, v)| v.as_str().and_then(parse_target)).collect::<Vec<_>>())
        .filter(|(m, _)| m == module)
        .count()
}

/// True when the file is a macro of this binder's package folder.
fn in_package(binder: &Path, file: &Path) -> bool {
    file.starts_with(binder.join(PACKAGE))
        && file.file_name().is_some_and(|n| n != "__init__.py")
}

/// Renames an entry. When its file is in the package folder and no other entry
/// uses it, the file is renamed too (and the function, for `officework.funcs`).
pub fn rename_entry(binder: &Path, group: &str, old: &str, new: &str) -> Result<Entry, String> {
    check_group(group)?;
    check_name(new)?;
    if group == FUNCS && !is_identifier(new) {
        return Err("a function name uses letters, digits and _ and does not start with a digit".into());
    }
    let (mut doc, _) = load(binder)?;
    let e = entry_of(&doc, binder, group, old)?;
    let own_file = e.file.clone().filter(|f| in_package(binder, f) && uses_of(&doc, &e.module) == 1);
    let (module, attr, file) = match &own_file {
        Some(f) => {
            let stem = stem_of(new);
            let to = f.with_file_name(format!("{stem}.py"));
            if to != *f && to.exists() {
                return Err(format!("{} already exists", to.display()));
            }
            (format!("{PACKAGE}.{stem}"), if group == FUNCS { new.to_string() } else { e.attr.clone() }, Some(to))
        }
        None => (e.module.clone(), e.attr.clone(), e.file.clone()),
    };
    let value = format!("{module}:{attr}");
    let t = group_table_mut(&mut doc, group, false)?.ok_or("the table is missing")?;
    rename_key(t, old, new, Some(value))?;
    if let (Some(from), Some(to)) = (&own_file, &file) {
        if from != to {
            std::fs::rename(from, to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
        if group == FUNCS && old != new {
            if let Ok(src) = std::fs::read_to_string(to) {
                let swapped = src.replace(&format!("def {old}("), &format!("def {new}("));
                if swapped != src {
                    let _ = std::fs::write(to, swapped);
                }
            }
        }
    }
    if let Err(e) = save(binder, &doc) {
        if let (Some(from), Some(to)) = (&own_file, &file) {
            if from != to {
                let _ = std::fs::rename(to, from);
            }
        }
        return Err(e);
    }
    Ok(Entry { group: group.into(), name: new.into(), module, attr, file, binder: true })
}

/// Copies an entry: the `.py` is copied under the new name and a new line is
/// added to the table (the original stays as it is).
pub fn copy_entry(binder: &Path, group: &str, from: &str, to: &str) -> Result<Entry, String> {
    check_group(group)?;
    let (doc, _) = load(binder)?;
    let e = entry_of(&doc, binder, group, from)?;
    let src = match &e.file {
        Some(f) => std::fs::read_to_string(f).map_err(|er| format!("{}: {er}", f.display()))?,
        None => return Err(format!("the file of \"{from}\" was not found")),
    };
    let text = if group == FUNCS { src.replace(&format!("def {from}("), &format!("def {to}(")) } else { src };
    add_entry(binder, group, to, Some(&text))
}

/// Deletes an entry. The file is deleted too when it is in the package folder and
/// no other entry uses it. An empty table is removed with its last line.
pub fn delete_entry(binder: &Path, group: &str, name: &str) -> Result<(), String> {
    check_group(group)?;
    let (mut doc, _) = load(binder)?;
    let e = entry_of(&doc, binder, group, name)?;
    let others = uses_of(&doc, &e.module) > 1;
    {
        let t = group_table_mut(&mut doc, group, false)?.ok_or("the table is missing")?;
        t.remove(name);
        let empty = t.is_empty();
        if empty {
            if let Some(eps) = doc
                .get_mut("project")
                .and_then(|p| p.as_table_like_mut())
                .and_then(|p| p.get_mut("entry-points"))
                .and_then(|e| e.as_table_like_mut())
            {
                eps.remove(group);
            }
        }
    }
    save(binder, &doc)?;
    if let Some(f) = &e.file {
        if !others && in_package(binder, f) {
            let _ = std::fs::remove_file(f);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pyrun-entry-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const PERSON: &str = "# my project\n[build-system]\nrequires = [\"setuptools\"]  # tools\n\n[project]\nname = \"mine\"\nversion = \"1.2.3\"\ndependencies = [\"polars\"]\n\n[tool.black]\nline-length = 100\n";

    #[test]
    fn reads_japanese_names_from_a_binder_pyproject() {
        let b = tmp("read");
        std::fs::create_dir_all(b.join("macros")).unwrap();
        std::fs::write(b.join("macros/計算.py"), "def 倍(x):\n    return x * 2\n").unwrap();
        std::fs::write(
            b.join("pyproject.toml"),
            "[project]\nname = \"x\"\n\n[project.entry-points.\"officework.funcs\"]\n\"倍\" = \"macros.計算:倍\"\n\n[project.entry-points.\"officework.plugins\"]\n\"月末の集計\" = \"macros.月末の集計:main\"\n\n[project.entry-points.\"other.group\"]\nz = \"a:b\"\n",
        )
        .unwrap();
        let f = discover(Some(&b), &[]);
        assert!(f.errors.is_empty(), "{:?}", f.errors);
        assert_eq!(f.entries.len(), 2);
        let e = f.get(FUNCS, "倍").unwrap();
        assert_eq!((e.module.as_str(), e.attr.as_str()), ("macros.計算", "倍"));
        assert_eq!(e.file.as_deref(), Some(b.join("macros/計算.py").as_path()));
        assert!(e.binder);
        // The plugin file is not there yet: the entry is listed, the file is None
        assert_eq!(f.get(PLUGINS, "月末の集計").unwrap().file, None);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn a_missing_pyproject_gives_nothing_and_no_error() {
        let b = tmp("none");
        let f = discover(Some(&b), &[]);
        assert!(f.entries.is_empty() && f.errors.is_empty());
        let f = discover(None, &[]);
        assert!(f.entries.is_empty() && f.errors.is_empty());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn a_broken_pyproject_is_an_error_for_the_screen_not_a_panic() {
        let b = tmp("broken");
        std::fs::write(b.join("pyproject.toml"), "[project\nname = ").unwrap();
        let f = discover(Some(&b), &[]);
        assert!(f.entries.is_empty());
        assert_eq!(f.errors.len(), 1);
        assert!(f.errors[0].contains("pyproject.toml"), "{:?}", f.errors);
        // And the writers refuse instead of overwriting it
        assert!(add_entry(&b, PLUGINS, "a", None).is_err());
        assert_eq!(std::fs::read_to_string(b.join("pyproject.toml")).unwrap(), "[project\nname = ");
        // A value that is not a string is reported, the others are kept
        std::fs::write(
            b.join("pyproject.toml"),
            "[project.entry-points.\"officework.plugins\"]\na = 3\nb = \"m:f\"\n",
        )
        .unwrap();
        let f = discover(Some(&b), &[]);
        assert_eq!(f.entries.len(), 1);
        assert_eq!(f.errors.len(), 1);
        let _ = std::fs::remove_dir_all(&b);
    }

    fn fake_venv(root: &Path, dist: &str, ini: &str, files: &[(&str, &str)]) -> PathBuf {
        let sp = root.join(".venv/lib/python3.99/site-packages");
        std::fs::create_dir_all(sp.join(format!("{dist}.dist-info"))).unwrap();
        std::fs::write(sp.join(format!("{dist}.dist-info/entry_points.txt")), ini).unwrap();
        for (p, t) in files {
            std::fs::create_dir_all(sp.join(p).parent().unwrap()).unwrap();
            std::fs::write(sp.join(p), t).unwrap();
        }
        root.join(".venv")
    }

    #[test]
    fn reads_installed_entry_points_and_the_binder_wins() {
        let b = tmp("inst");
        let venv = fake_venv(
            &b,
            "会社の様式-1.0",
            "[console_scripts]\nx = a:b\n\n[officework.funcs]\n倍 = 会社の様式.計算:倍\n税 = 会社の様式.計算:税 [extra]\n\n[officework.ribbon]\n請求書を作る = 会社の様式.帳票:請求書\n",
            &[("会社の様式/計算.py", "def 倍(x): return x*2\n")],
        );
        std::fs::write(
            b.join("pyproject.toml"),
            "[project.entry-points.\"officework.funcs\"]\n\"倍\" = \"macros.mine:倍\"\n",
        )
        .unwrap();
        let f = discover(Some(&b), &[venv]);
        assert_eq!(f.group(FUNCS).count(), 2, "{:?}", f.entries);
        let own = f.get(FUNCS, "倍").unwrap();
        assert!(own.binder, "the binder must win over the installed 倍");
        assert_eq!(own.module, "macros.mine");
        let tax = f.get(FUNCS, "税").unwrap();
        assert_eq!((tax.module.as_str(), tax.attr.as_str()), ("会社の様式.計算", "税"));
        assert!(!tax.binder);
        assert!(tax.file.as_ref().is_some_and(|p| p.ends_with("会社の様式/計算.py")));
        assert!(f.get(RIBBON, "請求書を作る").is_some());
        assert!(f.get("console_scripts", "x").is_none());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn an_editable_install_resolves_through_its_pth() {
        let b = tmp("edit");
        let src = b.join("elsewhere");
        std::fs::create_dir_all(src.join("pkg")).unwrap();
        std::fs::write(src.join("pkg/m.py"), "def f(): pass\n").unwrap();
        let venv = fake_venv(&b, "pkg-1", "[officework.plugins]\nお知らせ = pkg.m:f\n", &[]);
        std::fs::write(
            venv.join("lib/python3.99/site-packages/__editable__.pth"),
            format!("{}\n", src.display()),
        )
        .unwrap();
        let f = discover(None, &[venv]);
        let e = f.get(PLUGINS, "お知らせ").unwrap();
        assert_eq!(e.file.as_deref(), Some(src.join("pkg/m.py").as_path()));
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn add_creates_pyproject_package_and_file() {
        let b = tmp("add");
        let e = add_entry(&b, PLUGINS, "月末の集計", None).unwrap();
        assert_eq!((e.module.as_str(), e.attr.as_str()), ("macros.月末の集計", "main"));
        assert!(b.join("macros/__init__.py").is_file());
        assert!(std::fs::read_to_string(b.join("macros/月末の集計.py")).unwrap().contains("def main"));
        let toml = std::fs::read_to_string(b.join("pyproject.toml")).unwrap();
        assert!(toml.contains("[project]") && toml.contains("version = \"0.1.0\""), "{toml}");
        assert!(toml.contains("[project.entry-points.\"officework.plugins\"]"), "{toml}");
        assert!(!toml.contains("[project.entry-points]"), "{toml}");
        add_entry(&b, FUNCS, "倍", None).unwrap();
        let f = discover(Some(&b), &[]);
        assert!(f.errors.is_empty(), "{:?}", f.errors);
        assert_eq!(f.group(PLUGINS).count(), 1);
        assert_eq!(f.group(FUNCS).count(), 1);
        assert!(f.entries.iter().all(|e| e.file.is_some()));
        // Duplicates, unsafe names and non-identifier function names are refused
        assert!(add_entry(&b, PLUGINS, "月末の集計", None).is_err());
        assert!(add_entry(&b, PLUGINS, "../x", None).is_err());
        assert!(add_entry(&b, FUNCS, "my func", None).is_err());
        assert!(add_entry(&b, "other.group", "a", None).is_err());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn editing_a_hand_written_pyproject_changes_only_the_entry_tables() {
        let b = tmp("person");
        std::fs::write(b.join("pyproject.toml"), PERSON).unwrap();
        add_entry(&b, PLUGINS, "集計", None).unwrap();
        let after = std::fs::read_to_string(b.join("pyproject.toml")).unwrap();
        // toml_edit puts the new table right after [project]; every original line stays
        let mut rest = after.as_str();
        for l in PERSON.lines().filter(|l| !l.is_empty()) {
            let i = rest.find(l).unwrap_or_else(|| panic!("line lost: {l}\n{after}"));
            rest = &rest[i + l.len()..];
        }
        assert!(after.contains("[project.entry-points.\"officework.plugins\"]\n\"集計\""), "{after}");
        add_entry(&b, PLUGINS, "二つ目", None).unwrap();
        let after2 = std::fs::read_to_string(b.join("pyproject.toml")).unwrap();
        assert!(after2.contains("\"集計\" = \"macros.集計:main\"\n\"二つ目\""), "{after2}");
        delete_entry(&b, PLUGINS, "二つ目").unwrap();
        delete_entry(&b, PLUGINS, "集計").unwrap();
        let end = std::fs::read_to_string(b.join("pyproject.toml")).unwrap();
        assert_eq!(end.trim_end(), PERSON.trim_end(), "deleting the last entry must leave the person's file:\n{end}");
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn a_pyproject_without_a_trailing_newline_and_with_other_groups() {
        let b = tmp("nonl");
        let text = "[project]\nname = \"x\"\n\n[project.entry-points.\"officework.funcs\"]\n# keep\n\"倍\" = \"macros.a:倍\"  # twice\n\n[project.scripts]\nx = \"m:f\"";
        std::fs::write(b.join("pyproject.toml"), text).unwrap();
        add_entry(&b, FUNCS, "三", None).unwrap();
        let after = std::fs::read_to_string(b.join("pyproject.toml")).unwrap();
        assert!(after.contains("# keep\n\"倍\" = \"macros.a:倍\"  # twice\n"), "{after}");
        assert!(after.contains("[project.scripts]\nx = \"m:f\""), "{after}");
        let f = discover(Some(&b), &[]);
        assert!(f.errors.is_empty(), "{:?}\n{after}", f.errors);
        assert_eq!(f.group(FUNCS).count(), 2);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn rename_moves_the_file_and_keeps_order_and_comments() {
        let b = tmp("ren");
        let text = "[project]\nname = \"x\"\n\n[project.entry-points.\"officework.plugins\"]\n# first\n\"あ\" = \"macros.あ:main\"\n# second\n\"い\" = \"macros.い:main\"  # note\n";
        std::fs::write(b.join("pyproject.toml"), text).unwrap();
        std::fs::create_dir_all(b.join("macros")).unwrap();
        std::fs::write(b.join("macros/あ.py"), "def main(): pass\n").unwrap();
        std::fs::write(b.join("macros/い.py"), "def main(): pass\n").unwrap();
        let e = rename_entry(&b, PLUGINS, "あ", "うえ").unwrap();
        assert_eq!(e.module, "macros.うえ");
        assert!(b.join("macros/うえ.py").is_file() && !b.join("macros/あ.py").exists());
        let after = std::fs::read_to_string(b.join("pyproject.toml")).unwrap();
        assert_eq!(
            after,
            "[project]\nname = \"x\"\n\n[project.entry-points.\"officework.plugins\"]\n# first\n\"うえ\" = \"macros.うえ:main\"\n# second\n\"い\" = \"macros.い:main\"  # note\n"
        );
        assert!(rename_entry(&b, PLUGINS, "うえ", "い").is_err(), "the name is taken");
        assert!(rename_entry(&b, PLUGINS, "none", "x").is_err());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn renaming_a_function_renames_its_def() {
        let b = tmp("renf");
        add_entry(&b, FUNCS, "倍", None).unwrap();
        let e = rename_entry(&b, FUNCS, "倍", "二倍").unwrap();
        assert_eq!((e.module.as_str(), e.attr.as_str()), ("macros.二倍", "二倍"));
        let src = std::fs::read_to_string(b.join("macros/二倍.py")).unwrap();
        assert!(src.contains("def 二倍(x)") && !src.contains("def 倍("), "{src}");
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn copy_keeps_the_original_and_delete_removes_only_its_own_file() {
        let b = tmp("copy");
        add_entry(&b, PLUGINS, "元", Some("def main():\n    print(1)\n")).unwrap();
        let c = copy_entry(&b, PLUGINS, "元", "写し").unwrap();
        assert_eq!(std::fs::read_to_string(c.file.unwrap()).unwrap(), "def main():\n    print(1)\n");
        assert!(b.join("macros/元.py").is_file());
        delete_entry(&b, PLUGINS, "元").unwrap();
        assert!(!b.join("macros/元.py").exists() && b.join("macros/写し.py").is_file());
        // A file shared by two entries stays until the last one goes
        let t = std::fs::read_to_string(b.join("pyproject.toml")).unwrap()
            + "\n[project.entry-points.\"officework.ribbon\"]\n\"同じ\" = \"macros.写し:main\"\n";
        std::fs::write(b.join("pyproject.toml"), t).unwrap();
        delete_entry(&b, PLUGINS, "写し").unwrap();
        assert!(b.join("macros/写し.py").is_file(), "still used by the ribbon entry");
        delete_entry(&b, RIBBON, "同じ").unwrap();
        assert!(!b.join("macros/写し.py").exists());
        assert!(delete_entry(&b, RIBBON, "同じ").is_err());
        // A file outside the package folder is never deleted
        std::fs::write(b.join("mine.py"), "def main(): pass\n").unwrap();
        std::fs::write(
            b.join("pyproject.toml"),
            "[project.entry-points.\"officework.plugins\"]\nk = \"mine:main\"\n",
        )
        .unwrap();
        delete_entry(&b, PLUGINS, "k").unwrap();
        assert!(b.join("mine.py").is_file());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn run_script_puts_the_binder_first_and_calls_the_attribute() {
        let s = run_script(Some(Path::new("/w/綴り")), "macros.x", "main");
        assert!(s.contains("sys.path.insert(0, \"/w/綴り\")"));
        assert!(s.contains("import_module(\"macros.x\")") && s.contains("getattr(m, \"main\")()"));
        assert!(!run_script(None, "m", "").contains("getattr"));
    }

    #[test]
    fn discover_here_reads_a_binder_only_once_it_is_trusted() {
        let _g = crate::WORKDIR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = tmp("here");
        std::fs::write(
            b.join("pyproject.toml"),
            "[project.entry-points.\"officework.funcs\"]\nF = \"macros.x:F\"\n",
        )
        .unwrap();
        crate::set_work_dir(Some(b.clone()));
        assert!(discover_here().get(FUNCS, "F").is_none(), "an untrusted folder declared a function");
        crate::trust::trust_in_memory(&b);
        assert!(discover_here().get(FUNCS, "F").is_some(), "a trusted folder declared nothing");
        crate::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&b);
    }
}
