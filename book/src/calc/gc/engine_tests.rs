// Tests of officework (not from GridCraft): the functions taken from GridCraft, called through
// formulas of the engine (cell ranges, spilling, the date system of the workbook).

use crate::{Book, Cell, Pos, Sheet, Value};

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet { name: "表".into(), ..Default::default() };
    for (a1, v) in cells {
        s.set(Pos::parse(a1).unwrap(), Cell::input(v));
    }
    s
}

fn at(s: &Sheet, a1: &str) -> Value {
    s.value(Pos::parse(a1).unwrap())
}

fn num(v: Value) -> f64 {
    match v {
        Value::Number(x) => x,
        other => panic!("not a number: {other:?}"),
    }
}

fn near(v: Value, want: f64) {
    let x = num(v);
    assert!((x - want).abs() <= 1e-9 * want.abs().max(1.0), "got {x}, want {want}");
}

/// The documentation prints a few digits only: compare to 4 decimal digits relative
fn doc(v: Value, want: f64) {
    let x = num(v);
    assert!((x - want).abs() <= 1e-4 * want.abs().max(1.0), "got {x}, want {want}");
}

fn one(f: &str) -> Value {
    let mut s = sheet(&[("A1", f)]);
    crate::calc::recalc(&mut s);
    at(&s, "A1")
}

#[test]
fn microsoft_documentation_examples() {
    // The examples of the Microsoft documentation of each function
    doc(one("=ACCRINT(DATE(2008,3,1),DATE(2008,8,31),DATE(2008,5,1),0.1,1000,2,0)"), 16.666666666666668);
    doc(one("=ACCRINTM(DATE(2008,4,1),DATE(2008,6,15),0.1,1000,3)"), 20.547945205479452);
    doc(one("=AMORDEGRC(2400,DATE(2008,8,19),DATE(2008,12,31),300,1,0.15,1)"), 776.0);
    doc(one("=AMORLINC(2400,DATE(2008,8,19),DATE(2008,12,31),300,1,0.15,1)"), 360.0);
    doc(one("=COUPDAYBS(DATE(2011,1,25),DATE(2011,11,15),2,1)"), 71.0);
    doc(one("=COUPDAYS(DATE(2011,1,25),DATE(2011,11,15),2,1)"), 181.0);
    doc(one("=COUPDAYSNC(DATE(2011,1,25),DATE(2011,11,15),2,1)"), 110.0);
    doc(one("=COUPNCD(DATE(2011,1,25),DATE(2011,11,15),2,1)-DATE(2011,5,15)"), 0.0);
    doc(one("=COUPNUM(DATE(2007,1,25),DATE(2008,11,15),2,1)"), 4.0);
    doc(one("=COUPPCD(DATE(2011,1,25),DATE(2011,11,15),2,1)-DATE(2010,11,15)"), 0.0);
    doc(one("=DISC(DATE(2007,1,25),DATE(2007,6,15),97.975,100,1)"), 0.05242);
    doc(one("=DURATION(DATE(2008,1,1),DATE(2016,1,1),0.08,0.09,2,1)"), 5.993775);
    doc(one("=MDURATION(DATE(2008,1,1),DATE(2016,1,1),0.08,0.09,2,1)"), 5.73567);
    doc(one("=INTRATE(DATE(2008,2,15),DATE(2008,5,15),1000000,1014420,2)"), 0.05768);
    doc(one("=PRICE(DATE(2008,2,15),DATE(2017,11,15),0.0575,0.065,100,2,0)"), 94.63436162);
    doc(one("=YIELD(DATE(2008,2,15),DATE(2016,11,15),0.0575,95.04287,100,2,0)"), 0.065);
    doc(one("=PRICEDISC(DATE(2008,2,16),DATE(2008,3,1),0.0525,100,2)"), 99.79583333);
    doc(one("=PRICEMAT(DATE(2008,2,15),DATE(2008,4,13),DATE(2007,11,11),0.061,0.061,0)"), 99.98449888);
    doc(one("=RECEIVED(DATE(2008,2,15),DATE(2008,5,15),1000000,0.0575,2)"), 1014584.654);
    doc(one("=TBILLEQ(DATE(2008,3,31),DATE(2008,6,1),0.0914)"), 0.094151494);
    doc(one("=TBILLPRICE(DATE(2008,3,31),DATE(2008,6,1),0.09)"), 98.45);
    doc(one("=TBILLYIELD(DATE(2008,3,31),DATE(2008,6,1),98.45)"), 0.091417);
    doc(one("=YIELDDISC(DATE(2008,2,16),DATE(2008,3,1),99.795,100,2)"), 0.052823);
    doc(one("=YIELDMAT(DATE(2008,3,15),DATE(2008,11,3),DATE(2007,11,8),0.0625,100.0123,0)"), 0.060954);
    doc(one("=ODDFPRICE(DATE(2008,11,11),DATE(2021,3,1),DATE(2008,10,15),DATE(2009,3,1),0.0785,0.0625,100,2,1)"), 113.597717);
    doc(one("=ODDFYIELD(DATE(2008,11,11),DATE(2021,3,1),DATE(2008,10,15),DATE(2009,3,1),0.0575,84.5,100,2,0)"), 0.0772);
    doc(one("=ODDLPRICE(DATE(2008,2,7),DATE(2008,6,15),DATE(2007,10,15),0.0375,0.0405,100,2,0)"), 99.87828);
    doc(one("=ODDLYIELD(DATE(2008,4,20),DATE(2008,6,15),DATE(2007,12,24),0.0375,99.875,100,2,0)"), 0.045192);
}

#[test]
fn statistics_over_cell_ranges() {
    let s = {
        let mut s = sheet(&[
            ("A1", "3"), ("A2", "4"), ("A3", "5"), ("A4", "8"), ("A5", "9"), ("A6", "1"), ("A7", "2"), ("A8", "4"), ("A9", "5"),
            ("B1", "6"), ("B2", "19"), ("B3", "3"), ("B4", "2"), ("B5", "14"), ("B6", "4"), ("B7", "5"), ("B8", "17"), ("B9", "1"),
            ("C1", "=T.TEST(A1:A9,B1:B9,2,1)"),
            ("C2", "=TTEST(A1:A9,B1:B9,1,3)"),
            ("C3", "=COVAR(A1:A9,B1:B9)"),
            ("C4", "=F.TEST(A1:A9,B1:B9)"),
            ("C5", "=Z.TEST(A1:A9,4)"),
            ("C6", "=EXPONDIST(A1,0.5,TRUE)"),
        ]);
        crate::calc::recalc(&mut s);
        s
    };
    near(at(&s, "C1"), 0.196015784925282);
    near(at(&s, "C2"), 0.101146961684339);
    assert!(matches!(at(&s, "C3"), Value::Number(_)));
    assert!(matches!(at(&s, "C4"), Value::Number(_)));
    assert!(matches!(at(&s, "C5"), Value::Number(_)));
    near(at(&s, "C6"), 1.0 - (-1.5f64).exp());
}

#[test]
fn array_answers_spill() {
    // LINEST over cell ranges: the answer is one row (slope, intercept) and spills to the right
    let mut s = sheet(&[
        ("A1", "1"), ("A2", "9"), ("A3", "5"), ("A4", "7"),
        ("B1", "0"), ("B2", "4"), ("B3", "2"), ("B4", "3"),
        ("D1", "=LINEST(A1:A4,B1:B4)"),
        ("D3", "=MMULT({1,3;7,2},{2,4;6,0})"),
        ("D6", "=MUNIT(2)"),
        ("D9", "=FREQUENCY({79,85,78,85,50,81,95,88,97},{70,79,89})"),
    ]);
    crate::calc::recalc(&mut s);
    near(at(&s, "D1"), 2.0);
    near(at(&s, "E1"), 1.0);
    near(at(&s, "D3"), 20.0);
    near(at(&s, "E3"), 4.0);
    near(at(&s, "D4"), 26.0);
    near(at(&s, "E4"), 28.0);
    near(at(&s, "D6"), 1.0);
    near(at(&s, "E6"), 0.0);
    near(at(&s, "E7"), 1.0);
    near(at(&s, "D9"), 1.0);
    near(at(&s, "D10"), 2.0);
    near(at(&s, "D11"), 4.0);
    near(at(&s, "D12"), 2.0);
}

#[test]
fn a_grid_function_in_one_value_place_gives_its_top_left_element() {
    near(one("=SUM(MMULT({1;2;3},{1,2,3}))"), 36.0);
    near(one("=INDEX(MINVERSE({4,-1;2,0}),2,2)"), 2.0);
    assert_eq!(one("=MINVERSE({1,2;2,4})"), Value::Error("#NUM!".into()));
    assert_eq!(one("=MMULT({1,2,3},{1,2,3})"), Value::Error("#VALUE!".into()));
}

#[test]
fn the_date_system_of_the_workbook_reaches_the_functions() {
    // The same formulas give the same answers in the 1900 and the 1904 system
    // when the dates come from DATE(); a serial number written in a cell does not
    let formulas = [
        "=ACCRINTM(DATE(2008,4,1),DATE(2008,6,15),0.1,1000,3)",
        "=COUPNCD(DATE(2011,1,25),DATE(2011,11,15),2,1)-DATE(2011,5,15)",
        "=PRICE(DATE(2008,2,15),DATE(2017,11,15),0.0575,0.065,100,2,0)",
        "=ODDFPRICE(DATE(2008,11,11),DATE(2021,3,1),DATE(2008,10,15),DATE(2009,3,1),0.0785,0.0625,100,2,1)",
    ];
    for f in formulas {
        let mut a = Book { sheets: vec![sheet(&[("A1", f)])], ..Default::default() };
        let mut b = Book { sheets: vec![sheet(&[("A1", f)])], date1904: true, ..Default::default() };
        crate::calc::recalc_book(&mut a, 0);
        crate::calc::recalc_book(&mut b, 0);
        let (x, y) = (num(at(&a.sheets[0], "A1")), num(at(&b.sheets[0], "A1")));
        assert!((x - y).abs() < 1e-9, "{f}: 1900 gives {x}, 1904 gives {y}");
    }
    // A serial number: 39508 is 2008-03-01 in the 1900 system, 2008-03-01 minus 1462 days in 1904
    let f = "=ACCRINTM(39508,39583,0.1,1000,3)";
    let mut a = Book { sheets: vec![sheet(&[("A1", f)])], ..Default::default() };
    let mut b = Book { sheets: vec![sheet(&[("A1", "=ACCRINTM(38046,38121,0.1,1000,3)")])], date1904: true, ..Default::default() };
    crate::calc::recalc_book(&mut a, 0);
    crate::calc::recalc_book(&mut b, 0);
    near(at(&a.sheets[0], "A1"), num(at(&b.sheets[0], "A1")));
}

#[test]
fn errors_are_the_ones_of_excel() {
    assert_eq!(one("=PRICE(DATE(2017,11,15),DATE(2008,2,15),0.0575,0.065,100,2,0)"), Value::Error("#NUM!".into()));
    assert_eq!(one("=PRICE(DATE(2008,2,15),DATE(2017,11,15),0.0575,0.065,100,3,0)"), Value::Error("#NUM!".into()));
    assert_eq!(one("=PRICE(\"x\",DATE(2017,11,15),0.0575,0.065,100,2,0)"), Value::Error("#VALUE!".into()));
    assert_eq!(one("=LOGINV(1.5,0,1)"), Value::Error("#NUM!".into()));
    assert_eq!(one("=LINEST({1,2},{1,2,3})"), Value::Error("#REF!".into()));
}

#[test]
fn answers_of_excel_where_it_differs_from_the_textbook() {
    // Values of Excel 16.0 build 20625, taken on 2026-11-25 (test/function_answers.tsv has many more).
    // PRICE and DURATION take DSC = E - A, so a settlement on a coupon date counts a whole period for the bases 2 and 3.
    near(one("=PRICE(DATE(2008,2,15),DATE(2017,11,15),0.0575,0.065,100,4,3)"), 94.61509395213766);
    near(one("=PRICE(DATE(2008,2,15),DATE(2017,11,15),0.0575,0.065,100,2,2)"), 94.63656403002507);
    // The odd-last-period functions measure a quasi-coupon period by its real length for the bases 1 to 3.
    near(one("=ODDLPRICE(DATE(2008,2,7),DATE(2008,6,15),DATE(2007,10,15),0.0375,0.0405,100,4,3)"), 99.87856732991554);
    near(one("=ODDLPRICE(DATE(2008,2,7),DATE(2008,6,15),DATE(2007,10,15),0.0375,0.0405,100,1,2)"), 99.87916768152911);
    // The odd-first-period functions count a whole quasi period as 1 and use 365/f for the rest (basis 3).
    near(one("=ODDFPRICE(DATE(2008,11,11),DATE(2021,3,1),DATE(2008,10,15),DATE(2009,3,1),0.0785,0.0625,100,4,3)"), 113.6499583527928);
    // PRICEMAT with basis 1 uses one year length (the one YEARFRAC finds for issue to settlement).
    near(one("=PRICEMAT(DATE(2008,2,15),DATE(2008,4,13),DATE(2007,11,11),0.061,0.061,1)"), 99.98459776456947);
    // Treasury bills: the limit is DATE(year + 1, month, day), which rolls 29 February over to 1 March.
    near(one("=TBILLEQ(DATE(2008,1,31),DATE(2009,1,31),0.0914)"), 0.09994537588135577);
    near(one("=TBILLPRICE(DATE(2008,2,29),DATE(2009,3,1),0.0914)"), 90.70766666666667);
    assert_eq!(one("=TBILLPRICE(DATE(2008,3,31),DATE(2009,4,1),0.0914)"), Value::Error("#NUM!".into()));
    // February 1900 has a 29th day in Excel (serial 60), so 28 February to 1 March are two days.
    near(one("=ACCRINTM(DATE(1900,2,28),DATE(1900,3,1),0.1,1000,3)"), 0.547945205479452);
    near(one("=DISC(DATE(1900,2,28),DATE(1900,3,1),99,100,1)"), 1.8250000000000015);
    // AMORDEGRC: #NUM! up to a life of 2 years, then the half-and-rest step in the last two periods.
    assert_eq!(one("=AMORDEGRC(2400,DATE(2008,8,19),DATE(2008,12,31),300,1,0.5,1)"), Value::Error("#NUM!".into()));
    near(one("=AMORDEGRC(2400,DATE(2008,8,19),DATE(2008,12,31),300,1,0.4,1)"), 937.0);
    near(one("=AMORDEGRC(2400,DATE(2008,8,19),DATE(2008,12,31),0,3,0.2,1)"), 369.0);
    near(one("=AMORDEGRC(2400,DATE(2008,8,19),DATE(2008,12,31),0,2,0.3,1)"), 551.0);
}
