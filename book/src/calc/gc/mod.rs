//! Worksheet functions taken from GridCraft (MIT OR Apache-2.0), 2026-11-25.
//!
//! Origin: https://github.com/storytold/gridcraft, crates/functions and crates/core, commit 11a5711
//! (2026-11-20). Copyright (c) 2026 ArtCraft Team and the GridCraft contributors. Licensed under
//! MIT OR Apache-2.0; modified for officework. The licence text is in NOTICE.md.
//!
//! ## What is here
//!
//! GridCraft's source files are copied with the smallest change that lets them compile in this
//! crate: `gridcraft_core::` and `crate::` paths point at this module, serde derives are removed,
//! registrations of functions officework does not take are deleted. The algorithms are unchanged.
//! Only the functions in [`NAMES`] are reachable from the engine (the rest of the copied helper
//! code is not used, hence `allow(dead_code)`).
//!
//! * `core`      GridCraft's `Value` / `CellError` / `Array` / `DateSystem` and date serials
//! * `util`, `special`, `lift`   argument coercion, special functions, automatic array lifting
//! * `stat`      regression, statistical tests, distributions
//! * `matrix`    MMULT, MINVERSE, MUNIT
//! * `financial` bonds and securities (price, yield, coupon dates, odd periods, depreciation)
//!
//! ## The adapter (this file)
//!
//! officework's engine passes `funcs::Arg` (one value, or a rectangle of values with its column
//! count) and `book::Value` (errors are strings). `eval` converts them:
//!
//! * `Arg::One(v)` becomes a literal argument, `Arg::Rect` and `Arg::Union` become a reference
//!   argument holding an array (a union is joined into one column).
//! * Errors are mapped by their text (`#N/A` to `CellError::NA`, and so on).
//! * The workbook's date system (1900 or 1904) goes to the functions through [`Ctx`].
//! * The answer is `Scalar` or `Grid`. A function that returns an array (LINEST, TREND, MMULT,
//!   FREQUENCY ...) is listed in `run::ARRAY_FNS`, so its answer spills; any other function used in
//!   a place that wants one value gets the top-left element.
//! * Automatic lifting (a range where a scalar is expected) is GridCraft's own `lift` code and
//!   gives an array answer, which is cut to the top-left element in a one-value place.

#![allow(dead_code, unused_imports, clippy::all)]

use std::collections::HashMap;
use std::sync::OnceLock;

use self::core::{Array, CellError, DateSystem, Value};


/// Builds a [`FnSpec`] whose implementation returns `Result<Value, CellError>`.
macro_rules! f {
    ($name:literal, $min:expr, $max:expr, $cat:ident, $scal:expr, $sig:literal, $desc:literal, $imp:expr) => {
        $crate::calc::gc::FnSpec {
            name: $name,
            min_args: $min,
            max_args: $max,
            category: $crate::calc::gc::Category::$cat,
            volatile: false,
            scalar_args: $scal,
            value_args: &[],
            signature: $sig,
            description: $desc,
            imp: {
                fn w(a: &[$crate::calc::gc::Arg], c: &mut dyn $crate::calc::gc::Ctx) -> $crate::calc::gc::core::Value {
                    $crate::calc::gc::util::finish(($imp)(a, c))
                }
                w
            },
        }
    };
}

pub(crate) mod core;
pub(crate) mod financial;
pub(crate) mod lift;
pub(crate) mod matrix;
pub(crate) mod special;
pub(crate) mod stat;
pub(crate) mod util;

/// An evaluated argument. Ranges arrive as `Value::Array` with `from_ref = true`.
#[derive(Clone, Debug)]
pub struct Arg {
    pub value: Value,
    pub from_ref: bool,
    /// A written argument whose value came out blank: given, not omitted.
    pub blank_value: bool,
}

impl Arg {
    pub fn val(value: impl Into<Value>) -> Arg {
        Arg { value: value.into(), from_ref: false, blank_value: false }
    }
    pub fn reference(value: impl Into<Value>) -> Arg {
        Arg { value: value.into(), from_ref: true, blank_value: false }
    }
}

/// Services a function may need from the host.
pub trait Ctx {
    fn date_system(&self) -> DateSystem;
    fn now_serial(&self) -> f64;
    fn random(&mut self) -> f64;
}

pub type FnImpl = fn(&[Arg], &mut dyn Ctx) -> Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Financial,
    MathTrig,
    Statistical,
    Compatibility,
}

pub struct FnSpec {
    pub name: &'static str,
    pub min_args: usize,
    pub max_args: usize,
    pub category: Category,
    pub volatile: bool,
    pub scalar_args: &'static [bool],
    pub value_args: &'static [bool],
    pub signature: &'static str,
    pub description: &'static str,
    pub imp: FnImpl,
}

impl std::fmt::Debug for FnSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FnSpec").field("name", &self.name).finish()
    }
}

impl FnSpec {
    pub fn is_scalar_arg(&self, i: usize) -> bool {
        match self.scalar_args.get(i) {
            Some(b) => *b,
            None => self.scalar_args.last().copied().unwrap_or(false),
        }
    }
    pub fn is_value_arg(&self, i: usize) -> bool {
        match self.value_args.get(i) {
            Some(b) => *b,
            None => self.value_args.last().copied().unwrap_or(false),
        }
    }
    pub fn accepts(&self, n: usize) -> bool {
        (self.min_args..=self.max_args).contains(&n) && n <= 255
    }
}

pub(crate) const VAR: usize = usize::MAX;

/// Rows of values a function that returns a grid gives back.
pub(crate) fn matrix_specs() -> Vec<FnSpec> {
    vec![
        f!("MMULT", 2, 2, MathTrig, util::A, "MMULT(array1, array2)", "Matrix product of two arrays.", matrix::mmult),
        f!("MINVERSE", 1, 1, MathTrig, util::A, "MINVERSE(array)", "Inverse of a square matrix.", matrix::minverse),
        f!("MUNIT", 1, 1, MathTrig, util::S, "MUNIT(dimension)", "Identity matrix of the given size.", matrix::munit),
    ]
}

fn registry() -> &'static (Vec<FnSpec>, HashMap<&'static str, usize>) {
    static REG: OnceLock<(Vec<FnSpec>, HashMap<&str, usize>)> = OnceLock::new();
    REG.get_or_init(|| {
        let mut v: Vec<FnSpec> = Vec::new();
        for list in [matrix_specs(), stat::specs(), financial::specs()] {
            v.extend(list);
        }
        for s in &mut v {
            s.value_args = lift::value_args(s.name);
        }
        let mut map = HashMap::with_capacity(v.len());
        for (i, s) in v.iter().enumerate() {
            map.entry(s.name).or_insert(i);
        }
        (v, map)
    })
}

/// Looks a function up by its upper-case name.
pub fn lookup(name: &str) -> Option<&'static FnSpec> {
    let (v, map) = registry();
    map.get(name).and_then(|&i| v.get(i))
}

/// Every function taken from GridCraft.
pub fn all() -> &'static [FnSpec] {
    &registry().0
}

/// Calls a function with array lifting applied. Wrong arity gives `#VALUE!`.
pub fn call(spec: &FnSpec, args: &[Arg], ctx: &mut dyn Ctx) -> Value {
    if !spec.accepts(args.len()) {
        return Value::Error(CellError::Value);
    }
    lift::call_lifted(spec, args, ctx)
}

// ---------------------------------------------------------------------------------------------
// The adapter to officework's engine
// ---------------------------------------------------------------------------------------------

/// Functions whose answer is a grid (they spill). `run::ARRAY_FNS` must list them.
pub(super) const GRID_FNS: &[&str] = &["LINEST", "LOGEST", "TREND", "GROWTH", "FREQUENCY", "MMULT", "MINVERSE", "MUNIT"];

/// What a GridCraft function answered.
pub(super) enum Answer {
    Scalar(crate::Value),
    Grid(Vec<Vec<crate::Value>>),
}

struct HostCtx {
    sys: DateSystem,
}

impl Ctx for HostCtx {
    fn date_system(&self) -> DateSystem {
        self.sys
    }
    fn now_serial(&self) -> f64 {
        0.0
    }
    fn random(&mut self) -> f64 {
        super::funcs::rand01()
    }
}

fn to_gc(v: &crate::Value) -> Value {
    match v {
        crate::Value::Empty => Value::Empty,
        crate::Value::Number(n) => Value::Number(*n),
        crate::Value::Text(s) => Value::text(s.as_str()),
        crate::Value::Bool(b) => Value::Bool(*b),
        crate::Value::Error(e) => CellError::parse(e).map_or(Value::Error(CellError::Value), Value::Error),
        crate::Value::Zoned { serial, .. } => Value::Number(*serial),
    }
}

fn from_gc(v: &Value) -> crate::Value {
    match v {
        Value::Empty => crate::Value::Number(0.0),
        Value::Number(n) => crate::Value::Number(*n),
        Value::Text(s) => crate::Value::Text(s.to_string()),
        Value::Bool(b) => crate::Value::Bool(*b),
        Value::Error(e) => crate::Value::Error(e.as_str().to_string()),
        Value::Array(a) => a.data.first().map_or(crate::Value::Empty, from_gc),
    }
}

fn arg_to_gc(a: &super::funcs::Arg) -> Arg {
    use super::funcs::Arg as FA;
    let rect = |cols: usize, vals: &[crate::Value]| -> Value {
        let cols = cols.max(1);
        let rows = vals.len() / cols;
        if rows == 0 {
            return Value::Error(CellError::Value);
        }
        Array::new(rows, cols, vals.iter().take(rows * cols).map(to_gc).collect())
            .map_or(Value::Error(CellError::Value), Value::from)
    };
    match a {
        FA::One(v) | FA::Cell(v) => Arg::val(to_gc(v)),
        FA::Rect(cols, vals) => Arg::reference(rect(*cols as usize, vals)),
        FA::Union(_, vals) => Arg::reference(rect(1, vals)),
    }
}

/// Answers `name` when it is one of the functions taken from GridCraft; `None` otherwise.
pub(super) fn eval(name: &str, args: &[super::funcs::Arg], date1904: bool) -> Option<Answer> {
    let spec = lookup(name)?;
    let gargs: Vec<Arg> = args.iter().map(arg_to_gc).collect();
    let sys = if date1904 { DateSystem::D1904 } else { DateSystem::D1900 };
    let out = call(spec, &gargs, &mut HostCtx { sys });
    Some(match out {
        Value::Array(a) if GRID_FNS.contains(&name) => Answer::Grid(
            (0..a.rows)
                .map(|r| (0..a.cols).map(|c| a.get(r, c).map_or(crate::Value::Empty, from_gc)).collect())
                .collect(),
        ),
        other => Answer::Scalar(from_gc(&other)),
    })
}

#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod matrix_tests;
