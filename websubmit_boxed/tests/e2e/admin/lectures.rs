//! Adding a lecture, and editing its title and presenters.
use chrono::{NaiveDate, NaiveDateTime};
use rocket::http::Status;

use crate::e2e::common::*;

#[test]
fn the_add_lecture_form_is_admin_only() {
    let admin = client(ADMIN);
    let body = ok_body(admin.get("/admin/lec/add").dispatch());
    assert!(body.contains("Admin: add lecture"));
    assert!(body.contains("name=\"lec_id\""));
    assert!(body.contains("name=\"lec_label\""));
    assert!(body.contains("type=\"datetime-local\""));
    assert!(body.contains("name=\"lec_deadline\""));

    let student = client(ALEX);
    let response = student.get("/admin/lec/add").dispatch();
    assert_ne!(response.status(), Status::Ok);

    let response = post(&student, "/admin/lec/add", "lec_id=90&lec_label=Sneaky&lec_deadline=2030-01-01T16%3A00%3A00Z");
    assert_ne!(response.status(), Status::Ok);
    assert!(lecture_label(90).is_none(), "a student added a lecture");
}

#[test]
fn the_admin_can_add_a_lecture() {
    let admin = client(ADMIN);
    let response = post(&admin, "/admin/lec/add", "lec_id=91&lec_label=Added+lecture&lec_deadline=2030-01-01T16%3A00%3A00Z");
    assert_eq!(response.status(), Status::SeeOther);
    assert_eq!(response.headers().get_one("Location"), Some("/leclist"));

    assert_eq!(lecture_label(91), Some(String::from("Added lecture")));

    // A lecture with no questions still shows up, with a zero denominator.
    let body = ok_body(admin.get("/leclist").dispatch());
    assert!(body.contains("<a href=\"/questions/91\">Added lecture</a> (0/0)"));
}

#[test]
fn a_lecture_deadline_is_stored_in_utc() {
    let admin = client(ADMIN);

    // As the form's script sends it: already UTC.
    let response = post(
        &admin,
        "/admin/lec/add",
        "lec_id=88&lec_label=Deadline+in+UTC&lec_deadline=2026-09-17T15%3A00%3A00.000Z",
    );
    assert_eq!(response.status(), Status::SeeOther);
    assert_eq!(lecture_deadline(88), Some(utc(2026, 9, 17, 15, 0)));

    // Any other offset is converted: 11am in New York in November is 4pm UTC.
    let response = post(
        &admin,
        "/admin/lec/add",
        "lec_id=89&lec_label=Deadline+with+offset&lec_deadline=2026-11-03T11%3A00%3A00-05%3A00",
    );
    assert_eq!(response.status(), Status::SeeOther);
    assert_eq!(lecture_deadline(89), Some(utc(2026, 11, 3, 16, 0)));
}

#[test]
fn a_lecture_needs_a_deadline_with_a_timezone() {
    let admin = client(ADMIN);
    for body in [
        // No deadline at all.
        "lec_id=87&lec_label=No+deadline",
        // Empty: what the form sends if its script did not run.
        "lec_id=87&lec_label=No+deadline&lec_deadline=",
        // No offset, so no way to know what moment it means.
        "lec_id=87&lec_label=No+deadline&lec_deadline=2026-09-17T11%3A00",
        "lec_id=87&lec_label=No+deadline&lec_deadline=not+a+date",
    ] {
        let response = post(&admin, "/admin/lec/add", body);
        assert_ne!(response.status(), Status::SeeOther, "accepted {}", body);
    }
    assert!(lecture_label(87).is_none(), "a lecture was added without a deadline");
}

#[test]
fn the_lecture_admin_page_shows_its_questions_and_presenters() {
    let admin = client(ADMIN);
    let body = ok_body(admin.get("/admin/lec/1").dispatch());

    assert!(body.contains("Lecture 1 admin"));
    assert!(body.contains("value=\"Lecture 1\""));
    assert!(body.contains(&format!("name=\"lec_presenters\" value=\"{}\"", CORINN)));
    assert!(body.contains("1: Lecture 1 question 1"));
    assert!(body.contains("2: Lecture 1 question 2"));
    for id in question_ids(1) {
        assert!(body.contains(&format!("href=\"/admin/lec/1/{}\"", id)));
    }
}

#[test]
fn the_lecture_admin_page_shows_and_changes_the_deadline() {
    let admin = client(ADMIN);
    post(
        &admin,
        "/admin/lec/add",
        "lec_id=86&lec_label=Deadline+edits&lec_deadline=2026-09-17T15%3A00%3A00Z",
    );

    // The page carries the current deadline in UTC, for its script to show
    // in the browser's timezone and to fill in the picker.
    let body = ok_body(admin.get("/admin/lec/86").dispatch());
    assert!(body.contains("type=\"datetime-local\""));
    assert!(body.contains("name=\"lec_deadline\" id=\"lec_deadline\" type=\"hidden\" value=\"2026-09-17T15:00:00Z\""));

    // 11am in New York in November is 4pm UTC.
    let response = post(
        &admin,
        "/admin/lec/edit/86",
        "lec_name=Deadline+edits&lec_deadline=2026-11-03T11%3A00%3A00-05%3A00&lec_presenters=",
    );
    assert_eq!(response.status(), Status::SeeOther);
    assert_eq!(lecture_deadline(86), Some(utc(2026, 11, 3, 16, 0)));
    assert_eq!(lecture_label(86), Some(String::from("Deadline edits")));

    let body = ok_body(admin.get("/admin/lec/86").dispatch());
    assert!(body.contains("value=\"2026-11-03T16:00:00Z\""));
}

#[test]
fn an_edit_without_a_valid_deadline_changes_nothing() {
    let admin = client(ADMIN);
    post(
        &admin,
        "/admin/lec/add",
        "lec_id=85&lec_label=Kept+as+is&lec_deadline=2026-09-17T15%3A00%3A00Z",
    );
    for deadline in ["", "2026-09-17T11%3A00", "not+a+date"] {
        let response = post(
            &admin,
            "/admin/lec/edit/85",
            format!(
                "lec_name=Changed&lec_deadline={}&lec_presenters={}",
                deadline,
                urlencode(CORINN)
            ),
        );
        assert_ne!(response.status(), Status::SeeOther, "accepted {:?}", deadline);
    }
    assert_eq!(lecture_label(85), Some(String::from("Kept as is")));
    assert_eq!(lecture_deadline(85), Some(utc(2026, 9, 17, 15, 0)));
    assert!(presenters(85).is_empty());
}

#[test]
fn the_lecture_admin_page_is_closed_to_students() {
    let student = client(SARAH);
    let response = student.get("/admin/lec/1").dispatch();
    assert_ne!(response.status(), Status::Ok);
}

#[test]
fn editing_a_lecture_sets_its_title_and_replaces_its_presenters() {
    let admin = client(ADMIN);
    post(&admin, "/admin/lec/add", "lec_id=92&lec_label=Before+edit&lec_deadline=2030-01-01T16%3A00%3A00Z");
    post(&admin, "/admin/lec/92", "q_prompt=Lecture+92+question");

    // Alex (neither Sarah nor Allen) answers, so lecture 92 has real content:
    // an empty lecture has nothing for Sesame's AnswerAccessPolicy to refuse,
    // so the presenter check below would trivially (and wrongly) pass.
    let alex = client(ALEX);
    post(
        &alex,
        "/questions/92",
        answers_body(&question_ids(92), "Alex's answer for lecture 92"),
    );

    let response = post(
        &admin,
        "/admin/lec/edit/92",
        format!(
            "lec_name=After+edit&lec_deadline=2030-01-01T16%3A00%3A00Z&lec_presenters={},{}",
            urlencode(SARAH),
            urlencode(ALLEN)
        ),
    );
    assert_eq!(response.status(), Status::SeeOther);
    assert_eq!(response.headers().get_one("Location"), Some("/admin/lec/92"));

    assert_eq!(lecture_label(92), Some(String::from("After edit")));
    assert_eq!(presenters(92), vec![String::from(SARAH), String::from(ALLEN)]);

    // Sarah can now read lecture 92's answers as its presenter.
    let sarah = client(SARAH);
    assert_eq!(
        sarah.get("/answers/presenters/92").dispatch().status(),
        Status::Ok
    );

    // Editing again replaces the presenter list wholesale.
    post(
        &admin,
        "/admin/lec/edit/92",
        format!("lec_name=After+edit&lec_deadline=2030-01-01T16%3A00%3A00Z&lec_presenters={}", urlencode(ALLEN)),
    );
    assert_eq!(presenters(92), vec![String::from(ALLEN)]);
    assert_ne!(
        sarah.get("/answers/presenters/92").dispatch().status(),
        Status::Ok
    );
}

#[test]
fn editing_a_lecture_is_closed_to_students() {
    let admin = client(ADMIN);
    post(&admin, "/admin/lec/add", "lec_id=93&lec_label=Untouched&lec_deadline=2030-01-01T16%3A00%3A00Z");

    let student = client(ARTEM);
    let response = post(
        &student,
        "/admin/lec/edit/93",
        format!("lec_name=Hijacked&lec_deadline=2030-01-01T16%3A00%3A00Z&lec_presenters={}", urlencode(ARTEM)),
    );
    assert_ne!(response.status(), Status::Ok);
    assert_eq!(lecture_label(93), Some(String::from("Untouched")));
    assert!(presenters(93).is_empty());
}

fn lecture_label(id: u64) -> Option<String> {
    let row: Option<(String, u64)> = mysql::prelude::Queryable::exec_first(
        &mut db(),
        "SELECT label, id FROM lectures WHERE id = ?",
        (id,),
    )
    .unwrap();
    row.map(|(label, _)| label)
}

fn presenters(lecture: u64) -> Vec<String> {
    let data: Vec<(i64, i64, String)> = mysql::prelude::Queryable::exec(
        &mut db(),
        "SELECT * FROM presenters WHERE lecture_id = ? ORDER BY id",
        (lecture,),
    )
    .unwrap();

    data.into_iter()
        .map(|(_, _, email)| email)
        .collect()
}

fn lecture_deadline(id: u64) -> Option<NaiveDateTime> {
    let row: Option<(NaiveDateTime, u64)> = mysql::prelude::Queryable::exec_first(
        &mut db(),
        "SELECT deadline, id FROM lectures WHERE id = ?",
        (id,),
    )
    .unwrap();
    row.map(|(deadline, _)| deadline)
}

fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(year, month, day)
        .unwrap()
        .and_hms_opt(hour, minute, 0)
        .unwrap()
}
