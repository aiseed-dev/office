import sys, datetime as dt, decimal
import pyarrow as pa, pyarrow.parquet as pq
out = sys.argv[1]
n = int(sys.argv[2]) if len(sys.argv) > 2 else 5000
t = pa.table({
    "品名": [f"品目{i % 50}" for i in range(n)],
    "数量": [i if i % 7 else None for i in range(n)],
    "単価": [i * 1.5 for i in range(n)],
    "日付": [dt.date(2026, 1, 1) + dt.timedelta(days=i % 300) for i in range(n)],
    "時刻": [dt.datetime(2026, 1, 1, 9, 0) + dt.timedelta(minutes=i) for i in range(n)],
    "済": [i % 2 == 0 for i in range(n)],
    "備考": [None if i % 3 else f"メモ {i}" for i in range(n)],
})
for comp in ["snappy", "gzip", "zstd", "lz4", "brotli", "none"]:
    pq.write_table(t, f"{out}/pa_{comp}.parquet", compression=comp)
pq.write_table(t, f"{out}/pa_v2pages.parquet", data_page_version="2.0")
pq.write_table(t, f"{out}/pa_v1format.parquet", version="1.0")
pq.write_table(t, f"{out}/pa_nodict.parquet", use_dictionary=False)
pq.write_table(t, f"{out}/pa_smallgroups.parquet", row_group_size=700, data_page_size=4096)
pq.write_table(t, f"{out}/pa_index.parquet", write_page_index=True, write_statistics=True)
pq.write_table(t.slice(0, 0), f"{out}/pa_norows.parquet")
t2 = pa.table({"小数": pa.array([decimal.Decimal("1.25"), None], pa.decimal128(10, 2)),
               "大文字列": pa.array(["a", "b"], pa.large_string()),
               "分類": pa.array(["x", "y"]).dictionary_encode(),
               "i8": pa.array([1, -2], pa.int8()), "u64": pa.array([1, 2], pa.uint64()),
               "f32": pa.array([1.5, None], pa.float32()),
               "ts_ms_utc": pa.array([dt.datetime(2026, 1, 1, 9), None], pa.timestamp("ms", tz="UTC")),
               "time": pa.array([dt.time(9, 30), None], pa.time64("us")),
               "dur": pa.array([dt.timedelta(hours=30), None], pa.duration("us")),
               })
pq.write_table(t2, f"{out}/pa_types.parquet")
t3 = pa.table({"名前": ["a"], "リスト": pa.array([[1, 2]], pa.list_(pa.int64()))})
pq.write_table(t3, f"{out}/pa_nested.parquet")
try:
    import pandas as pd
    df = pd.DataFrame({"a": [1.0, float("nan"), 3.0], "b": ["x", None, "z"], "c": pd.to_datetime(["2026-01-01", None, "2026-01-03"])})
    df.to_parquet(f"{out}/pandas_default.parquet")
    print("pandas", pd.__version__)
except Exception as e:
    print("no pandas:", e)
print("pyarrow", pa.__version__)
