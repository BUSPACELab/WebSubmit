use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use rocket::http::Status;
use rocket::State;
use sesame::context::Context;
use sesame::critical::{execute_critical, CriticalRegion, Signature};
use sesame::pcon::PCon;
use sesame::policy::{AnyPolicy, AnyPolicyDyn, NoPolicy};
use sesame::verified::{execute_verified, VerifiedRegion};
use sesame_rocket::render::PConRender;
use sesame_rocket::rocket::{get, post, FromPConForm, PConForm, PConRedirect, PConTemplate};

use crate::helpers::datetime::UtcDateTime;
use crate::config::Config;
use crate::db::MySqlBackend;
use crate::email;
use crate::guards::apikey::ApiKey;
use crate::policies::ContextData;
use serde::Serialize;

/// Longest answer a student may submit, in characters.
pub(crate) const MAX_ANSWER_LENGTH: usize = 6000;

// TODO (allen): is this NoPolicy because it came from the user and we're going to write it (not for reading yet?)
#[derive(Debug, FromPConForm)]
pub(crate) struct LectureAnswersForm {
    answers: HashMap<u64, PCon<String, NoPolicy>>,
}

// TODO (allen): do we need PCon's for context to our pages?
#[derive(PConRender)]
pub(crate) struct QuestionsRender {
    pub lec_id: PCon<u8, NoPolicy>,
    /// When answers are due, as RFC 3339 in UTC.
    pub deadline: String,
    pub questions: PCon<Vec<QuestionJoinAnswerRow>, AnyPolicy>,
}

#[get("/<num>")]
pub(crate) fn questions(
    apikey: ApiKey,
    num: PCon<u8, NoPolicy>,
    backend: &State<Arc<Mutex<MySqlBackend>>>,
    context: Context<ContextData>,
) -> Result<PConTemplate, Status> {
    let mut bg = backend.lock().unwrap();
    let key = num.clone().into_pcon::<u64, NoPolicy>();

    // Unanswered questions have no policy-protected data to guard, so they are
    // fetched separately from this user's own (policy-protected) answers and
    // paired up in Rust, the same way `leclist` pairs lectures with counts.
    let question_rows = bg.query_questions("lecture_id", (key.clone(),), context.clone());
    let lecture_rows = bg.query_lectures("id", (key.clone(),), context.clone());
    let answer_rows = bg.query_answers(
        ("lec", "email"),
        (key, apikey.user),
        context.clone(),
    );
    drop(bg);

    // Lectures carry no policy.
    let lecture = lecture_rows.into_iter().next().ok_or(Status::NotFound)?;
    let deadline = lecture.deadline.to_rfc3339().discard_box();

    let questions_meta: Vec<(u64, u64, String)> = question_rows
        .into_iter()
        .map(|q| {
            (
                q.id.discard_box(),
                q.question_number.discard_box(),
                q.question.discard_box(),
            )
        })
        .collect();

    let submissions: Vec<_> = answer_rows
        .into_iter()
        .map(|a| (a.question_id, a.answer))
        .collect();

    let questions: PCon<Vec<QuestionJoinAnswerRow>, AnyPolicy> =
        execute_verified::<dyn AnyPolicyDyn, _, _, _>(
            submissions,
            VerifiedRegion::new(move |rows: Vec<(u64, String)>| {
                let mut answered: HashMap<u64, String> = rows.into_iter().collect();
                let mut rows: Vec<QuestionJoinAnswerRow> = questions_meta
                    .iter()
                    .map(|(id, question_num, prompt)| QuestionJoinAnswerRow {
                        id: *id,
                        question_num: *question_num,
                        prompt: prompt.clone(),
                        answer: answered.remove(id),
                    })
                    .collect();
                rows.sort_by_key(|q| q.id);
                rows
            }),
        )
        .unwrap();

    let ctx = QuestionsRender {
        lec_id: num,
        deadline,
        questions,
    };

    Ok(PConTemplate::render("students/questions", &ctx, context).unwrap())
}

#[post("/<num>", data = "<data>")]
pub(crate) fn questions_submit(
    apikey: ApiKey,
    num: PCon<u8, NoPolicy>,
    data: PConForm<LectureAnswersForm>,
    backend: &State<Arc<Mutex<MySqlBackend>>>,
    config: &State<Config>,
    context: Context<ContextData>,
) -> Result<PConRedirect, Status> {
    let over_limit = data
        .answers
        .values()
        .any(|answer| answer.clone().discard_box().replace("\r\n", "\n").chars().count() > MAX_ANSWER_LENGTH);
    if over_limit {
        return Err(Status::UnprocessableEntity);
    }

    let num = num.into_pcon::<u64, NoPolicy>();
    let now = UtcDateTime::now(NoPolicy {});

    let mut bg = backend.lock().unwrap();
    let lecture = bg
        .query_lectures("id", (num.clone(),), context.clone())
        .into_iter()
        .next()
        .ok_or(Status::NotFound)?;

    // Refused once the deadline has passed. The moment checked is the one
    // stored as the submission time, so a stored time is never after the
    // deadline.
    if now.check_not_after(lecture.deadline).fold_in().is_err() {
        return Err(Status::UnprocessableEntity);
    }

    for (id, answer) in &data.answers {
        // Answers use a synthesised primary key of "{email}-{question_id}".
        let question_id = *id;
        let answer_id = apikey
            .user
            .clone()
            .into_verified(VerifiedRegion::new(move |email: String| {
                format!("{}-{}", email, question_id)
            }));
        bg.replace(
            "answers",
            (
                answer_id,
                apikey.user.clone(),
                num.clone(),
                PCon::new(question_id, NoPolicy {}),
                answer.clone(),
                now.clone().to_param(),
            ),
            context.clone(),
        );
    }

    if config.send_emails {
        let data = (data.answers.clone(), num, apikey.user);
        let result = execute_critical(
            data,
            context,
            CriticalRegion::new(
                |(answers, num, user): (HashMap<u64, String>, u64, String), _| {
                    let answer_log = format!(
                        "{}",
                        answers
                            .iter()
                            .map(|(i, t)| format!("Question {}:\n{}", i, t))
                            .collect::<Vec<String>>()
                            .join("\n-----\n"),
                    );

                    // config is component of the context -> has passed policy check at this point
                    let recipients = config.staff.clone();

                    email::send(
                        bg.log.clone(),
                        config.inner(),
                        Some(user),
                        recipients,
                        format!("{} meeting {} questions", config.class, num,),
                        answer_log,
                    )
                    .expect("failed to send email")
                },
                Signature{username: "corinnt", signature: "TODO"}),
            (),
        );
        result.unwrap();
    }
    drop(bg);

    Ok(PConRedirect::to2("/leclist"))
}

// The answer form's rows: plain values, wrapped as one PCon by the caller.
#[derive(PConRender, Clone, Serialize)]
pub(crate) struct QuestionJoinAnswerRow {
    pub id: u64,
    pub question_num: u64,
    pub prompt: String,
    pub answer: Option<String>,
}
