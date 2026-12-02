use serde::Serialize;
use serde_json::Value;
use std::error::Error;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

fn csv_field(value: &Value) -> String {
    let text = match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    if text.contains([',', '"', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

/// Writes `<stem>.jsonl` (one JSON object per line) and `<stem>.csv` with a header row.
pub fn write_records<T: Serialize>(
    directory: &Path,
    stem: &str,
    records: &[T],
) -> Result<(), Box<dyn Error>> {
    write_records_with_csv_exclusions(directory, stem, records, &[])
}

pub fn write_records_with_csv_exclusions<T: Serialize>(
    directory: &Path,
    stem: &str,
    records: &[T],
    csv_exclusions: &[&str],
) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(directory)?;
    let mut jsonl = BufWriter::new(File::create(directory.join(format!("{stem}.jsonl")))?);
    let mut csv = BufWriter::new(File::create(directory.join(format!("{stem}.csv")))?);
    let mut header: Option<Vec<String>> = None;
    for record in records {
        let value = serde_json::to_value(record)?;
        writeln!(jsonl, "{value}")?;
        let object = value.as_object().ok_or("record is not an object")?;
        let columns = header.get_or_insert_with(|| {
            object
                .keys()
                .filter(|column| !csv_exclusions.contains(&column.as_str()))
                .cloned()
                .collect()
        });
        if csv.stream_position_is_start() {
            writeln!(csv, "{}", columns.join(","))?;
        }
        let row: Vec<String> = columns
            .iter()
            .map(|column| csv_field(object.get(column).unwrap_or(&Value::Null)))
            .collect();
        writeln!(csv, "{}", row.join(","))?;
    }
    jsonl.flush()?;
    csv.flush()?;
    Ok(())
}

trait StartOfStream {
    fn stream_position_is_start(&mut self) -> bool;
}

impl StartOfStream for BufWriter<File> {
    fn stream_position_is_start(&mut self) -> bool {
        use std::io::Seek;
        self.stream_position().is_ok_and(|position| position == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct Record {
        in_csv: u64,
        json_only: Vec<u64>,
    }

    #[test]
    fn csv_exclusions_do_not_change_jsonl_records() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "payments-record-output-{}-{nonce}",
            std::process::id()
        ));

        write_records_with_csv_exclusions(
            &directory,
            "records",
            &[Record {
                in_csv: 7,
                json_only: vec![1, 2],
            }],
            &["json_only"],
        )
        .unwrap();

        let jsonl = std::fs::read_to_string(directory.join("records.jsonl")).unwrap();
        let record: Value = serde_json::from_str(jsonl.trim()).unwrap();
        assert_eq!(record["json_only"], serde_json::json!([1, 2]));
        assert_eq!(
            std::fs::read_to_string(directory.join("records.csv")).unwrap(),
            "in_csv\n7\n"
        );

        std::fs::remove_dir_all(directory).unwrap();
    }
}
