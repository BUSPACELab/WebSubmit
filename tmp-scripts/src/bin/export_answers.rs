//! Every submitted answer: one row per (student, question).
use mysql::prelude::Queryable;
use mysql::Value;
use tmp_scripts::*;

fn main() {
    let (out, url) = args("export_answers");
    let mut db = connect(&url);
    let lectures = lectures(&mut db);
    let questions = questions(&mut db);
    let mut answers: Vec<(String, u64, u64, String, Value)> = db
        .query("SELECT email, lec, question_id, answer, submitted_at FROM answers")
        .expect("reading answers");
    // By lecture, then question number, then student.
    answers.sort_by_key(|(email, lec, qid, _, _)| {
        (*lec, questions.get(qid).map(|q| q.1).unwrap_or(0), email.clone())
    });

    let mut csv = Csv::create(&out);
    csv.row(&[
        "email", "lecture_id", "lecture_label", "question_number", "question_id",
        "submitted_at", "answer",
    ]);
    for (email, lec, qid, answer, submitted_at) in &answers {
        let label = lectures.get(lec).map(String::as_str).unwrap_or("");
        let number = questions.get(qid).map(|q| q.1.to_string()).unwrap_or_default();
        csv.row(&[
            email.clone(), lec.to_string(), label.to_string(), number, qid.to_string(),
            datetime(submitted_at), answer.clone(),
        ]);
    }
    eprintln!("{} answers -> {}", answers.len(), out);
}
