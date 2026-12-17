//! **Tables to and from Python through the Arrow C stream interface**
//! (`__arrow_c_stream__`; SEKKEI "決め: Python との表のやり取りは Arrow",
//! 2026-10-17).
//!
//! polars, pyarrow and pandas all export this interface, so nothing here
//! imports any of them, and the Python polars version is free of the Rust
//! one. The conversion between cells and Arrow arrays lives in
//! `pivot::arrow` (the Flet window uses the same); this file only takes a
//! table out of a Python object and hands one back. Writing 40,000 cells one
//! call at a time took 12 s (the PyO3 call overhead); this hands the whole
//! table over in one call.

use std::ffi::CStr;

use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyCapsule};

use polars_arrow::array::{Array, StructArray};
use polars_arrow::datatypes::{ArrowDataType, Field};
use polars_arrow::ffi::{self, ArrowArrayStream, ArrowArrayStreamReader};

use book::Pos;
pub use pivot::arrow::{put, Frame};

/// The capsule name the Arrow PyCapsule interface fixes for a stream
const CAPSULE: &CStr = c"arrow_array_stream";

fn arrow_err(e: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(format!("Arrow のデータが読めません: {e}"))
}

/// Takes the table out of an object that exports `__arrow_c_stream__`
pub fn import(obj: &Bound<'_, PyAny>) -> PyResult<Frame> {
    if !obj.hasattr("__arrow_c_stream__")? {
        return Err(PyTypeError::new_err(format!(
            "表は Arrow で出せる物(polars・pyarrow・pandas の DataFrame)を渡してください。渡されたのは {}",
            obj.get_type().name().map(|n| n.to_string()).unwrap_or_default()
        )));
    }
    let cap = obj.call_method0("__arrow_c_stream__")?;
    let cap = cap
        .cast::<PyCapsule>()
        .map_err(|_| PyTypeError::new_err("__arrow_c_stream__ が PyCapsule を返しませんでした"))?;
    let ptr = cap.pointer_checked(Some(CAPSULE))?.cast::<ArrowArrayStream>();
    // Take the stream out of the capsule. What stays behind has no release
    // callback, so the capsule's own destructor leaves it alone and the
    // stream is released once, when the reader drops
    let stream = unsafe { std::ptr::replace(ptr.as_ptr(), ArrowArrayStream::empty()) };
    let mut reader = unsafe { ArrowArrayStreamReader::try_new(Box::new(stream)) }.map_err(arrow_err)?;
    let fields = match reader.field().dtype() {
        ArrowDataType::Struct(f) => f.clone(),
        other => return Err(arrow_err(format!("表ではありません({other:?})"))),
    };
    let mut chunks = Vec::new();
    while let Some(chunk) = unsafe { reader.next() } {
        let chunk = chunk.map_err(arrow_err)?;
        let s = chunk
            .as_any()
            .downcast_ref::<StructArray>()
            .ok_or_else(|| arrow_err("列の束が struct ではありません"))?;
        chunks.push(s.values().to_vec());
    }
    Ok(Frame { fields, chunks })
}

/// Writes the table at `origin`, the column names first when `header`.
/// Formats stay as they are; a date format is put only on a cell that has
/// none. Returns (rows, columns) written, the header counted.
pub fn write(
    sheet: &mut book::Sheet,
    f: &Frame,
    origin: Pos,
    header: bool,
    date1904: bool,
) -> PyResult<(u32, u32)> {
    pivot::arrow::write(sheet, f, origin, header, date1904).map_err(PyTypeError::new_err)
}

/// Reads the cells `a..=b` as a table. With `header`, the first row names
/// the columns (an empty cell names its column `column_N`).
pub fn read(sheet: &book::Sheet, a: Pos, b: Pos, header: bool, date1904: bool) -> PyResult<PyFrame> {
    Ok(PyFrame { frame: pivot::arrow::read(sheet, a, b, header, date1904) })
}

/// The table as Arrow arrays; `__arrow_c_stream__` exports it
#[pyclass(name = "Frame", module = "officework._sheet")]
pub struct PyFrame {
    frame: Frame,
}

impl PyFrame {
    pub fn new(frame: Frame) -> PyFrame {
        PyFrame { frame }
    }
}

#[pymethods]
impl PyFrame {
    /// The Arrow PyCapsule interface: polars, pyarrow and pandas read it
    #[pyo3(signature = (requested_schema=None))]
    fn __arrow_c_stream__<'py>(
        &self,
        py: Python<'py>,
        requested_schema: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyCapsule>> {
        let _ = requested_schema;
        let dtype = ArrowDataType::Struct(self.frame.fields.clone());
        let mut chunks = Vec::new();
        for c in &self.frame.chunks {
            let len = c.first().map_or(0, |a| a.len());
            let arrays: Vec<Box<dyn Array>> = c.iter().map(|a| a.to_boxed()).collect();
            let s = StructArray::try_new(dtype.clone(), len, arrays, None).map_err(arrow_err)?;
            chunks.push(Ok(s.boxed()));
        }
        let field = Field::new("".into(), dtype, false);
        let stream = ffi::export_iterator(Box::new(chunks.into_iter()), field);
        PyCapsule::new_with_value(py, stream, CAPSULE)
    }

    /// (rows, columns), as a DataFrame's shape
    #[getter]
    fn shape(&self) -> (usize, usize) {
        (self.frame.rows(), self.frame.fields.len())
    }

    /// The column names
    #[getter]
    fn columns(&self) -> Vec<String> {
        self.frame.fields.iter().map(|f| f.name.to_string()).collect()
    }
}

/// The table in an object that exports `__arrow_c_stream__`, as the bytes
/// of an Arrow IPC stream (what the Flet window takes over its data channel)
#[pyfunction]
pub fn frame_to_ipc<'py>(py: Python<'py>, frame: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyBytes>> {
    let f = import(frame)?;
    let bytes = pivot::arrow::to_ipc(&f).map_err(PyValueError::new_err)?;
    Ok(PyBytes::new(py, &bytes))
}

/// The bytes of an Arrow IPC stream as a table that exports
/// `__arrow_c_stream__`
#[pyfunction]
pub fn frame_from_ipc(data: &[u8]) -> PyResult<PyFrame> {
    let frame = pivot::arrow::from_ipc(data).map_err(PyValueError::new_err)?;
    Ok(PyFrame { frame })
}
