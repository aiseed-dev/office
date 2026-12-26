//! 値を引ける表。**式の計算が表に求めるのは、この面だけです。**
//!
//! いままで `typeset::calc` は `Sheet` を直に触っていました。けれども実際に
//! 見ていたのは 5 つの物だけで、`Sheet` の残り(書式・列幅・図形・
//! ピボット…)は式の計算に一度も出てきません。数えたところ、関数の
//! 2,338 行は `Sheet` を1度も見ていません。
//!
//! そこで「値を引ける表」を [`Grid`] という名前で決めて、`Sheet` は
//! その1つ、という形にしました。式の計算は `Sheet` に縛られません。
//!
//! *いま実装しているのは `Sheet` だけです。* 文書の中の表
//! (`typeset::Table`)の計算は、`ops::table` が表をシートに写して行います。
//! 式の順番の解決も循環参照の検出もエンジンに1本で持たせるためで、
//! **同じ式が calc と writer で違う答えを出す形を作らない**という判断です。
//!
//! 設計は DESIGN.adoc「エンジンの統一 — 表を1つにする」の 2 段目です。

use crate::{Pos, Sheet, TableDef, Value};

/// 値を引ける表。
///
/// 名前と値の 2 つだけが必須です。残りは持っていなければ既定のまま
/// (隠した行は無い・構造化参照の表は無い・ふりがなは無い)で構いません。
pub trait Grid {
    /// 表の名前。`別表!A1` の照合と `CELL("filename")` が使います。
    fn name(&self) -> &str;

    /// セルの値。中身の無い所は [`Value::Empty`] を返します。
    fn value(&self, p: Pos) -> Value;

    /// 手で隠した行か。`SUBTOTAL`/`AGGREGATE` の 101〜111 が飛ばします。
    fn row_hidden(&self, _row: u32) -> bool {
        false
    }

    /// 中身のある範囲(行数, 列数)。列全体の参照(`A:B`)をここまでで
    /// 止めるのに使います(2026-09-08)。分からない表は「無限」と答えて
    /// よい — その場合は Excel の最大まで回ります
    fn extent(&self) -> (u32, u32) {
        (super::calc::WHOLE_ROWS + 1, super::calc::WHOLE_COLS + 1)
    }

    /// 隠した行が1つでもあるか。`SUBTOTAL` は、隠した行が無ければ
    /// 読み直しをしません(その確認だけに使います)。
    fn any_row_hidden(&self) -> bool {
        false
    }

    /// 絞り込み(オートフィルター)で隠れた行か。`SUBTOTAL` は 1〜11 でも
    /// この行を飛ばします(Excel と同じ)。
    fn row_filtered(&self, _row: u32) -> bool {
        false
    }

    /// Whether the cell holds a formula that calls `SUBTOTAL`. `SUBTOTAL` leaves such cells out
    /// of the ranges it adds up, so that a total over subtotals counts nothing twice.
    fn is_subtotal(&self, _p: Pos) -> bool {
        false
    }

    /// 絞り込みで隠れた行が1つでもあるか。
    fn any_row_filtered(&self) -> bool {
        false
    }

    /// 構造化参照(`売上台帳[金額]`)が引く表の定義。
    fn tables(&self) -> &[TableDef] {
        &[]
    }

    /// ふりがな。`PHONETIC` が引きます。
    fn phonetic(&self, _p: Pos) -> Option<&str> {
        None
    }

    /// The values of the rectangle `a`..`z` (rows in order, then columns), when the grid keeps
    /// them ready. A grid that is only read from during a calculation can: many formulas ask
    /// for the same range of another sheet, and building it cell by cell each time dominates
    /// the calculation. `None` means the caller reads the cells itself.
    fn range_ready(&self, _a: Pos, _z: Pos) -> Option<Vec<Value>> {
        None
    }

    /// Like [`Grid::range_ready`], but the values stay shared with the grid: nothing is copied
    fn range_shared(&self, _a: Pos, _z: Pos) -> Option<std::rc::Rc<Vec<Value>>> {
        None
    }

    /// The table kept in columns, when this is the sheet of a large table.
    /// `=df(...)` reads such a table straight from its columns.
    fn data(&self) -> Option<&crate::DataTable> {
        None
    }

    /// How many cells were read before their formula was calculated. During a recalculation the
    /// sheet notes them, and a formula that read one is calculated again after it
    fn unready(&self) -> usize {
        0
    }

    /// Drops the notes of [`Grid::unready`] after the first `n`: what a branch of `IF` that is
    /// not taken has read
    fn forget_unready(&self, _n: usize) {}
}

impl Grid for Sheet {
    fn extent(&self) -> (u32, u32) {
        Sheet::extent(self)
    }

    fn name(&self) -> &str {
        &self.name
    }
    fn value(&self, p: Pos) -> Value {
        Sheet::value(self, p)
    }
    fn row_hidden(&self, row: u32) -> bool {
        self.row_hidden.contains(&row)
    }
    fn any_row_hidden(&self) -> bool {
        !self.row_hidden.is_empty()
    }
    fn is_subtotal(&self, p: Pos) -> bool {
        self.cells.get(&p).and_then(|c| c.formula.as_deref()).is_some_and(|f| f.to_ascii_uppercase().contains("SUBTOTAL("))
    }
    fn row_filtered(&self, row: u32) -> bool {
        self.filter_hidden.contains(&row)
    }
    fn any_row_filtered(&self) -> bool {
        !self.filter_hidden.is_empty()
    }
    fn tables(&self) -> &[TableDef] {
        &self.tables
    }
    fn phonetic(&self, p: Pos) -> Option<&str> {
        self.phonetics.get(&p).map(|s| s.as_str())
    }
    fn data(&self) -> Option<&crate::DataTable> {
        self.data.as_deref()
    }
}
