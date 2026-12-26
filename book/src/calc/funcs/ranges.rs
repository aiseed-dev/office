//! Functions that need the shape of their ranges: lookup, criteria, databases, ranks, regressions

use super::*;

/// VLOOKUP, HLOOKUP
pub(super) fn vlookup(name: &str, args: &[Arg]) -> Result<Value, String> {
    let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
    let Some(Arg::Rect(cols, vals)) = args.get(1) else {
        return Ok(Value::Error("#VALUE!".into()));
    };
    let idx = args.get(2).map(|g| g.first().as_number()).unwrap_or(0.0) as usize;
    let (cols, vals) = (*cols as usize, vals);
    if cols == 0 || idx == 0 {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let rows = vals.len() / cols;
    // 第4引数(検索方法)。省略か TRUE なら近似一致(昇順の並びで、
    // 探す値を超えない最大)。FALSE なら完全一致(Excel と同じ)
    let approx = args.get(3).map(|g| g.first().as_number() != 0.0).unwrap_or(true);
    // 探す並び: VLOOKUP は1列目、HLOOKUP は1行目
    let heads: Vec<Value> = if name == "VLOOKUP" {
        (0..rows).map(|r| vals[r * cols].clone()).collect()
    } else {
        vals[..cols].to_vec()
    };
    let found = if approx {
        lookup_approx(&heads, &key, true)
    } else {
        heads.iter().position(|v| lookup_same(v, &key, true))
    };
    let hit = found.and_then(|i| {
        if name == "VLOOKUP" {
            vals.get(i * cols + (idx - 1))
        } else {
            vals.get((idx - 1) * cols + i)
        }
    });
    // 番号が表の外なら #REF!(見つからなければ #N/A)
    Ok(match (found, hit) {
        (_, Some(v)) if idx <= if name == "VLOOKUP" { cols } else { rows } => v.clone(),
        (Some(_), _) => Value::Error("#REF!".into()),
        _ => Value::Error("#N/A".into()),
    })
}

/// INDEX
pub(super) fn index(args: &[Arg]) -> Result<Value, String> {
    // INDEX(範囲, 行, [列], [領域番号])。範囲は参照の和
    // `(A1:B2,C3:D4)` でもよく、領域番号でその1つを選ぶ。
    // 番号が領域の数を超えれば #REF!(Excel と同じ答え)
    let Some(first) = args.first() else {
        return Ok(Value::Error("#VALUE!".into()));
    };
    if !matches!(first, Arg::Rect(..) | Arg::Union(..)) {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let area = args.get(3).map(|g| g.first().as_number()).unwrap_or(1.0) as usize;
    let Some((cols, vals)) = first.area(area) else {
        return Ok(Value::Error("#REF!".into()));
    };
    let cols = cols as usize;
    let rows = vals.len().checked_div(cols).unwrap_or(0);
    let mut r = args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0) as usize;
    let mut c = args.get(2).map(|g| g.first().as_number()).unwrap_or(1.0) as usize;
    // 1行だけの範囲で番号を1つだけ渡したら、それは列の番号(Excel と同じ)
    if rows == 1 && args.get(2).is_none() {
        c = r;
        r = 1;
    }
    // 0 or nothing takes the whole row or column, which is one cell where there is one
    if r == 0 && rows == 1 {
        r = 1;
    }
    if c == 0 && cols == 1 {
        c = 1;
    }
    if r == 0 || c == 0 {
        return Ok(Value::Error("#VALUE!".into()));
    }
    if r > rows || c > cols {
        return Ok(Value::Error("#REF!".into()));
    }
    Ok(vals
        .get((r - 1) * cols + (c - 1))
        .cloned()
        .unwrap_or(Value::Error("#REF!".into())))
}

/// MATCH
pub(super) fn match_in(args: &[Arg]) -> Result<Value, String> {
    let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
    let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
    // 照合の種類。1(省略時)= 昇順の並びで探す値以下の最大、
    // 0 = 完全一致(ワイルドカードも可)、-1 = 降順の並びで探す値以上の最小
    let kind = args.get(2).map(|g| g.first().as_number()).unwrap_or(1.0);
    let hit = if kind == 0.0 {
        hay.iter().position(|v| lookup_same(v, &key, true))
    } else {
        lookup_approx(hay, &key, kind > 0.0)
    };
    Ok(hit
        .map(|i| Value::Number((i + 1) as f64))
        .unwrap_or(Value::Error("#N/A".into())))
}

/// XMATCH
pub(super) fn xmatch(args: &[Arg]) -> Result<Value, String> {
    // XMATCH(探す値, 探す範囲, [一致モード], [検索モード])
    let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
    let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
    let mode = args.get(2).map(|g| g.first().as_number()).unwrap_or(0.0);
    let dir = args.get(3).map(|g| g.first().as_number()).unwrap_or(1.0);
    if !xlookup_modes_ok(mode, dir) {
        return Ok(Value::Error("#VALUE!".into()));
    }
    Ok(xlookup_find(hay, &key, mode, dir)
        .map(|i| Value::Number((i + 1) as f64))
        .unwrap_or(Value::Error("#N/A".into())))
}

/// DSUM, DAVERAGE, DCOUNT, DMAX, DMIN, DGET and others
pub(super) fn dsum(name: &str, args: &[Arg], date1904: bool) -> Result<Value, String> {
    let Some(Arg::Rect(w, vals)) = args.first() else {
        return Ok(Value::Error("#VALUE!".into()));
    };
    let (w, vals) = (*w as usize, vals.clone());
    if w == 0 || vals.len() < w {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let heads: Vec<String> = vals[..w].iter().map(|v| v.display()).collect();
    // 取り出す列: 見出しの名前でも、左から何本目でも
    let field = args.get(1).map(|g| g.first()).unwrap_or(Value::Empty);
    let label = |list: &[String], want: &str| {
        let want = want.trim().to_lowercase();
        list.iter().position(|h| h.trim().to_lowercase() == want)
    };
    // DCOUNT and DCOUNTA without a field count the records
    let records = field.is_empty() && matches!(name, "DCOUNT" | "DCOUNTA");
    let fi = match &field {
        _ if records => Some(0),
        Value::Number(n) => (*n as usize).checked_sub(1),
        v => label(&heads, &v.display()),
    };
    let Some(fi) = fi.filter(|i| *i < w) else {
        return Ok(Value::Error("#VALUE!".into()));
    };
    // 条件表: 1行目が見出し、2行目以降が条件(同じ行は AND、行どうしは OR)
    let Some(Arg::Rect(cw, cvals)) = args.get(2) else {
        return Ok(Value::Error("#VALUE!".into()));
    };
    let (cw, cvals) = (*cw as usize, cvals.clone());
    if cw == 0 || cvals.len() < cw * 2 {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let cheads: Vec<String> = cvals[..cw].iter().map(|v| v.display()).collect();
    let mut hits: Vec<Value> = Vec::new();
    for row in vals[w..].chunks(w) {
        let mut any = false;
        for crow in cvals[cw..].chunks(cw) {
            // A line without a condition takes every record (ECMA-376 Part 1, 18.17.7.77)
            let mut all = true;
            for (k, cond) in crow.iter().enumerate() {
                if cond.display().trim().is_empty() {
                    continue;
                }
                let Some(ci) = cheads.get(k).and_then(|h| label(&heads, h)) else {
                    all = false;
                    break;
                };
                let cell = row.get(ci).cloned().unwrap_or(Value::Empty);
                if !Cond::of_database(cond, date1904).matches(&cell) {
                    all = false;
                    break;
                }
            }
            if all {
                any = true;
                break;
            }
        }
        if any {
            hits.push(row.get(fi).cloned().unwrap_or(Value::Empty));
        }
    }
    if records {
        return Ok(Value::Number(hits.len() as f64));
    }
    if !matches!(name, "DCOUNT" | "DCOUNTA" | "DGET") {
        if let Some(e) = hits.iter().find(|v| matches!(v, Value::Error(_))) {
            return Ok(e.clone());
        }
    }
    let nums: Vec<f64> = hits.iter().filter(|v| matches!(v, Value::Number(_) | Value::Zoned { .. })).map(|v| v.as_number()).collect();
    Ok(match name {
        "DSUM" => Value::Number(nums.iter().sum()),
        "DAVERAGE" => {
            if nums.is_empty() {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(nums.iter().sum::<f64>() / nums.len() as f64)
            }
        }
        "DCOUNT" => Value::Number(nums.len() as f64),
        "DCOUNTA" => {
            Value::Number(hits.iter().filter(|v| !v.is_empty()).count() as f64)
        }
        "DPRODUCT" if nums.is_empty() => Value::Number(0.0),
        "DPRODUCT" => Value::Number(nums.iter().product()),
        "DSTDEV" | "DSTDEVP" | "DVAR" | "DVARP" => {
            let n = nums.len() as f64;
            let sample = matches!(name, "DSTDEV" | "DVAR");
            if nums.len() < if sample { 2 } else { 1 } {
                Value::Error("#DIV/0!".into())
            } else {
                let mean = nums.iter().sum::<f64>() / n;
                let ss: f64 = nums.iter().map(|x| (x - mean) * (x - mean)).sum();
                let var = ss / if sample { n - 1.0 } else { n };
                Value::Number(if name.starts_with("DSTDEV") { var.sqrt() } else { var })
            }
        }
        "DMAX" => nums.iter().cloned().fold(None::<f64>, |m, v| Some(m.map_or(v, |x: f64| x.max(v))))
            .map(Value::Number).unwrap_or(Value::Number(0.0)),
        "DMIN" => nums.iter().cloned().fold(None::<f64>, |m, v| Some(m.map_or(v, |x: f64| x.min(v))))
            .map(Value::Number).unwrap_or(Value::Number(0.0)),
        // DGET は**1件でなければ黙って返さない**(Excel と同じ)
        _ => match hits.len() {
            0 => Value::Error("#VALUE!".into()),
            1 => hits[0].clone(),
            _ => Value::Error("#NUM!".into()),
        },
    })
}

/// XLOOKUP
pub(super) fn xlookup(args: &[Arg]) -> Result<Value, String> {
    // XLOOKUP(探す値, 探す範囲, 返す範囲, [見つからないとき],
    //         [一致モード], [検索モード])
    let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
    let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
    let ret = args.get(2).map(|g| g.values()).unwrap_or(&[]);
    if hay.is_empty() || hay.len() != ret.len() {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let mode = args.get(4).map(|g| g.first().as_number()).unwrap_or(0.0);
    let dir = args.get(5).map(|g| g.first().as_number()).unwrap_or(1.0);
    if !xlookup_modes_ok(mode, dir) {
        return Ok(Value::Error("#VALUE!".into()));
    }
    Ok(match xlookup_find(hay, &key, mode, dir) {
        Some(i) => ret[i].clone(),
        None => args
            .get(3)
            .map(|g| g.first())
            .filter(|v| !v.is_empty())
            .unwrap_or(Value::Error("#N/A".into())),
    })
}

/// COUNTIFS, SUMIFS, AVERAGEIFS, MINIFS, MAXIFS
pub(super) fn countifs(name: &str, args: &[Arg], date1904: bool) -> Result<Value, String> {
    // SUMIFS(合計範囲, 条件範囲1, 条件1, …) / COUNTIFS(条件範囲1, 条件1, …)
    // 条件は**行ごとに全部**合ったものだけ数える(範囲は同じ大きさ)
    let (vals, pairs) = if name == "COUNTIFS" {
        (None, args)
    } else {
        (args.first(), args.get(1..).unwrap_or(&[]))
    };
    if pairs.is_empty() || pairs.len() % 2 != 0 {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let n = pairs[0].values().len();
    if pairs.chunks(2).any(|c| c[0].values().len() != n)
        || vals.map(|v| v.values().len() != n).unwrap_or(false)
    {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let conds: Vec<Cond> = pairs.chunks(2).map(|c| Cond::new(&c[1].first(), date1904)).collect();
    let hit = |i: usize| {
        pairs.chunks(2).zip(&conds).all(|(c, cond)| cond.matches(&c[0].values()[i]))
    };
    // A criteria range shared by many calls (a range of another sheet) is indexed once; the
    // rows it picks out are then checked against every criterion as before, in row order
    let candidates = (n >= RANGE_INDEX_MIN).then(|| {
        pairs.chunks(2).zip(&conds).find_map(|(c, cond)| match &c[0] {
            Arg::Rect(_, Cells::Shared(rc)) => range_index_rows(rc, cond),
            _ => None,
        })
    });
    let rows: Vec<usize> = match candidates.flatten() {
        Some(rows) => rows.into_iter().filter(|i| hit(*i)).collect(),
        None => (0..n).filter(|i| hit(*i)).collect(),
    };
    let Some(vals) = vals else { return Ok(Value::Number(rows.len() as f64)) };
    let picked = match numbers_picked(vals.values(), rows.into_iter()) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    Ok(match name {
        "SUMIFS" => Value::Number(picked.iter().sum()),
        "AVERAGEIFS" => {
            if picked.is_empty() {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(picked.iter().sum::<f64>() / picked.len() as f64)
            }
        }
        // Excel の約束: 1件も合わなければ 0
        "MINIFS" => Value::Number(picked.iter().cloned().reduce(f64::min).unwrap_or(0.0)),
        _ => Value::Number(picked.iter().cloned().reduce(f64::max).unwrap_or(0.0)),
    })
}

/// SUMIF, AVERAGEIF
pub(super) fn sumif(name: &str, args: &[Arg], date1904: bool) -> Result<Value, String> {
    // SUMIF(条件を見る範囲, 条件, [足す範囲])
    // AVERAGEIF(条件を見る範囲, 条件, [平均する範囲])
    // 3つ目を省いたら、条件を見た範囲そのものを足す(平均する)
    let rng = args.first().map(|g| g.values()).unwrap_or(&[]);
    let cond = args.get(1).map(|g| g.first()).unwrap_or(Value::Empty);
    let tgt = args.get(2).map(|g| g.values()).unwrap_or(rng);
    if tgt.len() != rng.len() {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let cond_m = Cond::new(&cond, date1904);
    let picked = match numbers_picked(tgt, (0..rng.len()).filter(|i| cond_m.matches(&rng[*i]))) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    Ok(if name == "SUMIF" {
        Value::Number(picked.iter().sum())
    } else if picked.is_empty() {
        Value::Error("#DIV/0!".into())
    } else {
        Value::Number(picked.iter().sum::<f64>() / picked.len() as f64)
    })
}

/// SUMPRODUCT
pub(super) fn sumproduct(args: &[Arg]) -> Result<Value, String> {
    // 同じ大きさの範囲を要素ごとに掛けて、全部足す
    let n = args.first().map(|g| g.values().len()).unwrap_or(0);
    if n == 0 || args.iter().any(|g| g.values().len() != n) {
        return Ok(Value::Error("#VALUE!".into()));
    }
    if let Some(e) = args.iter().flat_map(|g| g.values()).find(|v| matches!(v, Value::Error(_))) {
        return Ok(e.clone());
    }
    let mut total = 0.0;
    for i in 0..n {
        total += args.iter().map(|g| if let Value::Number(n) = &g.values()[i] { *n } else { 0.0 }).product::<f64>();
    }
    Ok(Value::Number(total))
}

/// LARGE, SMALL
pub(super) fn large(name: &str, args: &[Arg]) -> Result<Value, String> {
    // 大きい方(小さい方)から k 番目。数だけを見る
    let mut ns: Vec<f64> = args
        .first()
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let k = args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0) as usize;
    if k == 0 || k > ns.len() {
        return Ok(Value::Error("#NUM!".into()));
    }
    ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    Ok(Value::Number(if name == "LARGE" { ns[ns.len() - k] } else { ns[k - 1] }))
}

/// PERCENTILE, PERCENTILE.INC, QUARTILE, QUARTILE.INC
pub(super) fn percentile(name: &str, args: &[Arg]) -> Result<Value, String> {
    // 百分位(直線補間 — Excel の PERCENTILE.INC と同じ)
    let mut ns: Vec<f64> = args
        .first()
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let k = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
    // The number of the quartile is cut to a whole number
    let k = if name.starts_with("QUARTILE") { k.trunc() / 4.0 } else { k };
    if ns.is_empty() || !(0.0..=1.0).contains(&k) {
        return Ok(Value::Error("#NUM!".into()));
    }
    ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    let pos = k * (ns.len() - 1) as f64;
    let (lo, frac) = (pos.floor() as usize, pos.fract());
    let hi = (lo + 1).min(ns.len() - 1);
    Ok(Value::Number(ns[lo] + (ns[hi] - ns[lo]) * frac))
}

/// PERCENTILE.EXC, QUARTILE.EXC
pub(super) fn percentile_exc(name: &str, args: &[Arg]) -> Result<Value, String> {
    // 排他的な百分位 — 順位を k(n+1) で取る。範囲の外は #NUM!
    let mut ns: Vec<f64> = args
        .first()
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let k = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
    // The number of the quartile is cut to a whole number
    let k = if name.starts_with("QUARTILE") { k.trunc() / 4.0 } else { k };
    let n = ns.len();
    if n == 0 || !k.is_finite() {
        return Ok(Value::Error("#NUM!".into()));
    }
    ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    let rank = k * (n + 1) as f64;
    if rank < 1.0 || rank > n as f64 {
        return Ok(Value::Error("#NUM!".into()));
    }
    let lo = rank.floor() as usize - 1;
    let hi = (lo + 1).min(n - 1);
    Ok(Value::Number(ns[lo] + (ns[hi] - ns[lo]) * rank.fract()))
}

/// PERCENTRANK, PERCENTRANK.INC, PERCENTRANK.EXC
pub(super) fn percentrank(name: &str, args: &[Arg]) -> Result<Value, String> {
    // 値の百分順位。INC は 0〜1 の内側、EXC は (n+1) 割り。
    // 有効桁(既定 3)は四捨五入でなく切り捨て(Excel と同じ)
    let mut ns: Vec<f64> = args
        .first()
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let x = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
    let sig = args.get(2).map(|g| g.first().as_number()).unwrap_or(3.0) as i32;
    let n = ns.len();
    if n == 0 || sig < 1 {
        return Ok(Value::Error("#NUM!".into()));
    }
    ns.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
    if x < ns[0] || x > ns[n - 1] {
        return Ok(Value::Error("#N/A".into()));
    }
    // 0起点の位置(同値なら先頭、間なら直線補間)
    let pos = match ns.iter().position(|v| *v >= x) {
        Some(i) if ns[i] == x => i as f64,
        Some(i) => {
            let (lo, hi) = (ns[i - 1], ns[i]);
            (i - 1) as f64 + (x - lo) / (hi - lo)
        }
        None => (n - 1) as f64,
    };
    let r = if name == "PERCENTRANK.EXC" {
        (pos + 1.0) / (n + 1) as f64
    } else {
        if n == 1 {
            return Ok(Value::Number(1.0));
        }
        pos / (n - 1) as f64
    };
    let f = 10f64.powi(sig);
    Ok(Value::Number((r * f).floor() / f))
}

/// TRIMMEAN
pub(super) fn trimmean(args: &[Arg]) -> Result<Value, String> {
    // 上下から floor(n×割合/2) 個ずつ外して平均する
    let mut ns: Vec<f64> = args
        .first()
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let p = args.get(1).map(|g| g.first().as_number()).unwrap_or(f64::NAN);
    if ns.is_empty() || !(0.0..1.0).contains(&p) {
        return Ok(Value::Error("#NUM!".into()));
    }
    ns.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    let cut = (ns.len() as f64 * p / 2.0).floor() as usize;
    let rest = &ns[cut..ns.len() - cut];
    if rest.is_empty() {
        return Ok(Value::Error("#NUM!".into()));
    }
    Ok(Value::Number(rest.iter().sum::<f64>() / rest.len() as f64))
}

/// CORREL, PEARSON, RSQ, STEYX, COVARIANCE.P, COVARIANCE.S and others
pub(super) fn correl(name: &str, args: &[Arg]) -> Result<Value, String> {
    // 対で見る統計。両方が数の行だけを使う(Excel と同じ)
    let fc = name.starts_with("FORECAST");
    let (ys, xs) = if fc {
        (args.get(1), args.get(2))
    } else {
        (args.first(), args.get(1))
    };
    let (ys, xs) = (
        ys.map(|g| g.values()).unwrap_or(&[]),
        xs.map(|g| g.values()).unwrap_or(&[]),
    );
    if ys.len() != xs.len() {
        return Ok(Value::Error("#N/A".into()));
    }
    let pairs: Vec<(f64, f64)> = ys
        .iter()
        .zip(xs)
        .filter(|(y, x)| {
            matches!(y, Value::Number(_)) && matches!(x, Value::Number(_))
        })
        .map(|(y, x)| (y.as_number(), x.as_number()))
        .collect();
    let n = pairs.len() as f64;
    if pairs.is_empty() {
        return Ok(Value::Error("#DIV/0!".into()));
    }
    let (my, mx) = (
        pairs.iter().map(|p| p.0).sum::<f64>() / n,
        pairs.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let sxy: f64 = pairs.iter().map(|(y, x)| (x - mx) * (y - my)).sum();
    let sxx: f64 = pairs.iter().map(|(_, x)| (x - mx) * (x - mx)).sum();
    let syy: f64 = pairs.iter().map(|(y, _)| (y - my) * (y - my)).sum();
    Ok(match name {
        "CORREL" | "PEARSON" => {
            if sxx == 0.0 || syy == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(sxy / (sxx * syy).sqrt())
            }
        }
        "RSQ" => {
            if sxx == 0.0 || syy == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(sxy * sxy / (sxx * syy))
            }
        }
        "COVARIANCE.P" => Value::Number(sxy / n),
        "COVARIANCE.S" => {
            if pairs.len() < 2 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(sxy / (n - 1.0))
            }
        }
        "STEYX" => {
            // 回帰の標準誤差 √((Syy − Sxy²/Sxx) / (n−2))
            if pairs.len() < 3 || sxx == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                Value::Number(((syy - sxy * sxy / sxx) / (n - 2.0)).sqrt())
            }
        }
        _ => {
            if sxx == 0.0 {
                Value::Error("#DIV/0!".into())
            } else {
                let slope = sxy / sxx;
                match name {
                    "SLOPE" => Value::Number(slope),
                    "INTERCEPT" => Value::Number(my - slope * mx),
                    _ => {
                        let x = args.first().map(|g| g.first().as_number())
                            .unwrap_or(0.0);
                        Value::Number(my - slope * mx + slope * x)
                    }
                }
            }
        }
    })
}

/// RANK, RANK.EQ, RANK.AVG
pub(super) fn rank(name: &str, args: &[Arg]) -> Result<Value, String> {
    // RANK(値, 範囲, [順序]) — 省略は大きい方が1位。
    // .EQ は同値同順位、.AVG は同値の順位の平均
    let x = args.first().map(|g| g.first().as_number()).unwrap_or(0.0);
    let ns: Vec<f64> = args
        .get(1)
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let asc = args.get(2).map(|g| g.first().as_number() != 0.0).unwrap_or(false);
    let ties = ns.iter().filter(|v| (*v - x).abs() < 1e-9).count();
    if ties == 0 {
        return Ok(Value::Error("#N/A".into()));
    }
    let better =
        ns.iter().filter(|v| if asc { **v < x - 1e-9 } else { **v > x + 1e-9 }).count();
    Ok(Value::Number(if name == "RANK.AVG" {
        // 同値が k 個なら (r + r+1 + … + r+k-1) / k
        (better + 1) as f64 + (ties - 1) as f64 / 2.0
    } else {
        (better + 1) as f64
    }))
}

/// IRR
pub(super) fn irr(args: &[Arg]) -> Result<Value, String> {
    // IRR(額の並び, [推定値]) — 符号の変わる区間を探して挟み撃ち(反復解)
    let vals: Vec<f64> = args
        .first()
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let f = |r: f64| -> f64 {
        vals.iter().enumerate().map(|(i, v)| v / (1.0 + r).powi(i as i32)).sum()
    };
    Ok(match bisect(&f, -0.9999, 10.0) {
        Some(r) => Value::Number(r),
        None => Value::Error("#NUM!".into()),
    })
}

/// LOOKUP
pub(super) fn lookup(args: &[Arg]) -> Result<Value, String> {
    // LOOKUP(value, vector, [result vector]) or LOOKUP(value, array): in an array wider
    // than high the first row is searched and the last row answers, otherwise the first
    // and the last column (18.17.7.196)
    let key = args.first().map(|g| g.first()).unwrap_or(Value::Empty);
    if matches!(key, Value::Error(_)) {
        return Ok(key);
    }
    let key = if key.is_empty() { Value::Number(0.0) } else { key };
    let none = Value::Error("#N/A".into());
    let hay = args.get(1).map(|g| g.values()).unwrap_or(&[]);
    if let Some(g) = args.get(2) {
        let hit = lookup_approx(hay, &key, true);
        return Ok(hit.and_then(|i| g.values().get(i).cloned()).unwrap_or(none));
    }
    let w = match args.get(1) {
        Some(Arg::Rect(w, _)) => (*w as usize).max(1),
        _ => 1,
    };
    let h = hay.len() / w;
    if h == 0 {
        return Ok(none);
    }
    let hit = if w > h {
        lookup_approx(&hay[..w], &key, true).map(|c| (h - 1) * w + c)
    } else {
        let first: Vec<Value> = hay.iter().step_by(w).cloned().collect();
        lookup_approx(&first, &key, true).map(|r| r * w + w - 1)
    };
    Ok(hit.and_then(|i| hay.get(i).cloned()).unwrap_or(none))
}

/// SUBTOTAL, AGGREGATE
pub(super) fn subtotal(name: &str, args: &mut Vec<Arg>, date1904: bool) -> Result<Value, String> {
    // SUBTOTAL(集計番号, 範囲…) — オートフィルターと「小計」が
    // 自動で埋め込む、実物のファイル頻出の関数。
    // **隠れた行は呼ぶ側で範囲から抜いてある**(P::atom の二度読み。
    // ここへ来る値は既に飛ばした後)。絞り込みで隠れた行は 1〜11 でも
    // 飛ばし、101〜111 は手で隠した行も飛ばす(Excel と同じ)
    // The work itself is that of the function the number stands for
    let f = args.first().map(|g| g.first().as_number()).unwrap_or(0.0) as i64;
    let aggregate = name == "AGGREGATE";
    let f = if !aggregate && f > 100 { f - 100 } else { f };
    let bad = Value::Error("#VALUE!".into());
    let of = match f {
        1 => "AVERAGE",
        2 => "COUNT",
        3 => "COUNTA",
        4 => "MAX",
        5 => "MIN",
        6 => "PRODUCT",
        7 => "STDEV.S",
        8 => "STDEV.P",
        9 => "SUM",
        10 => "VAR.S",
        11 => "VAR.P",
        12 if aggregate => "MEDIAN",
        13 if aggregate => "MODE.SNGL",
        14 if aggregate => "LARGE",
        15 if aggregate => "SMALL",
        16 if aggregate => "PERCENTILE.INC",
        17 if aggregate => "QUARTILE.INC",
        18 if aggregate => "PERCENTILE.EXC",
        19 if aggregate => "QUARTILE.EXC",
        _ => return Ok(bad),
    };
    // The second argument of AGGREGATE says what is left out; 2, 3, 6 and 7: errors
    let option = if aggregate { args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0) as i64 } else { 0 };
    let mut rest = args.split_off(args.len().min(if aggregate { 2 } else { 1 }));
    if !(0..=7).contains(&option) || rest.is_empty() || (f >= 14 && rest.len() != 2) {
        return Ok(bad);
    }
    if matches!(option, 2 | 3 | 6 | 7) {
        let data = if f >= 14 { 1 } else { rest.len() };
        for g in &mut rest[..data] {
            let kept: Vec<Value> = g.values().iter().filter(|v| !matches!(v, Value::Error(_))).cloned().collect();
            *g = Arg::Rect(1, Cells::Own(kept));
        }
    }
    call(of, rest, date1904)
}

/// ARRAYTOTEXT
pub(super) fn arraytotext(args: &[Arg]) -> Result<Value, String> {
    // ARRAYTOTEXT(配列, [形式]) — 0=簡潔(区切りだけ)・1=厳密({} つき、
    // 文字は引用符で囲む)。LibreOffice に無いので答えの正は Excel の仕様
    let rows: Vec<Vec<Value>> = match args.first() {
        Some(Arg::Rect(w, vals)) => {
            let w = (*w).max(1) as usize;
            vals.chunks(w).map(|r| r.to_vec()).collect()
        }
        Some(Arg::One(v) | Arg::Cell(v)) => vec![vec![v.clone()]],
        Some(Arg::Union(..)) | None => return Ok(Value::Error("#VALUE!".into())),
    };
    let strict = args.get(1).map(|g| g.first().as_number() != 0.0).unwrap_or(false);
    let cell = |v: &Value| -> String {
        match v {
            Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Value::Text(t) if strict => format!("\"{}\"", t.replace('"', "\"\"")),
            other => other.display(),
        }
    };
    // **簡潔な形は行の区切りも ", "。** Mac の Excel(16.112)に打たせると
    // `{1,2;3,4}` は "1, 2, 3, 4" になった(2026-09-08、test/function_oracle.py --excel)。
    // 前は "; " で行を区切っていた。厳密な形は "{1,2;3,4}" のまま
    let (col_sep, row_sep) = if strict { (",", ";") } else { (", ", ", ") };
    let body = rows
        .iter()
        .map(|r| r.iter().map(&cell).collect::<Vec<_>>().join(col_sep))
        .collect::<Vec<_>>()
        .join(row_sep);
    Ok(Value::Text(if strict { format!("{{{body}}}") } else { body }))
}

/// MIRR
pub(super) fn mirr(args: &[Arg]) -> Result<Value, String> {
    // MIRR(並び, 借入の利率, 再投資の利率)
    let vals: Vec<f64> = args
        .first()
        .map(|g| {
            g.values()
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .map(|v| v.as_number())
                .collect()
        })
        .unwrap_or_default();
    let fr = args.get(1).map(|g| g.first().as_number()).unwrap_or(0.0);
    let rr = args.get(2).map(|g| g.first().as_number()).unwrap_or(0.0);
    let n = vals.len();
    if n < 2
        || !vals.iter().any(|v| *v > 0.0)
        || !vals.iter().any(|v| *v < 0.0)
    {
        return Ok(Value::Error("#DIV/0!".into()));
    }
    let fv: f64 = vals
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0.0)
        .map(|(i, v)| v * (1.0 + rr).powf((n - 1 - i) as f64))
        .sum();
    let pv: f64 = vals
        .iter()
        .enumerate()
        .filter(|(_, v)| **v < 0.0)
        .map(|(i, v)| v / (1.0 + fr).powf(i as f64))
        .sum();
    Ok(Value::Number((fv / -pv).powf(1.0 / (n as f64 - 1.0)) - 1.0))
}

/// XNPV, XIRR
pub(super) fn xnpv(name: &str, args: &[Arg]) -> Result<Value, String> {
    // 日付つきの正味現在価値と内部利益率。日数は 365 で割る(Excel と同じ)
    let (vi, di) = if name == "XNPV" { (1, 2) } else { (0, 1) };
    let take = |i: usize| -> Vec<f64> {
        args.get(i)
            .map(|g| {
                g.values()
                    .iter()
                    .filter(|v| matches!(v, Value::Number(_)))
                    .map(|v| v.as_number())
                    .collect()
            })
            .unwrap_or_default()
    };
    let (vals, dates) = (take(vi), take(di));
    if vals.is_empty() || vals.len() != dates.len() {
        return Ok(Value::Error("#NUM!".into()));
    }
    let d0 = dates[0];
    let npv = move |r: f64| -> f64 {
        vals.iter()
            .zip(&dates)
            .map(|(v, d)| v / (1.0 + r).powf((d - d0) / 365.0))
            .sum()
    };
    if name == "XNPV" {
        let r = args.first().map(|g| g.first().as_number()).unwrap_or(0.0);
        if r <= -1.0 {
            return Ok(Value::Error("#NUM!".into()));
        }
        return Ok(Value::Number(npv(r)));
    }
    Ok(match bisect(&npv, -0.999_999, 10.0) {
        Some(r) => Value::Number(r),
        None => Value::Error("#NUM!".into()),
    })
}

/// SUMX2MY2, SUMX2PY2, SUMXMY2
pub(super) fn sumx2my2(name: &str, args: &[Arg]) -> Result<Value, String> {
    // 2つの並びを対で読む集計。長さが違えば #N/A(Excel と同じ)
    let (Some(x), Some(y)) = (args.first(), args.get(1)) else {
        return Ok(Value::Error("#VALUE!".into()));
    };
    let (xs, ys) = (x.values(), y.values());
    if xs.len() != ys.len() {
        return Ok(Value::Error("#N/A".into()));
    }
    if let Some(e) = xs.iter().chain(ys).find(|v| matches!(v, Value::Error(_))) {
        return Ok(e.clone());
    }
    let mut s = 0.0;
    for (vx, vy) in xs.iter().zip(ys) {
        // どちらかが数でない組は飛ばす(対の集計の作法)
        let (Value::Number(px), Value::Number(py)) = (vx, vy) else { continue };
        s += match name {
            "SUMX2MY2" => px * px - py * py,
            "SUMX2PY2" => px * px + py * py,
            _ => (px - py) * (px - py),
        };
    }
    Ok(Value::Number(s))
}

/// MDETERM
pub(super) fn mdeterm(args: &[Arg]) -> Result<Value, String> {
    // 行列式。正方形でなければ #VALUE!
    let Some(Arg::Rect(cols, vals)) = args.first() else {
        return Ok(Value::Error("#VALUE!".into()));
    };
    let n = *cols as usize;
    if n == 0 || vals.len() != n * n {
        return Ok(Value::Error("#VALUE!".into()));
    }
    if let Some(e) = vals.iter().find(|v| matches!(v, Value::Error(_))) {
        return Ok(e.clone());
    }
    if vals.iter().any(|v| !matches!(v, Value::Number(_))) {
        return Ok(Value::Error("#VALUE!".into()));
    }
    let mut m: Vec<f64> = vals.iter().map(|v| v.as_number()).collect();
    let mut det = 1.0f64;
    for i in 0..n {
        // 絶対値が最大の行を軸に取る(数値の安定のため)
        let p = (i..n)
            .max_by(|&r, &s| {
                m[r * n + i]
                    .abs()
                    .partial_cmp(&m[s * n + i].abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .expect("i..n は空でない");
        if m[p * n + i] == 0.0 {
            return Ok(Value::Number(0.0));
        }
        if p != i {
            for c in 0..n {
                m.swap(i * n + c, p * n + c);
            }
            det = -det;
        }
        det *= m[i * n + i];
        for r in i + 1..n {
            let f = m[r * n + i] / m[i * n + i];
            for c in i..n {
                m[r * n + c] -= f * m[i * n + c];
            }
        }
    }
    Ok(Value::Number(det))
}
