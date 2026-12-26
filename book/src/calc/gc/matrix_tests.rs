// Origin: https://github.com/storytold/gridcraft, crates/functions/src/math/tests.rs (commit 11a5711)
// Copyright (c) 2026 ArtCraft Team and the GridCraft contributors
// Licensed under MIT OR Apache-2.0; modified for officework.
// Only the tests of the functions officework took are kept.
use super::*;
use crate::calc::gc::util::testutil::*;
use CellError::{Div0, NA, Num};

fn ev1(name: &str, x: f64) -> Value {
    ev(name, vec![n(x)])
}
fn ev2(name: &str, x: f64, y: f64) -> Value {
    ev(name, vec![n(x), n(y)])
}

#[test]
fn minverse_scale_relative() {
    let big = ev("MINVERSE", vec![av(arr(vec![vec![nv(1e20), nv(0.0)], vec![nv(0.0), nv(1e20)]]))]);
    let r = rows_of(&big);
    close_tol(r[0][0].clone(), 1e-20, 1e-25);
    close_tol(r[1][1].clone(), 1e-20, 1e-25);
    let small = ev("MINVERSE", vec![av(arr(vec![vec![nv(1e-20), nv(0.0)], vec![nv(0.0), nv(1e-20)]]))]);
    let r = rows_of(&small);
    close_tol(r[0][0].clone(), 1e20, 1e10);
}

#[test]
fn matrices() {
    let a = arr(vec![vec![nv(1.0), nv(2.0)], vec![nv(3.0), nv(4.0)]]);
    let b2 = arr(vec![vec![nv(5.0), nv(6.0)], vec![nv(7.0), nv(8.0)]]);
    assert_eq!(rows_of(&ev("MMULT", vec![av(a.clone()), av(b2)])), vec![vec![nv(19.0), nv(22.0)], vec![nv(43.0), nv(50.0)]]);
    is_err(ev("MMULT", vec![av(a.clone()), av(row(&[1.0, 2.0]))]), CellError::Value);
    is_err(ev("MMULT", vec![av(arr(vec![vec![tv("x")]])), av(row(&[1.0]))]), CellError::Value);
    let inv = ev("MINVERSE", vec![av(arr(vec![vec![nv(4.0), nv(-1.0)], vec![nv(2.0), nv(0.0)]]))]);
    let r = rows_of(&inv);
    close(r[0][0].clone(), 0.0);
    close(r[0][1].clone(), 0.5);
    close(r[1][0].clone(), -1.0);
    close(r[1][1].clone(), 2.0);
    is_err(ev("MINVERSE", vec![av(arr(vec![vec![nv(1.0), nv(2.0)], vec![nv(2.0), nv(4.0)]]))]), Num);
    assert_eq!(rows_of(&ev1("MUNIT", 2.0)), vec![vec![nv(1.0), nv(0.0)], vec![nv(0.0), nv(1.0)]]);
    is_err(ev1("MUNIT", 0.0), CellError::Value);
    is_err(ev1("MUNIT", 1e6), Num);
}

fn data() -> (Value, Value) {
    let names = arr(vec![vec![tv("apple")], vec![tv("banana")], vec![tv("Apple")], vec![Value::Empty], vec![tv("cherry")]]);
    let qty = col(&[10.0, 20.0, 30.0, 40.0, 50.0]);
    (names, qty)
}
