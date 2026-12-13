//! Every lecture's questions, in order: one row per question.
use tmp_scripts::*;

fn main() {
    let (out, url) = args("export_questions");
    let mut db = connect(&url);
    let lectures = lectures(&mut db);
    let mut questions: Vec<_> = questions(&mut db).into_values().collect();
    questions.sort();

    let mut csv = Csv::create(&out);
    csv.row(&["lecture_id", "lecture_label", "question_number", "question"]);
    for (lecture, number, question) in &questions {
        let label = lectures.get(lecture).map(String::as_str).unwrap_or("");
        csv.row(&[lecture.to_string(), label.to_string(), number.to_string(), question.clone()]);
    }
    eprintln!("{} questions from {} lectures -> {}", questions.len(), lectures.len(), out);
}
