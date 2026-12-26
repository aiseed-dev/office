//! OOXML の図形の定義([`crate::preset_gen`])を**点の列**にする解釈器。
//!
//! 定義データには、形ごとに調整値の既定(adj)・座標の計算式(gd)・
//! 線の引き方(cmds)が入っている。ここでやるのはその3段の解釈だけで、
//! 形そのものの知識は持たない — 形の正体は vendor の定義データ1箇所。
//!
//! # 式
//!
//! `"*/ w adj1 100000"` のような前置きの字句。演算は17種で、名前は
//! 計算済みの式 → 調整値 → 組み込み(`l` `r` `hc` `wd2` `cd4` など)→
//! 数字、の順に引く。角度は 1/60000 度で持つ(OOXML の決まり)。
//!
//! # 座標
//!
//! path が自分の座標系(`w` `h`)を言うときは、その座標系から実寸へ
//! 倍率を掛ける(この形の path は数字の座標しか持たないことを
//! 生成時に確かめてある)。言わないときは式の値がそのまま実寸。

use crate::preset_gen::{SpecShape, SHAPES};

/// 1本の輪郭。紙(PDF)と画面(SVG)が共通に使う
#[derive(Debug, Clone)]
pub struct Poly {
    pub pts: Vec<(f32, f32)>,
    pub closed: bool,
    /// この輪郭を塗ってよいか(定義が `fill="none"` と言う輪郭は塗らない)
    pub fill: bool,
    /// How much lighter (over 0) or darker (under 0) than the shape's fill this outline is
    /// ([`shaded`]; ECMA-376 20.1.10.37)
    pub shade: f32,
    /// この輪郭の線を引くか(`stroke="false"` は塗りだけ)
    pub stroke: bool,
    /// It belongs to the same `a:path` as the outline before it: the two are filled together, so
    /// an inner outline that runs the other way is a hole (20.1.9.15)
    pub joined: bool,
}

/// A part of a colour (0 to 1) made lighter (`by` over 0) or darker, as Euro-Office does
pub fn shaded(part: f32, by: f32) -> f32 {
    if by > 0.0 { part * (1.0 - by) + by } else { part * (1.0 + by) }
}

/// The parameter of the ellipse with the radii `r` at the angle `a` seen from its centre
/// (radians). `a:arcTo` (20.1.9.3) gives angles as they are seen
fn ellipse_param(a: f64, r: (f64, f64)) -> f64 {
    use std::f64::consts::FRAC_PI_2;
    let turns = (a / FRAC_PI_2 + 1e-9).floor();
    let rest = a - turns * FRAC_PI_2;
    let (p, q) = if (turns as i64).rem_euclid(2) == 0 { r } else { (r.1, r.0) };
    turns * FRAC_PI_2 + (p * rest.sin()).atan2(q * rest.cos())
}

fn find(kind: &str) -> Option<&'static SpecShape> {
    // 187個の並びの線形探索。形1つの描画で1回だけなので足りる
    SHAPES.iter().find(|s| s.name == kind)
}

/// その名前が定義データにあるか
pub fn spec_has(kind: &str) -> bool {
    find(kind).is_some()
}

/// The names of the adjust values of a preset, in the order of its definition
pub fn spec_adj(kind: &str) -> Vec<&'static str> {
    find(kind).map(|s| s.adj.iter().map(|a| a.0).collect()).unwrap_or_default()
}

/// The adjust values of a preset in the order of its definition, those of `adj` where it has them
pub fn spec_adj_values(kind: &str, adj: &[(String, f32)]) -> Vec<f32> {
    let own = |k: &str| adj.iter().find(|(n, _)| n == k).map(|(_, v)| *v);
    find(kind).map(|s| s.adj.iter().map(|(k, v)| own(k).unwrap_or(*v)).collect()).unwrap_or_default()
}

/// 定義データにある名前の一覧(定義順)。一覧画面と確認の絵が使う
pub fn spec_names() -> Vec<&'static str> {
    SHAPES.iter().map(|s| s.name).collect()
}

/// 1/60000 度 → ラジアン
fn rad(v: f64) -> f64 {
    (v / 60000.0).to_radians()
}

/// 0 割りを避ける(定義データに 0 で割る式は無いが、調整値は人が書く)
fn nz(v: f64) -> f64 {
    if v == 0.0 {
        1e-9
    } else {
        v
    }
}

/// 名前 → 値。計算済み → 組み込み → 数字の順
fn lookup(name: &str, env: &[(&str, f64)], w: f64, h: f64) -> f64 {
    if let Some((_, v)) = env.iter().rev().find(|(k, _)| *k == name) {
        return *v;
    }
    let ss = w.min(h);
    let frac = |head: &str, base: f64| -> Option<f64> {
        name.strip_prefix(head)
            .and_then(|n| n.parse::<f64>().ok())
            .map(|n| base / n)
    };
    match name {
        "w" => w,
        "h" => h,
        "l" | "t" => 0.0,
        "r" => w,
        "b" => h,
        "hc" => w / 2.0,
        "vc" => h / 2.0,
        "ss" => ss,
        "ls" => w.max(h),
        // 円の割り前(1/60000 度)。cd2 = 半周 = 180度
        "cd2" => 10_800_000.0,
        "cd4" => 5_400_000.0,
        "cd8" => 2_700_000.0,
        "3cd4" => 16_200_000.0,
        "3cd8" => 8_100_000.0,
        "5cd8" => 13_500_000.0,
        "7cd8" => 18_900_000.0,
        _ => frac("wd", w)
            .or_else(|| frac("hd", h))
            .or_else(|| frac("ssd", ss))
            .or_else(|| name.parse::<f64>().ok())
            .unwrap_or(0.0),
    }
}

/// 1つの式を解く
fn eval(fmla: &str, env: &[(&str, f64)], w: f64, h: f64) -> f64 {
    let t: Vec<&str> = fmla.split_whitespace().collect();
    let a = |i: usize| t.get(i).map(|n| lookup(n, env, w, h)).unwrap_or(0.0);
    match t.first().copied().unwrap_or("") {
        "val" => a(1),
        "*/" => a(1) * a(2) / nz(a(3)),
        "+-" => a(1) + a(2) - a(3),
        "+/" => (a(1) + a(2)) / nz(a(3)),
        "?:" => {
            if a(1) > 0.0 {
                a(2)
            } else {
                a(3)
            }
        }
        "abs" => a(1).abs(),
        // at2 x y = atan2(y, x)(答えは 1/60000 度)
        "at2" => a(2).atan2(a(1)).to_degrees() * 60000.0,
        "cat2" => a(1) * a(3).atan2(a(2)).cos(),
        "sat2" => a(1) * a(3).atan2(a(2)).sin(),
        "cos" => a(1) * rad(a(2)).cos(),
        "sin" => a(1) * rad(a(2)).sin(),
        "tan" => a(1) * rad(a(2)).tan(),
        "max" => a(1).max(a(2)),
        "min" => a(1).min(a(2)),
        // mod x y z = 3つ組の長さ
        "mod" => (a(1) * a(1) + a(2) * a(2) + a(3) * a(3)).sqrt(),
        // pin x y z = y を [x, z] に収める
        "pin" => {
            let (lo, v, hi) = (a(1), a(2), a(3));
            if v < lo {
                lo
            } else if v > hi {
                hi
            } else {
                v
            }
        }
        "sqrt" => a(1).max(0.0).sqrt(),
        _ => 0.0,
    }
}

/// The values of the names of a shape: its adjust values (those of `adj` where it has them), then
/// its formulas in their order
fn names_of(sh: &SpecShape, w: f64, h: f64, adj: &[(String, f32)]) -> Vec<(&'static str, f64)> {
    let mut env: Vec<(&'static str, f64)> = Vec::with_capacity(sh.adj.len() + sh.gd.len());
    for (k, v) in sh.adj {
        let v = adj.iter().find(|(n, _)| n == k).map_or(*v as f64, |(_, o)| *o as f64);
        env.push((k, v));
    }
    for (k, f) in sh.gd {
        let v = eval(f, &env, w, h);
        env.push((k, v));
    }
    env
}

/// **How far inside its box the text of a preset shape stands** (left, right, top, bottom, in the
/// unit of `w` and `h`), before the insets of `a:bodyPr`: the text rectangle of its definition
/// (`a:rect`, ECMA-376 20.1.9.22). Word (the PDF of a template, 11pt text in a circle of 38.25pt:
/// one letter a line) and LibreOffice 26.8.3.1 (`ooxml-bracketPair`: 1.5pt lower in a box 31.5pt
/// high) both keep to it. Zero for a shape without a definition or with the whole box
pub fn spec_text_ins(kind: &str, w: f32, h: f32, adj: &[(String, f32)]) -> (f32, f32, f32, f32) {
    let Some((sh, text)) = find(kind).and_then(|s| Some((s, s.text?))) else { return (0.0, 0.0, 0.0, 0.0) };
    let (w, h) = (w as f64, h as f64);
    let env = names_of(sh, w, h, adj);
    let [l, t, r, b] = text.map(|n| lookup(n, &env, w, h));
    // (a rectangle without room says nothing about where the text goes)
    if r <= l || b <= t {
        return (0.0, 0.0, 0.0, 0.0);
    }
    (l as f32, (w - r) as f32, t as f32, (h - b) as f32)
}

/// 形を点の列にする。箱 (x0,y0)-(x1,y1) に収め、調整値の上書きを受ける。
///
/// 曲線と弧は 12〜24 に刻む(紙の他の曲線と同じで、見た目に区別が
/// 付かない細かさ)。知らない名前は `None`。
pub fn spec_polys(
    kind: &str,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    adj: &[(String, f32)],
) -> Option<Vec<Poly>> {
    let sh = find(kind)?;
    let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);
    let env = names_of(sh, w, h, adj);
    let mut out: Vec<Poly> = Vec::new();
    for p in sh.paths {
        // path が自分の座標系を言うときの倍率
        let (sx, sy) = (
            if p.w > 0.0 { w / p.w as f64 } else { 1.0 },
            if p.h > 0.0 { h / p.h as f64 } else { 1.0 },
        );
        let t: Vec<&str> = p.cmds.split_whitespace().collect();
        let v = |tok: &str, s: f64| (lookup(tok, &env, w, h) * s) as f32;
        let mut acc: Vec<(f32, f32)> = Vec::new();
        let mut start: Option<(f32, f32)> = None;
        let mut i = 0;
        let first = out.len();
        let mut flush = |acc: &mut Vec<(f32, f32)>, closed: bool| {
            if acc.len() > 1 {
                let joined = out.len() > first;
                out.push(Poly { pts: std::mem::take(acc), closed, fill: p.fill, shade: p.shade, stroke: p.stroke, joined });
            } else {
                acc.clear();
            }
        };
        while i < t.len() {
            match t[i] {
                "M" => {
                    flush(&mut acc, false);
                    let pt = (v(t[i + 1], sx), v(t[i + 2], sy));
                    acc.push(pt);
                    start = Some(pt);
                    i += 3;
                }
                "L" => {
                    acc.push((v(t[i + 1], sx), v(t[i + 2], sy)));
                    i += 3;
                }
                "A" => {
                    // 弧: いまの点が (stAng) の位置に乗る楕円を描く
                    let (wr, hr) = (v(t[i + 1], sx) as f64, v(t[i + 2], sy) as f64);
                    let (from, by) = (rad(lookup(t[i + 3], &env, w, h)), rad(lookup(t[i + 4], &env, w, h)));
                    // (the angles are those of the path's own space, before it is stretched)
                    let own = (wr / sx, hr / sy);
                    let st = ellipse_param(from, own);
                    let sw = ellipse_param(from + by, own) - st;
                    let cur = *acc.last().unwrap_or(&(0.0, 0.0));
                    let (cx, cy) = (
                        cur.0 as f64 - wr * st.cos(),
                        cur.1 as f64 - hr * st.sin(),
                    );
                    let n = ((sw.abs().to_degrees() / 7.5).ceil() as usize).max(4);
                    for k in 1..=n {
                        let a = st + sw * k as f64 / n as f64;
                        acc.push(((cx + wr * a.cos()) as f32, (cy + hr * a.sin()) as f32));
                    }
                    i += 5;
                }
                "C" | "Q" => {
                    let cubic = t[i] == "C";
                    let p0 = *acc.last().unwrap_or(&(0.0, 0.0));
                    let (c1, c2, pe);
                    if cubic {
                        c1 = (v(t[i + 1], sx), v(t[i + 2], sy));
                        c2 = (v(t[i + 3], sx), v(t[i + 4], sy));
                        pe = (v(t[i + 5], sx), v(t[i + 6], sy));
                        i += 7;
                    } else {
                        let c = (v(t[i + 1], sx), v(t[i + 2], sy));
                        pe = (v(t[i + 3], sx), v(t[i + 4], sy));
                        // 2次を3次に上げる(答えは同じ曲線)
                        c1 = (
                            p0.0 + 2.0 / 3.0 * (c.0 - p0.0),
                            p0.1 + 2.0 / 3.0 * (c.1 - p0.1),
                        );
                        c2 = (
                            pe.0 + 2.0 / 3.0 * (c.0 - pe.0),
                            pe.1 + 2.0 / 3.0 * (c.1 - pe.1),
                        );
                        i += 5;
                    }
                    for k in 1..=12 {
                        let s = k as f32 / 12.0;
                        let u = 1.0 - s;
                        acc.push((
                            u * u * u * p0.0
                                + 3.0 * u * u * s * c1.0
                                + 3.0 * u * s * s * c2.0
                                + s * s * s * pe.0,
                            u * u * u * p0.1
                                + 3.0 * u * u * s * c1.1
                                + 3.0 * u * s * s * c2.1
                                + s * s * s * pe.1,
                        ));
                    }
                }
                "Z" => {
                    flush(&mut acc, true);
                    // 閉じた後の続きは、その輪郭の始点から
                    if let Some(s) = start {
                        acc.push(s);
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        flush(&mut acc, false);
    }
    // 箱の位置へ
    for poly in &mut out {
        for pt in &mut poly.pts {
            pt.0 += x0;
            pt.1 += y0;
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of a round form stands inside its corners (ECMA-376, `a:rect` of the definitions)
    #[test]
    fn the_text_of_a_round_form_stands_inside_it() {
        let near = |a: (f32, f32, f32, f32), b: [f32; 4]| [a.0, a.1, a.2, a.3].iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01);
        // A circle of 38.25: the square inside it
        let side = 38.25 * (1.0 - std::f32::consts::FRAC_1_SQRT_2) / 2.0;
        assert!(near(spec_text_ins("ellipse", 38.25, 38.25, &[]), [side; 4]));
        // The radius goes by the shorter side: 0.16667 x 30 x 0.29289
        assert!(near(spec_text_ins("roundRect", 100.0, 30.0, &[]), [1.4645; 4]));
        assert!(near(spec_text_ins("roundRect", 100.0, 30.0, &[("adj".into(), 0.0)]), [0.0; 4]));
        // The body of an arrow to the right goes into its head, and nowhere else
        let (l, r, t, b) = spec_text_ins("rightArrow", 100.0, 40.0, &[]);
        assert!(l == 0.0 && r > 0.0 && (t - 10.0).abs() < 0.01 && (b - 10.0).abs() < 0.01, "{l} {r} {t} {b}");
        assert!(near(spec_text_ins("rect", 100.0, 40.0, &[]), [0.0; 4]) && near(spec_text_ins("no such form", 1.0, 1.0, &[]), [0.0; 4]));
    }
}
