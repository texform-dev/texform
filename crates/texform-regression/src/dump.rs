//! Counter aggregation for corpus target-frequency analysis.
//!
//! Walks a parsed [`Ast`] and counts occurrences of each `(kind, mode, name)`
//! tuple where `kind` is "cmd", "env", or "char". Command-like nodes
//! contribute as command or character targets according to the builtin specs;
//! environment nodes contribute as environment targets.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use arrow_array::builder::StringBuilder;
use arrow_array::{Array, ArrayRef, RecordBatch, UInt32Array};
use arrow_schema::{DataType, Field, Schema};
use parquet::arrow::ArrowWriter;
use parquet::basic::{Compression, ZstdLevel};
use parquet::file::metadata::KeyValue;
use parquet::file::properties::WriterProperties;
use rustc_hash::FxHashMap;
use texform_core::ast::Ast;
use texform_interface::syntax_node::ContentMode;

pub use texform_core::target_counter::{
    TargetCounter as FormulaCounter, TargetCounterKey, TargetKind as Kind, count_ast,
    visit_ast_targets,
};

pub const COUNTER_MAP_SCHEMA_VERSION: &str = "2";
pub const META_SCHEMA_VERSION: &str = "texform.counter_map.schema_version";
pub const META_DATASET: &str = "texform.counter_map.dataset";
pub const META_EMITTED_FORMULAS: &str = "texform.counter_map.emitted_formulas";
pub const META_SCANNED_FORMULAS: &str = "texform.counter_map.scanned_formulas";
pub const META_SKIPPED_PARSE: &str = "texform.counter_map.skipped_parse";
pub const META_SKIPPED_EMPTY: &str = "texform.counter_map.skipped_empty";
pub const META_ROW_OFFSET: &str = "texform.counter_map.row_offset";
pub const META_TEXFORM_COMMIT: &str = "texform.counter_map.texform_commit";
pub const META_COUNTED_AT: &str = "texform.counter_map.counted_at";
pub const META_CORPUS_SNAPSHOT: &str = "texform.counter_map.corpus_snapshot";

/// Summary and provenance metadata written to the Parquet file footer so downstream
/// consumers can read per-part totals and verify source identity in O(1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterFileMetadata {
    pub dataset: String,
    pub emitted_formulas: usize,
    pub scanned_formulas: usize,
    pub skipped_parse: usize,
    pub skipped_empty: usize,
    pub row_offset: usize,
    pub texform_commit: String,
    pub counted_at: String,
    pub corpus_snapshot: String,
}

/// Deterministic SHA-256 fingerprint over file size and Parquet footer bytes
/// (Thrift FileMetaData + length + magic). Avoids hashing multi-gigabyte data pages
/// while remaining independent of filesystem mtimes and sensitive to schema, row counts,
/// and per-column statistics.
pub fn parquet_fingerprint(path: &Path) -> Result<String, std::io::Error> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut hasher = Sha256::new();
    if size >= 12 {
        file.seek(SeekFrom::End(-8))?;
        let mut trailer = [0_u8; 8];
        file.read_exact(&mut trailer)?;
        let footer_len = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        if &trailer[4..8] == b"PAR1" && u64::from(footer_len) + 8 <= size {
            let start = size - 8 - u64::from(footer_len);
            file.seek(SeekFrom::Start(start))?;
            let mut footer = vec![0_u8; footer_len as usize + 8];
            file.read_exact(&mut footer)?;
            hasher.update(b"parquet-footer-v1\0");
            hasher.update(size.to_string().as_bytes());
            hasher.update(b"\0");
            hasher.update(&footer);
            return Ok(hasher.finish_hex());
        }
    }
    file.seek(SeekFrom::Start(0))?;
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finish_hex())
}

/// Current UTC timestamp formatted as RFC 3339 / ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn utc_iso8601_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_unix_utc(secs)
}

fn format_unix_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Minimal FIPS 180-4 SHA-256 implementation to avoid adding a crypto crate dependency
/// solely for Parquet footer fingerprinting.
struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0_u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (&k, &word) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().expect("64-byte slice");
            Self::compress(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finish_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

fn mode_str(mode: ContentMode) -> &'static str {
    match mode {
        ContentMode::Math => "math",
        ContentMode::Text => "text",
    }
}

/// Append-only row buffer used by the dump bin. `formula_row` is the 0-based physical
/// row index in the source corpus parquet; target entries come from a `FormulaCounter`
/// or directly from a parsed [`Ast`].
pub struct RowBuffer {
    formula_row: Vec<u32>,
    name: StringBuilder,
    kind: Vec<Kind>,
    mode: Vec<ContentMode>,
    count: Vec<u32>,
}

impl Default for RowBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl RowBuffer {
    pub fn new() -> Self {
        Self {
            formula_row: Vec::new(),
            name: StringBuilder::new(),
            kind: Vec::new(),
            mode: Vec::new(),
            count: Vec::new(),
        }
    }

    pub fn with_capacity(rows: usize) -> Self {
        Self {
            formula_row: Vec::with_capacity(rows),
            name: StringBuilder::with_capacity(rows, rows.saturating_mul(8)),
            kind: Vec::with_capacity(rows),
            mode: Vec::with_capacity(rows),
            count: Vec::with_capacity(rows),
        }
    }

    pub fn len(&self) -> usize {
        self.formula_row.len()
    }

    pub fn is_empty(&self) -> bool {
        self.formula_row.is_empty()
    }

    #[inline]
    fn push_row(
        &mut self,
        formula_row: u32,
        name: &str,
        kind: Kind,
        mode: ContentMode,
        count: u32,
    ) {
        self.formula_row.push(formula_row);
        self.name.append_value(name);
        self.kind.push(kind);
        self.mode.push(mode);
        self.count.push(count);
    }

    /// Append all target counts under the given source corpus row index.
    pub fn extend_from_counter(&mut self, formula_row: u32, counter: &FormulaCounter) {
        for (key, count) in &counter.counts {
            self.push_row(formula_row, &key.name, key.kind, key.mode, *count);
        }
    }

    /// Count targets in `ast` and append them directly without allocating per-target
    /// `String` keys or a temporary `HashMap` for the common small-formula case.
    /// Returns `true` when at least one target row was appended.
    pub fn extend_from_ast(&mut self, formula_row: u32, ast: &Ast) -> bool {
        const SMALL_CAP: usize = 16;
        let mut small: [(Kind, ContentMode, &str, u32); SMALL_CAP] =
            [(Kind::Cmd, ContentMode::Math, "", 0); SMALL_CAP];
        let mut small_len = 0_usize;
        let mut overflow: Option<FxHashMap<(Kind, ContentMode, &str), u32>> = None;

        visit_ast_targets(ast, |kind, mode, name| {
            if let Some(map) = overflow.as_mut() {
                *map.entry((kind, mode, name)).or_insert(0) += 1;
                return;
            }
            for entry in &mut small[..small_len] {
                if entry.0 == kind && entry.1 == mode && entry.2 == name {
                    entry.3 += 1;
                    return;
                }
            }
            if small_len < SMALL_CAP {
                small[small_len] = (kind, mode, name, 1);
                small_len += 1;
            } else {
                let mut map =
                    FxHashMap::with_capacity_and_hasher(SMALL_CAP * 2, Default::default());
                for &(k, m, n, c) in &small[..small_len] {
                    map.insert((k, m, n), c);
                }
                *map.entry((kind, mode, name)).or_insert(0) += 1;
                overflow = Some(map);
            }
        });

        if let Some(map) = overflow {
            for ((kind, mode, name), count) in map {
                self.push_row(formula_row, name, kind, mode, count);
            }
            return true;
        }
        if small_len == 0 {
            return false;
        }
        for &(kind, mode, name, count) in &small[..small_len] {
            self.push_row(formula_row, name, kind, mode, count);
        }
        true
    }

    pub fn merge(&mut self, mut other: RowBuffer) {
        if other.is_empty() {
            return;
        }
        self.formula_row.extend_from_slice(&other.formula_row);
        let names = other.name.finish();
        for index in 0..names.len() {
            self.name.append_value(names.value(index));
        }
        self.kind.extend_from_slice(&other.kind);
        self.mode.extend_from_slice(&other.mode);
        self.count.extend_from_slice(&other.count);
    }

    fn schema() -> Arc<Schema> {
        Arc::new(Schema::new(vec![
            Field::new("formula_row", DataType::UInt32, false),
            Field::new("name", DataType::Utf8, false),
            Field::new("kind", DataType::Utf8, false),
            Field::new("mode", DataType::Utf8, false),
            Field::new("count", DataType::UInt32, false),
        ]))
    }

    fn into_record_batch(mut self) -> Result<RecordBatch, Box<dyn std::error::Error>> {
        let rows = self.formula_row.len();
        let schema = Self::schema();
        let formula_row: ArrayRef = Arc::new(UInt32Array::from(self.formula_row));
        let name: ArrayRef = Arc::new(self.name.finish());

        let mut kind_builder = StringBuilder::with_capacity(rows, rows.saturating_mul(4));
        for kind in self.kind {
            kind_builder.append_value(kind.as_str());
        }
        let kind: ArrayRef = Arc::new(kind_builder.finish());

        let mut mode_builder = StringBuilder::with_capacity(rows, rows.saturating_mul(4));
        for mode in self.mode {
            mode_builder.append_value(mode_str(mode));
        }
        let mode: ArrayRef = Arc::new(mode_builder.finish());

        let count: ArrayRef = Arc::new(UInt32Array::from(self.count));
        Ok(RecordBatch::try_new(
            schema,
            vec![formula_row, name, kind, mode, count],
        )?)
    }
}

/// Streaming parquet writer for `RowBuffer` chunks.
pub struct ParquetRowWriter {
    writer: ArrowWriter<File>,
    rows_written: usize,
}

impl ParquetRowWriter {
    pub fn try_new(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let schema = RowBuffer::schema();
        let file = File::create(path)?;
        let props = WriterProperties::builder()
            .set_compression(Compression::ZSTD(ZstdLevel::try_new(3)?))
            .build();
        let writer = ArrowWriter::try_new(file, schema, Some(props))?;
        Ok(Self {
            writer,
            rows_written: 0,
        })
    }

    pub fn write_buffer(&mut self, buffer: RowBuffer) -> Result<(), Box<dyn std::error::Error>> {
        if buffer.is_empty() {
            return Ok(());
        }
        let batch = buffer.into_record_batch()?;
        self.write_batch(&batch)
    }

    // ArrowWriter cuts row groups at its configured `max_row_group_size` (default 1M rows),
    // so callers only need to feed batches.
    pub fn write_batch(&mut self, batch: &RecordBatch) -> Result<(), Box<dyn std::error::Error>> {
        self.rows_written += batch.num_rows();
        self.writer.write(batch)?;
        Ok(())
    }

    pub fn finish(
        mut self,
        metadata: &CounterFileMetadata,
    ) -> Result<usize, Box<dyn std::error::Error>> {
        for (key, value) in [
            (META_SCHEMA_VERSION, COUNTER_MAP_SCHEMA_VERSION.to_string()),
            (META_DATASET, metadata.dataset.clone()),
            (META_EMITTED_FORMULAS, metadata.emitted_formulas.to_string()),
            (META_SCANNED_FORMULAS, metadata.scanned_formulas.to_string()),
            (META_SKIPPED_PARSE, metadata.skipped_parse.to_string()),
            (META_SKIPPED_EMPTY, metadata.skipped_empty.to_string()),
            (META_ROW_OFFSET, metadata.row_offset.to_string()),
            (META_TEXFORM_COMMIT, metadata.texform_commit.clone()),
            (META_COUNTED_AT, metadata.counted_at.clone()),
            (META_CORPUS_SNAPSHOT, metadata.corpus_snapshot.clone()),
        ] {
            self.writer
                .append_key_value_metadata(KeyValue::new(key.to_string(), value));
        }
        self.writer.close()?;
        Ok(self.rows_written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
    use texform_core::parse::{ParseConfig, ParseContext};

    fn key(kind: Kind, mode: ContentMode, name: &str) -> TargetCounterKey {
        TargetCounterKey {
            kind,
            mode,
            name: name.to_string(),
        }
    }

    fn count_formula(src: &str) -> FormulaCounter {
        let mut scratch = texform_core::parse::ParseScratch::default();
        ParseContext::shared()
            .parse_ast_complete_with_scratch(src, &ParseConfig::default(), &mut scratch)
            .expect("parser returned no result");
        let mut counter = FormulaCounter::default();
        count_ast(&scratch.ast, &mut counter);
        counter
    }

    #[test]
    fn empty_for_pure_chars() {
        let counter = count_formula("1 + 2");
        assert!(
            counter.is_empty(),
            "expected empty, got {:?}",
            counter.counts
        );
    }

    #[test]
    fn counts_command_in_args() {
        let counter = count_formula(r"\frac{a}{b}");
        assert_eq!(
            counter
                .counts
                .get(&key(Kind::Cmd, ContentMode::Math, "frac")),
            Some(&1)
        );
    }

    #[test]
    fn counts_infix_command() {
        let counter = count_formula(r"{a \over b}");
        assert_eq!(
            counter
                .counts
                .get(&key(Kind::Cmd, ContentMode::Math, "over")),
            Some(&1)
        );
    }

    #[test]
    fn counts_environment() {
        let counter = count_formula(r"\begin{matrix}a & b\\c & d\end{matrix}");
        assert_eq!(
            counter
                .counts
                .get(&key(Kind::Env, ContentMode::Math, "matrix")),
            Some(&1)
        );
    }

    #[test]
    fn counts_nested_args_recursively() {
        let counter = count_formula(r"\sqrt{\frac{a}{b}}");
        assert_eq!(
            counter
                .counts
                .get(&key(Kind::Cmd, ContentMode::Math, "sqrt")),
            Some(&1)
        );
        assert_eq!(
            counter
                .counts
                .get(&key(Kind::Cmd, ContentMode::Math, "frac")),
            Some(&1)
        );
    }

    #[test]
    fn aggregates_repeated_names() {
        let counter = count_formula(r"\alpha + \alpha + \alpha");
        assert_eq!(
            counter
                .counts
                .get(&key(Kind::Char, ContentMode::Math, "alpha")),
            Some(&3)
        );
    }

    #[test]
    fn separates_same_command_by_content_mode() {
        let counter = count_formula(r"\bf{x} + \text{\bf y}");
        assert_eq!(
            counter.counts.get(&key(Kind::Cmd, ContentMode::Math, "bf")),
            Some(&1)
        );
        assert_eq!(
            counter.counts.get(&key(Kind::Cmd, ContentMode::Text, "bf")),
            Some(&1)
        );
    }

    #[test]
    fn row_buffer_extends_from_counter() {
        use arrow_array::cast::AsArray;
        use arrow_array::types::UInt32Type;

        let mut counter = FormulaCounter::default();
        counter.bump(Kind::Cmd, ContentMode::Math, "frac");
        counter.bump(Kind::Cmd, ContentMode::Math, "frac");
        counter.bump(Kind::Env, ContentMode::Math, "matrix");

        let mut buf = RowBuffer::new();
        buf.extend_from_counter(42, &counter);
        assert_eq!(buf.len(), 2);

        let batch = buf.into_record_batch().unwrap();
        let rows = batch.column(0).as_primitive::<UInt32Type>();
        let names = batch.column(1).as_string::<i32>();
        let kinds = batch.column(2).as_string::<i32>();
        let modes = batch.column(3).as_string::<i32>();
        let counts = batch.column(4).as_primitive::<UInt32Type>();

        let frac_row = (0..batch.num_rows())
            .position(|i| names.value(i) == "frac")
            .expect("expected frac row");
        assert_eq!(rows.value(frac_row), 42);
        assert_eq!(kinds.value(frac_row), "cmd");
        assert_eq!(modes.value(frac_row), "math");
        assert_eq!(counts.value(frac_row), 2);

        let matrix_row = (0..batch.num_rows())
            .position(|i| names.value(i) == "matrix")
            .expect("expected matrix row");
        assert_eq!(rows.value(matrix_row), 42);
        assert_eq!(kinds.value(matrix_row), "env");
        assert_eq!(modes.value(matrix_row), "math");
        assert_eq!(counts.value(matrix_row), 1);
    }

    #[test]
    fn row_buffer_extend_from_ast_matches_counter_including_overflow() {
        use arrow_array::cast::AsArray;
        use arrow_array::types::UInt32Type;
        use std::collections::BTreeMap;

        // >16 distinct commands to exercise the small-buffer -> FxHashMap spill path.
        let src = r"\alpha + \beta + \gamma + \delta + \epsilon + \zeta + \eta + \theta + \iota + \kappa + \lambda + \mu + \nu + \xi + \pi + \rho + \sigma + \tau + \alpha + \frac{a}{b}";
        let mut scratch = texform_core::parse::ParseScratch::default();
        assert!(ParseContext::shared().parse_ast_clean_with_scratch(
            src,
            &ParseConfig::default(),
            &mut scratch
        ));

        let mut counter = FormulaCounter::default();
        count_ast(&scratch.ast, &mut counter);
        let mut from_counter = RowBuffer::new();
        from_counter.extend_from_counter(9, &counter);

        let mut from_ast = RowBuffer::new();
        assert!(from_ast.extend_from_ast(9, &scratch.ast));

        let extract = |buf: RowBuffer| {
            let batch = buf.into_record_batch().unwrap();
            let rows = batch.column(0).as_primitive::<UInt32Type>();
            let names = batch.column(1).as_string::<i32>();
            let kinds = batch.column(2).as_string::<i32>();
            let modes = batch.column(3).as_string::<i32>();
            let counts = batch.column(4).as_primitive::<UInt32Type>();
            let mut out = BTreeMap::new();
            for i in 0..batch.num_rows() {
                out.insert(
                    (
                        rows.value(i),
                        names.value(i).to_string(),
                        kinds.value(i).to_string(),
                        modes.value(i).to_string(),
                    ),
                    counts.value(i),
                );
            }
            out
        };

        assert_eq!(extract(from_ast), extract(from_counter));
    }

    #[test]
    fn row_buffer_round_trips_via_parquet() {
        use parquet::file::reader::{FileReader, SerializedFileReader};

        let tmp = tempfile::Builder::new()
            .suffix(".parquet")
            .tempfile()
            .unwrap();

        let mut counter = FormulaCounter::default();
        counter.bump(Kind::Cmd, ContentMode::Math, "frac");
        counter.bump(Kind::Env, ContentMode::Math, "matrix");

        let mut buf = RowBuffer::new();
        buf.extend_from_counter(7, &counter);
        let mut writer = ParquetRowWriter::try_new(tmp.path()).unwrap();
        writer.write_buffer(buf).unwrap();
        let meta = CounterFileMetadata {
            dataset: "linxy".to_string(),
            emitted_formulas: 1,
            scanned_formulas: 3,
            skipped_parse: 1,
            skipped_empty: 1,
            row_offset: 0,
            texform_commit: "0123456789abcdef0123456789abcdef01234567".to_string(),
            counted_at: "2026-11-29T12:00:00Z".to_string(),
            corpus_snapshot: "deadbeef".to_string(),
        };
        writer.finish(&meta).unwrap();

        let file = std::fs::File::open(tmp.path()).unwrap();
        let reader = ParquetRecordBatchReaderBuilder::try_new(file)
            .unwrap()
            .build()
            .unwrap();
        let mut total_rows = 0_usize;
        for batch in reader {
            let batch = batch.unwrap();
            total_rows += batch.num_rows();
            let schema = batch.schema();
            let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
            assert_eq!(names, vec!["formula_row", "name", "kind", "mode", "count"],);
        }
        assert_eq!(total_rows, 2);

        let pq_reader =
            SerializedFileReader::new(std::fs::File::open(tmp.path()).unwrap()).unwrap();
        let kv = pq_reader
            .metadata()
            .file_metadata()
            .key_value_metadata()
            .expect("expected key_value_metadata");
        let get = |key: &str| {
            kv.iter()
                .find(|entry| entry.key == key)
                .and_then(|entry| entry.value.as_deref())
        };
        assert_eq!(get(META_SCHEMA_VERSION), Some(COUNTER_MAP_SCHEMA_VERSION));
        assert_eq!(get(META_DATASET), Some("linxy"));
        assert_eq!(get(META_EMITTED_FORMULAS), Some("1"));
        assert_eq!(get(META_SCANNED_FORMULAS), Some("3"));
        assert_eq!(get(META_SKIPPED_PARSE), Some("1"));
        assert_eq!(get(META_SKIPPED_EMPTY), Some("1"));
        assert_eq!(get(META_ROW_OFFSET), Some("0"));
        assert_eq!(
            get(META_TEXFORM_COMMIT),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(get(META_COUNTED_AT), Some("2026-11-29T12:00:00Z"));
        assert_eq!(get(META_CORPUS_SNAPSHOT), Some("deadbeef"));
    }

    #[test]
    fn sha256_matches_fips_vectors_and_utc_formatter() {
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            h.finish_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut empty = Sha256::new();
        empty.update(b"");
        assert_eq!(
            empty.finish_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
