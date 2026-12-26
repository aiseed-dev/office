//! writer の小道具(main.rs から純移動 2026-08-08。部屋割りの3歩目)。
//! 書体・色・セルの字・画像の寸法・変更履歴の差分・語の境界・ルビの印。
//! **どれも状態を持たない関数**。
//! **純移動**(見えるところを pub(crate) にしただけ — 挙動と文言は変えない)

pub(crate) use ops::{font_data, hex, image_px};

/// セルの文章(段落を \n で繋いだもの)。
pub(crate) fn cell_text(c: &typeset::Cellbox) -> String {
    typeset::paras_text(&c.paragraphs)
}

/// セルへ文章を戻す。段落ごとの書式は同じ位置から引き継ぐ(本文と同じ規則)。
pub(crate) fn set_cell_text(c: &mut typeset::Cellbox, text: &str, last: Option<typeset::Splice>) {
    typeset::set_paras_text_at(&mut c.paragraphs, text, last);
}

/// 変更履歴: 現在の段落の記(そのまま/新規/変更)。
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum PMark {
    Same,
    New,
    /// 変更(組みになる記録開始時点の段落の番号)
    Changed(usize),
}

/// 変更履歴: 段落の列を突き合わせる(LCS)。
/// 返り値: 現在の各段落の記と、消えた段落の列(現在の何番目の前か, 元の番号)。
pub(crate) fn track_diff(base: &[String], cur: &[String]) -> (Vec<PMark>, Vec<(usize, usize)>) {
    // The paragraphs the two lists share at their ends are the same; only the middle is worked
    // out, so that a key in a long document costs the edit and not the length of the document
    let pre = base.iter().zip(cur).take_while(|(a, b)| a == b).count();
    let suf = base[pre..].iter().rev().zip(cur[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    if pre + suf > 0 {
        let (mid_b, mid_c) = (&base[pre..base.len() - suf], &cur[pre..cur.len() - suf]);
        let (marks, deleted) = track_diff(mid_b, mid_c);
        let mut all = vec![PMark::Same; pre];
        all.extend(marks.into_iter().map(|m| match m {
            PMark::Changed(bi) => PMark::Changed(bi + pre),
            o => o,
        }));
        all.extend(vec![PMark::Same; suf]);
        return (all, deleted.into_iter().map(|(at, bi)| (at + pre, bi + pre)).collect());
    }
    let (n, m) = (base.len(), cur.len());
    let idx = |i: usize, j: usize| i * (m + 1) + j;
    let mut dp = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[idx(i, j)] = if base[i] == cur[j] {
                dp[idx(i + 1, j + 1)] + 1
            } else {
                dp[idx(i + 1, j)].max(dp[idx(i, j + 1)])
            };
        }
    }
    // 操作の列に直す
    let mut ops: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if base[i] == cur[j] {
            ops.push((Some(i), Some(j)));
            i += 1;
            j += 1;
        } else if dp[idx(i + 1, j)] >= dp[idx(i, j + 1)] {
            ops.push((Some(i), None));
            i += 1;
        } else {
            ops.push((None, Some(j)));
            j += 1;
        }
    }
    while i < n { ops.push((Some(i), None)); i += 1; }
    while j < m { ops.push((None, Some(j))); j += 1; }
    // 隣り合う「消えた」と「増えた」は組みにして「変わった段落」とみなす
    let mut marks = vec![PMark::Same; m];
    let mut deleted: Vec<(usize, usize)> = Vec::new();
    let mut k = 0usize;
    while k < ops.len() {
        if ops[k].0.is_some() && ops[k].1.is_some() {
            k += 1;
            continue;
        }
        let mut olds: Vec<usize> = Vec::new();
        let mut news: Vec<usize> = Vec::new();
        while k < ops.len() && !(ops[k].0.is_some() && ops[k].1.is_some()) {
            match ops[k] {
                (Some(i2), None) => olds.push(i2),
                (None, Some(j2)) => news.push(j2),
                _ => unreachable!(),
            }
            k += 1;
        }
        let pair = olds.len().min(news.len());
        for t in 0..news.len() {
            marks[news[t]] = if t < pair { PMark::Changed(olds[t]) } else { PMark::New };
        }
        // 余った「消えた」は、この塊の次の現在の段落の前に置く
        let at = news.last().map(|j2| j2 + 1)
            .or_else(|| ops.get(k).and_then(|o| o.1))
            .unwrap_or(m);
        for &o in olds.iter().skip(pair) {
            deleted.push((at, o));
        }
    }
    (marks, deleted)
}

/// 文字の差分(共通の頭・消えた中身・増えた中身・共通の尻尾)。
#[cfg(test)]
pub(crate) fn split_diff(old: &str, new: &str) -> (String, String, String, String) {
    let oc: Vec<char> = old.chars().collect();
    let nc: Vec<char> = new.chars().collect();
    let mut pre = 0usize;
    while pre < oc.len() && pre < nc.len() && oc[pre] == nc[pre] {
        pre += 1;
    }
    let mut suf = 0usize;
    while suf < oc.len() - pre && suf < nc.len() - pre
        && oc[oc.len() - 1 - suf] == nc[nc.len() - 1 - suf]
    {
        suf += 1;
    }
    (
        oc[..pre].iter().collect(),
        oc[pre..oc.len() - suf].iter().collect(),
        nc[pre..nc.len() - suf].iter().collect(),
        oc[oc.len() - suf..].iter().collect(),
    )
}

/// 段落の本文(ランを繋いだもの)。
pub(crate) fn para_text(p: &typeset::Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// The start of the next word (`forward`) or of the word before, as a byte position. The
/// words are split by `lang::words`.
pub(crate) fn word_boundary(text: &str, pos: usize, forward: bool) -> usize {
    if forward {
        typeset::edit::next_word_start(text, pos)
    } else {
        typeset::edit::prev_word_start(text, pos)
    }
}

