//! Throwaway scripts to export WebSubmit data to CSV:
//!
//!   cargo run -p tmp-scripts --bin export_questions -- questions.csv
//!   cargo run -p tmp-scripts --bin export_answers -- answers.csv
//!
//! Both read the K9db at mysql://root:password@127.0.0.1:10001/ unless given
//! `--db <url>`. Queries name their columns, so they work on the deployed
//! schema and on the one with deadlines.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};

use mysql::prelude::Queryable;
use mysql::{Conn, Opts, Value};

pub const DEFAULT_DB: &str = "mysql://root:password@127.0.0.1:10001/";

/// `<out.csv> [--db <url>]`, as (output path, database url).
pub fn args(usage: &str) -> (String, String) {
    let mut out = None;
    let mut db = DEFAULT_DB.to_string();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--db" {
            db = args.next().unwrap_or_else(|| fail(usage));
        } else if out.is_none() && !arg.starts_with('-') {
            out = Some(arg);
        } else {
            fail(usage);
        }
    }
    (out.unwrap_or_else(|| fail(usage)), db)
}

fn fail(usage: &str) -> ! {
    eprintln!("usage: {} <out.csv> [--db <url>]  (default {})", usage, DEFAULT_DB);
    std::process::exit(1);
}

pub fn connect(url: &str) -> Conn {
    Conn::new(Opts::from_url(url).expect("bad --db url")).expect("cannot connect to K9db")
}

/// Lecture labels by id.
pub fn lectures(db: &mut Conn) -> HashMap<u64, String> {
    db.query_map("SELECT id, label FROM lectures", |(id, label): (u64, String)| (id, label))
        .expect("reading lectures")
        .into_iter()
        .collect()
}

/// Questions by id, as (lecture id, question number, question).
pub fn questions(db: &mut Conn) -> HashMap<u64, (u64, u64, String)> {
    db.query_map(
        "SELECT id, lecture_id, question_number, question FROM questions",
        |(id, lecture, number, question): (u64, u64, u64, String)| (id, (lecture, number, question)),
    )
    .expect("reading questions")
    .into_iter()
    .collect()
}

/// A datetime column as "YYYY-MM-DD HH:MM:SS", or empty if NULL.
pub fn datetime(value: &Value) -> String {
    match value {
        Value::Date(y, mo, d, h, mi, s, _) => {
            format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, mo, d, h, mi, s)
        }
        Value::NULL => String::new(),
        other => other.as_sql(true).trim_matches('\'').to_string(),
    }
}

/// Writes RFC 4180 CSV: every field quoted, quotes doubled.
pub struct Csv(BufWriter<File>);

impl Csv {
    pub fn create(path: &str) -> Csv {
        Csv(BufWriter::new(File::create(path).expect("cannot create output file")))
    }

    pub fn row<S: AsRef<str>>(&mut self, fields: &[S]) {
        let line: Vec<String> = fields
            .iter()
            .map(|f| format!("\"{}\"", f.as_ref().replace('"', "\"\"")))
            .collect();
        write!(self.0, "{}\r\n", line.join(",")).expect("writing output");
    }
}
