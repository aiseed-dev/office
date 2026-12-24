//! 台帳テンプレ集を作る(N個のブック路線の実証)。
//!
//!   cargo run -p sheet --example gen_templates
//!
//! 帳票+関数(=PY の UDF)+運用を xlsx に詰めて templates/ に吐く。
//! 手続きはブックに載せない(2026-08-08 発注者確定: ファイルを実行の
//! 起点にしない)— macros/ の .py と pyproject.toml として吐く(使い方は README)。
//! テンプレートは生成物 — 直すのはこのファイル。

use book::{Borders, Validation};
use book::{Book, Cell, Pos};
use book::calc::recalc;

fn header(s: &mut book::Sheet, cols: &[(&str, f32)]) {
    for (i, (name, w)) in cols.iter().enumerate() {
        let mut c = Cell::input(name);
        c.fmt.bold = true;
        c.fmt.fill = Some("D5E8DC".into());
        c.fmt.borders = Borders::ALL;
        s.set(Pos::new(0, i as u32), c);
        s.set_col_xlsx(i as u32, *w, &book::ColBasis::default());
    }
}

fn save(book: &Book, path: &str) {
    let f = std::fs::File::create(path).expect("開けない");
    sheet::xlsx::write(book, std::io::BufWriter::new(f)).expect("書けない");
    println!("書いた: {path}");
}

fn inquiries() -> Book {
    let mut b = Book::new();
    let s = &mut b.sheets[0];
    s.name = "台帳".into();
    header(s, &[
        ("受信", 18.0), ("名前", 14.0), ("連絡先", 22.0),
        ("用件", 44.0), ("状態", 10.0), ("対応メモ", 30.0),
    ]);
    // 状態は三択(入力規則)
    s.validations.push(Validation::list(
        (Pos::new(1, 4), Pos::new(500, 4)),
        "\"未対応,対応中,完了\"".into(),
    ));
    // 見本の1行
    for (c, v) in ["2026-08-04 09:12", "山田花子", "hanako@example.jp",
                   "見積書の再発行をお願いします", "未対応", ""].iter().enumerate() {
        s.set(Pos::new(1, c as u32), Cell::input(v));
    }
    // 集計の置き場(=PY は @計算 のときだけ動く)
    s.set(Pos::new(0, 7), Cell::input("状態の集計"));
    s.set(Pos::new(1, 7), Cell::input("=状態集計(E2:E501)"));
    s.print_title_rows = Some((0, 0));
    s.print_gridlines = true;
    recalc(s);
    b
}

/// 台帳の関数。ブックには載せず、隣の `macros/` の .py として配る
/// (呼び方は `pyproject.toml` の `officework.funcs`)。
/// **データとプログラムを1つのファイルにしない**(2026-08-09 確定)
const KANSU_PY: &str = r#"# 台帳テンプレ集の関数。pyproject.toml の officework.funcs に登録してあるので、
# このフォルダーを信用すると、式から呼べます。
#   =状態集計(E2:E501) / =要発注(A2:D100) / =実働(C2, D2)
# 引数が変われば裏で計算し直します(押すボタンはありません)。


def 状態集計(r):
    from collections import Counter
    c = Counter(v for row in r for v in row if v)
    return [[k, n] for k, n in sorted(c.items())] or [["(まだ無い)", 0]]


def 要発注(r):
    out = [[row[0], row[2], row[3]] for row in r
           if row[0] and row[2] is not None and row[3] is not None and row[2] < row[3]]
    return out or [["(無し)", "", ""]]


def 実働(a, b):
    # "9:00"〜"18:00" → 休憩1時間を引いた時間数。空なら空
    if not a or not b:
        return ""
    def m(t):
        h, mm = str(t).split(":")
        return int(h) * 60 + int(mm)
    return round((m(b) - m(a) - 60) / 60, 2)
"#;

/// 問い合わせ台帳の手続き「取り込み」。`officework.plugins` に登録して、
/// 表示タブの「マクロ」のダイアログから選んで動かす。
const INQUIRIES_TORIKOMI: &str = r#"# 問い合わせ台帳.xlsx の手続き「取り込み」。
# フォームの受信箱(CSV)から、新着を台帳の下へ書き足します。
# pyproject.toml の officework.plugins に登録してあります。
# 表示タブの「マクロ」のダイアログで「取り込み」を選んで動かします。
#
# SOURCE には、CSV を返す URL か、このフォルダーに置いた CSV の名前を書きます。
# Linux ではマクロからネットに出られないので、CSV を保存して名前を書いてください。
import csv
import io
import os

from officework.app import sheet as xw

SOURCE = "inbox.csv"


def main():
    if SOURCE.startswith("http"):
        import urllib.request
        raw = urllib.request.urlopen(SOURCE, timeout=5).read()
    else:
        folder = os.environ.get("OFFICEWORK_BINDER") or os.getcwd()
        with open(os.path.join(folder, SOURCE), "rb") as f:
            raw = f.read()
    rows = list(csv.DictReader(io.StringIO(raw.decode("utf-8"))))
    s = xw.Book.caller().sheets.active
    last = s.used_range.last_cell.row   # 最後の行(1 起点)
    for i, r in enumerate(rows):
        n = last + 1 + i
        s[f"A{n}"].value = r.get("received", "")
        s[f"B{n}"].value = r.get("name", "")
        s[f"C{n}"].value = r.get("email", "")
        s[f"D{n}"].value = r.get("body", "")
        s[f"E{n}"].value = "未対応"
    print(f"{len(rows)} 件を取り込みました")
"#;

/// 綴りの宣言。何をどのグループに出すかはここに書く。
const PYPROJECT: &str = r#"[project]
name = "daicho-templates"
version = "0.1.0"
requires-python = ">=3.9"

[project.entry-points."officework.funcs"]
"状態集計" = "macros.台帳の関数:状態集計"
"要発注" = "macros.台帳の関数:要発注"
"実働" = "macros.台帳の関数:実働"

[project.entry-points."officework.plugins"]
"取り込み" = "macros.取り込み:main"
"#;

fn inventory() -> Book {
    let mut b = Book::new();
    let s = &mut b.sheets[0];
    s.name = "在庫".into();
    header(s, &[
        ("品名", 20.0), ("型番", 14.0), ("在庫数", 9.0),
        ("発注点", 9.0), ("単価", 12.0), ("在庫金額", 14.0),
    ]);
    for (r, (name, code, qty, min, price)) in [
        ("ザボガードF", "F-02", "12", "10", "125000"),
        ("エンブM", "M-11", "3", "5", "98000"),
        ("防炎シート", "S-70", "40", "20", "5200"),
    ].iter().enumerate() {
        let r = r as u32 + 1;
        for (c, v) in [*name, *code, *qty, *min, *price].iter().enumerate() {
            s.set(Pos::new(r, c as u32), Cell::input(v));
        }
        s.set(Pos::new(r, 5), Cell::input(&format!("=C{0}*E{0}", r + 1)));
    }
    s.set(Pos::new(0, 7), Cell::input("要発注(在庫数<発注点)"));
    s.set(Pos::new(1, 7), Cell::input("=要発注(A2:D100)"));
    s.print_gridlines = true;
    recalc(s);
    b
}

fn timesheet() -> Book {
    let mut b = Book::new();
    let s = &mut b.sheets[0];
    s.name = "勤怠".into();
    header(s, &[
        ("日", 6.0), ("曜日", 7.0), ("出勤", 9.0), ("退勤", 9.0), ("実働h", 9.0),
    ]);
    for d in 1..=31u32 {
        let r = d;
        s.set(Pos::new(r, 0), Cell::input(&d.to_string()));
        // 曜日は日付関数で(1=日 … 7=土)
        s.set(Pos::new(r, 1), Cell::input(&format!("=WEEKDAY(DATE(2026,8,{d}))")));
        s.set(Pos::new(r, 4), Cell::input(&format!("=PY(\"実働\", C{0}, D{0})", r + 1)));
    }
    s.set(Pos::new(32, 3), Cell::input("合計"));
    s.set(Pos::new(32, 4), Cell::input("=SUM(E2:E32)"));
    s.set(Pos::new(1, 2), Cell::input("9:00"));
    s.set(Pos::new(1, 3), Cell::input("18:00"));
    s.print_title_rows = Some((0, 0));
    recalc(s);
    b
}

fn main() {
    std::fs::create_dir_all("templates").expect("templates/");
    save(&inquiries(), "templates/問い合わせ台帳.xlsx");
    save(&inventory(), "templates/在庫台帳.xlsx");
    save(&timesheet(), "templates/勤怠表.xlsx");
    std::fs::create_dir_all("templates/macros").expect("templates/macros/");
    std::fs::write("templates/pyproject.toml", PYPROJECT).expect("書けない");
    println!("書いた: templates/pyproject.toml");
    std::fs::write("templates/macros/__init__.py", "").expect("書けない");
    std::fs::write("templates/macros/取り込み.py", INQUIRIES_TORIKOMI).expect("書けない");
    println!("書いた: templates/macros/取り込み.py");
    std::fs::write("templates/macros/台帳の関数.py", KANSU_PY).expect("書けない");
    println!("書いた: templates/macros/台帳の関数.py");
    // 読み戻して壊れていないことを確かめる(黙って配らない)
    for p in ["templates/問い合わせ台帳.xlsx", "templates/在庫台帳.xlsx", "templates/勤怠表.xlsx"] {
        let f = std::fs::File::open(p).expect("開けない");
        let (back, rep) = sheet::xlsx::read(f).expect("読めない");
        // **ブックはコードを運ばない**(2026-08-09 確定)。
        // 配る前に「入っていないこと」を確かめる — 入っていたら、
        // 受け取ったファイルが実行の起点になってしまう
        assert!(
            back.scripts.is_empty(),
            "{p}: ブックにコードが入っている(データとプログラムは分ける)"
        );
        assert!(rep.unsupported.is_empty(), "{p}: 読めないもの {:?}", rep.unsupported);
        println!("検め OK: {p}(コードは入っていない)");
    }
}
