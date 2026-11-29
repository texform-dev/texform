use arrow_array::cast::AsArray;
use arrow_array::{Array, GenericStringArray, OffsetSizeTrait};
use arrow_schema::DataType;
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const LFS_POINTER_PREFIX: &[u8] = b"version https://git-lfs.github.com/spec/v1";
const FORMULA_ID_COLUMN: &str = "formula_id";
const FORMULA_COLUMN: &str = "formula";
const RECORD_BATCH_SIZE: usize = 8_192;
const INDEXED_SLICE_BATCH_SIZE: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaRecord {
    pub formula_id: String,
    pub formula: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedFormula {
    pub formula_row: u32,
    pub formula: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DataFileStatus {
    Ready,
    Missing,
    LfsPointer,
}

pub fn check_data_file(path: &Path) -> DataFileStatus {
    if !path.exists() {
        return DataFileStatus::Missing;
    }

    let mut buffer = [0_u8; 128];
    if let Ok(mut file) = File::open(path)
        && let Ok(read) = file.read(&mut buffer)
        && buffer[..read].starts_with(LFS_POINTER_PREFIX)
    {
        return DataFileStatus::LfsPointer;
    }

    DataFileStatus::Ready
}

pub fn formula_row_count(path: &Path) -> Result<usize, Box<dyn std::error::Error>> {
    let file = File::open(path)?;
    let builder = ParquetRecordBatchReaderBuilder::try_new(file)?;
    Ok(builder.metadata().file_metadata().num_rows() as usize)
}

fn apply_row_slice(
    mut builder: ParquetRecordBatchReaderBuilder<File>,
    offset: usize,
    limit: Option<usize>,
) -> Result<Option<ParquetRecordBatchReaderBuilder<File>>, Box<dyn std::error::Error>> {
    // Narrow to the row groups overlapping [offset, offset + limit) so large chunked
    // scans stay O(chunk) instead of decoding every preceding row group.
    let end_exclusive = limit.map(|l| offset.saturating_add(l));
    if end_exclusive == Some(offset) {
        return Ok(None);
    }
    let metadata = builder.metadata().clone();
    let mut skipped_rows = 0_usize;
    let mut cursor = 0_usize;
    let mut row_groups = Vec::new();
    for (idx, rg) in metadata.row_groups().iter().enumerate() {
        let rg_rows = usize::try_from(rg.num_rows())?;
        let rg_end = cursor.saturating_add(rg_rows);
        if rg_end <= offset {
            skipped_rows = rg_end;
        } else if end_exclusive.is_none_or(|end| cursor < end) {
            row_groups.push(idx);
        } else {
            break;
        }
        cursor = rg_end;
    }
    if row_groups.is_empty() {
        return Ok(None);
    }
    builder = builder.with_row_groups(row_groups);
    let local_offset = offset - skipped_rows;
    if local_offset > 0 {
        builder = builder.with_offset(local_offset);
    }
    if let Some(limit) = limit {
        builder = builder.with_limit(limit);
    }
    Ok(Some(builder))
}

pub fn read_formula_record_batches<F>(
    path: &Path,
    offset: usize,
    limit: Option<usize>,
    mut on_batch: F,
) -> Result<usize, Box<dyn std::error::Error>>
where
    F: FnMut(Vec<FormulaRecord>) -> Result<(), Box<dyn std::error::Error>>,
{
    let file = File::open(path)?;
    let mut builder =
        ParquetRecordBatchReaderBuilder::try_new(file)?.with_batch_size(RECORD_BATCH_SIZE);

    let parquet_schema = builder.parquet_schema().clone();
    let find_root_leaf = |name: &str| {
        parquet_schema
            .columns()
            .iter()
            .position(|col| col.path().parts() == [name])
    };
    if let (Some(id_idx), Some(formula_idx)) = (
        find_root_leaf(FORMULA_ID_COLUMN),
        find_root_leaf(FORMULA_COLUMN),
    ) {
        builder = builder.with_projection(ProjectionMask::leaves(
            &parquet_schema,
            [id_idx, formula_idx],
        ));
    }

    let Some(builder) = apply_row_slice(builder, offset, limit)? else {
        return Ok(0);
    };
    let reader = builder.build()?;

    let mut total_records = 0_usize;
    for batch in reader {
        let batch = batch?;
        let formula_id_column = batch.column_by_name(FORMULA_ID_COLUMN).ok_or_else(|| {
            format!(
                "column '{FORMULA_ID_COLUMN}' not found in {}",
                path.display()
            )
        })?;
        let formula_column = batch
            .column_by_name(FORMULA_COLUMN)
            .ok_or_else(|| format!("column '{FORMULA_COLUMN}' not found in {}", path.display()))?;

        let mut records = Vec::with_capacity(batch.num_rows());
        match (formula_id_column.data_type(), formula_column.data_type()) {
            (DataType::Utf8, DataType::Utf8) => collect_records(
                formula_id_column.as_string::<i32>(),
                formula_column.as_string::<i32>(),
                &mut records,
            ),
            (DataType::LargeUtf8, DataType::LargeUtf8) => collect_records(
                formula_id_column.as_string::<i64>(),
                formula_column.as_string::<i64>(),
                &mut records,
            ),
            (formula_id_type, formula_type) => {
                return Err(format!(
                    "columns '{FORMULA_ID_COLUMN}' and '{FORMULA_COLUMN}' in {} must both be Utf8 or LargeUtf8, got {formula_id_type:?} and {formula_type:?}",
                    path.display()
                )
                .into())
            }
        }

        if !records.is_empty() {
            total_records += records.len();
            on_batch(records)?;
        }
    }

    Ok(total_records)
}

/// Stream formulas with their 0-based physical row index in the source parquet.
/// Projects only the `formula` column so counter dumps avoid decoding unused ID strings.
pub fn read_indexed_formula_batches<F>(
    path: &Path,
    offset: usize,
    limit: Option<usize>,
    mut on_batch: F,
) -> Result<usize, Box<dyn std::error::Error>>
where
    F: FnMut(Vec<IndexedFormula>) -> Result<(), Box<dyn std::error::Error>>,
{
    let file = File::open(path)?;
    let mut builder =
        ParquetRecordBatchReaderBuilder::try_new(file)?.with_batch_size(RECORD_BATCH_SIZE);

    let parquet_schema = builder.parquet_schema().clone();
    if let Some(formula_idx) = parquet_schema
        .columns()
        .iter()
        .position(|col| col.path().parts() == [FORMULA_COLUMN])
    {
        builder = builder.with_projection(ProjectionMask::leaves(&parquet_schema, [formula_idx]));
    }

    let Some(builder) = apply_row_slice(builder, offset, limit)? else {
        return Ok(0);
    };
    let reader = builder.build()?;

    let mut total_records = 0_usize;
    let mut next_row = offset;
    for batch in reader {
        let batch = batch?;
        let formula_column = batch
            .column_by_name(FORMULA_COLUMN)
            .ok_or_else(|| format!("column '{FORMULA_COLUMN}' not found in {}", path.display()))?;

        let batch_rows = batch.num_rows();
        let last_row = next_row
            .checked_add(batch_rows)
            .ok_or("source parquet row index overflow")?;
        if last_row > u32::MAX as usize + 1 {
            return Err(format!(
                "source parquet {} exceeds u32 formula_row capacity ({last_row} rows)",
                path.display()
            )
            .into());
        }

        let mut records = Vec::with_capacity(batch_rows);
        match formula_column.data_type() {
            DataType::Utf8 => {
                collect_indexed_formulas(formula_column.as_string::<i32>(), next_row, &mut records)
            }
            DataType::LargeUtf8 => {
                collect_indexed_formulas(formula_column.as_string::<i64>(), next_row, &mut records)
            }
            formula_type => return Err(format!(
                "column '{FORMULA_COLUMN}' in {} must be Utf8 or LargeUtf8, got {formula_type:?}",
                path.display()
            )
            .into()),
        }
        next_row = last_row;

        if !records.is_empty() {
            total_records += records.len();
            on_batch(records)?;
        }
    }

    Ok(total_records)
}

/// Stream formulas with their 0-based physical row index without allocating per-formula `String`s.
/// Each callback invocation borrows `(formula_row, formula)` slices directly from the Arrow batch.
pub fn read_indexed_formula_slices<F>(
    path: &Path,
    offset: usize,
    limit: Option<usize>,
    mut on_batch: F,
) -> Result<usize, Box<dyn std::error::Error>>
where
    F: FnMut(&[(u32, &str)]) -> Result<(), Box<dyn std::error::Error>>,
{
    let file = File::open(path)?;
    let mut builder =
        ParquetRecordBatchReaderBuilder::try_new(file)?.with_batch_size(INDEXED_SLICE_BATCH_SIZE);

    let parquet_schema = builder.parquet_schema().clone();
    if let Some(formula_idx) = parquet_schema
        .columns()
        .iter()
        .position(|col| col.path().parts() == [FORMULA_COLUMN])
    {
        builder = builder.with_projection(ProjectionMask::leaves(&parquet_schema, [formula_idx]));
    }

    let Some(builder) = apply_row_slice(builder, offset, limit)? else {
        return Ok(0);
    };
    let reader = builder.build()?;

    let mut total_records = 0_usize;
    let mut next_row = offset;
    for batch in reader {
        let batch = batch?;
        let formula_column = batch
            .column_by_name(FORMULA_COLUMN)
            .ok_or_else(|| format!("column '{FORMULA_COLUMN}' not found in {}", path.display()))?;

        let batch_rows = batch.num_rows();
        let last_row = next_row
            .checked_add(batch_rows)
            .ok_or("source parquet row index overflow")?;
        if last_row > u32::MAX as usize + 1 {
            return Err(format!(
                "source parquet {} exceeds u32 formula_row capacity ({last_row} rows)",
                path.display()
            )
            .into());
        }

        let mut records: Vec<(u32, &str)> = Vec::with_capacity(batch_rows);
        match formula_column.data_type() {
            DataType::Utf8 => collect_indexed_formula_slices(
                formula_column.as_string::<i32>(),
                next_row,
                &mut records,
            ),
            DataType::LargeUtf8 => collect_indexed_formula_slices(
                formula_column.as_string::<i64>(),
                next_row,
                &mut records,
            ),
            formula_type => return Err(format!(
                "column '{FORMULA_COLUMN}' in {} must be Utf8 or LargeUtf8, got {formula_type:?}",
                path.display()
            )
            .into()),
        }
        next_row = last_row;

        if !records.is_empty() {
            total_records += records.len();
            on_batch(&records)?;
        }
    }

    Ok(total_records)
}

fn collect_indexed_formula_slices<'a, O: OffsetSizeTrait>(
    formulas: &'a GenericStringArray<O>,
    base_row: usize,
    records: &mut Vec<(u32, &'a str)>,
) {
    if formulas.null_count() == 0 {
        for index in 0..formulas.len() {
            records.push(((base_row + index) as u32, formulas.value(index)));
        }
        return;
    }
    for index in 0..formulas.len() {
        if formulas.is_null(index) {
            continue;
        }
        records.push(((base_row + index) as u32, formulas.value(index)));
    }
}

fn collect_indexed_formulas<O: OffsetSizeTrait>(
    formulas: &GenericStringArray<O>,
    base_row: usize,
    records: &mut Vec<IndexedFormula>,
) {
    for index in 0..formulas.len() {
        if formulas.is_null(index) {
            continue;
        }
        records.push(IndexedFormula {
            formula_row: (base_row + index) as u32,
            formula: formulas.value(index).to_string(),
        });
    }
}

fn collect_records<O: OffsetSizeTrait>(
    formula_ids: &GenericStringArray<O>,
    formulas: &GenericStringArray<O>,
    records: &mut Vec<FormulaRecord>,
) {
    debug_assert_eq!(formula_ids.len(), formulas.len());

    for index in 0..formula_ids.len() {
        if formula_ids.is_null(index) || formulas.is_null(index) {
            continue;
        }

        records.push(FormulaRecord {
            formula_id: formula_ids.value(index).to_string(),
            formula: formulas.value(index).to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow_array::{Int64Array, RecordBatch, StringArray};
    use arrow_schema::{Field, Schema};
    use parquet::arrow::ArrowWriter;
    use parquet::file::properties::WriterProperties;
    use std::sync::Arc;

    #[test]
    fn reads_exact_slice_across_row_groups_with_extra_columns() {
        let tmp = tempfile::Builder::new()
            .suffix(".parquet")
            .tempfile()
            .unwrap();
        let schema = Arc::new(Schema::new(vec![
            Field::new("formula_id", DataType::Utf8, false),
            Field::new("formula", DataType::Utf8, false),
            Field::new("extra", DataType::Int64, false),
        ]));
        let props = WriterProperties::builder()
            .set_max_row_group_row_count(Some(4))
            .build();
        let mut writer = ArrowWriter::try_new(
            File::create(tmp.path()).unwrap(),
            schema.clone(),
            Some(props),
        )
        .unwrap();
        for start in [0_usize, 4, 8] {
            let ids: Vec<String> = (start..start + 4).map(|i| format!("id_{i}")).collect();
            let formulas: Vec<String> = (start..start + 4).map(|i| format!("x_{i}")).collect();
            let extra: Vec<i64> = (start..start + 4).map(|i| i as i64).collect();
            let batch = RecordBatch::try_new(
                schema.clone(),
                vec![
                    Arc::new(StringArray::from(ids)),
                    Arc::new(StringArray::from(formulas)),
                    Arc::new(Int64Array::from(extra)),
                ],
            )
            .unwrap();
            writer.write(&batch).unwrap();
            writer.flush().unwrap();
        }
        writer.close().unwrap();

        let mut got = Vec::new();
        let count = read_formula_record_batches(tmp.path(), 5, Some(5), |batch| {
            got.extend(batch);
            Ok(())
        })
        .unwrap();
        assert_eq!(count, 5);
        let ids: Vec<&str> = got.iter().map(|r| r.formula_id.as_str()).collect();
        assert_eq!(ids, vec!["id_5", "id_6", "id_7", "id_8", "id_9"]);

        let mut past_end = Vec::new();
        let past_count = read_formula_record_batches(tmp.path(), 12, Some(4), |batch| {
            past_end.extend(batch);
            Ok(())
        })
        .unwrap();
        assert_eq!(past_count, 0);
        assert!(past_end.is_empty());

        let mut indexed = Vec::new();
        let indexed_count = read_indexed_formula_batches(tmp.path(), 5, Some(5), |batch| {
            indexed.extend(batch);
            Ok(())
        })
        .unwrap();
        assert_eq!(indexed_count, 5);
        assert_eq!(
            indexed,
            (5..10)
                .map(|i| IndexedFormula {
                    formula_row: i as u32,
                    formula: format!("x_{i}"),
                })
                .collect::<Vec<_>>()
        );
    }
}
