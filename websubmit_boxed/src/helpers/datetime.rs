//! Dates and times, all in UTC.
//!
//! WebSubmit keeps every moment in UTC: `answers.submitted_at` and
//! `lectures.deadline` (see schema.sql). Their `datetime` columns hold no
//! timezone, so UTC is a convention that everything goes through
//! [`UtcDateTime`] to keep:
//!
//!   * the database stores it as a plain `datetime` in UTC;
//!   * requests send it as RFC 3339 with an explicit offset (the forms'
//!     scripts send `2026-09-17T15:00:00.000Z`), which is converted to UTC.
//!     A form field of type `UtcDateTime` is parsed this way, and a form
//!     with a missing or invalid one is refused with 422;
//!   * pages get it as RFC 3339 in UTC ([`UtcDateTime::to_rfc3339`]), the
//!     only format sent to browsers. Templates show it as
//!     `<time class="local-time">{{ value }}</time>`, which static/date.js
//!     rewrites in the viewer's timezone.

use std::fmt;

use chrono::{DateTime, NaiveDateTime, Utc};
use mysql::Value;
use sesame::pcon::PCon;
use sesame::policy::{NoPolicy, Policy, RefPolicy};
use sesame::verified::VerifiedRegion;
use sesame_rocket::rocket::{FromPConFormField, PConFormResult, PConRequest, PConValueField};

/// A moment in time, in UTC, protected by the policy `P` of the data it
/// comes from: `AnswerAccessPolicy` for a submission time, `NoPolicy` for a
/// deadline. Its methods convert it inside verified regions, so the result
/// keeps the same policy.
pub struct UtcDateTime<P: Policy = NoPolicy>(PCon<NaiveDateTime, P>);

/// Why a datetime sent in a request was refused.
#[derive(Debug, Clone, PartialEq)]
pub struct DateTimeParseError(String);

impl fmt::Display for DateTimeParseError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{:?} is not an RFC 3339 date and time with an offset, like 2026-09-17T15:00:00Z",
            self.0
        )
    }
}

impl std::error::Error for DateTimeParseError {}

/// How a moment is sent to pages: RFC 3339 in UTC.
const RFC3339_UTC: &str = "%Y-%m-%dT%H:%M:%SZ";

/// Parse RFC 3339, converting any offset to UTC. Text without an offset
/// ("2026-09-17T11:00") is refused rather than guessed at: it does not say
/// which moment it means.
fn parse_rfc3339(text: &str) -> Option<NaiveDateTime> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|datetime| datetime.with_timezone(&Utc).naive_utc())
}

impl<P: Policy> UtcDateTime<P> {
    /// From a date and time that is already in UTC, such as a `datetime`
    /// column read with sesame_mysql's `from_value`.
    pub fn from_pcon(datetime: PCon<NaiveDateTime, P>) -> UtcDateTime<P> {
        UtcDateTime(datetime)
    }

    #[cfg(test)]
    /// The underlying date and time, in UTC.
    pub fn into_pcon(self) -> PCon<NaiveDateTime, P> {
        self.0
    }

    /// RFC 3339 in UTC, e.g. "2026-09-17T15:00:00Z": the format pages get
    /// every time in, to show or to fill a picker.
    pub fn to_rfc3339(self) -> PCon<String, P> {
        self.0.into_verified(VerifiedRegion::new(|datetime: NaiveDateTime| {
            datetime.format(RFC3339_UTC).to_string()
        }))
    }

    /// As a query parameter, to write into a `datetime` column.
    pub fn to_param(self) -> PCon<Value, P> {
        self.0.into_verified(VerifiedRegion::new(|datetime: NaiveDateTime| {
            Value::from(datetime)
        }))
    }

    /// `Ok(())` if this moment is at or before `limit`, `Err(())` otherwise.
    pub fn check_not_after<'a>(&'a self, limit: UtcDateTime<NoPolicy>) -> PCon<Result<(), ()>, RefPolicy<'a, P>> {
        let limit = limit.0.discard_box();
        // The parameter's type is spelled out so the closure accepts a
        // reference of any lifetime, as `verified` requires.
        self.0.verified(VerifiedRegion::new(move |moment: &NaiveDateTime| {
            if *moment <= limit {
                Ok(())
            } else {
                Err(())
            }
        }))
    }

    /// The current moment, under `policy`. A submission time is written
    /// with `NoPolicy` and takes its policy from the row when read back (see
    /// policies/answers.rs).
    pub fn now(policy: P) -> UtcDateTime<P> {
        UtcDateTime(PCon::new(Utc::now().naive_utc(), policy))
    }

    #[cfg(test)]
    /// Parse RFC 3339, as requests send it, converting any offset to UTC,
    /// under `policy`.
    pub fn parse(text: &str, policy: P) -> Result<UtcDateTime<P>, DateTimeParseError> {
        parse_rfc3339(text)
            .map(|datetime| UtcDateTime(PCon::new(datetime, policy)))
            .ok_or_else(|| DateTimeParseError(text.to_string()))
    }
}

/// Lets a form struct (`#[derive(FromPConForm)]`) have a `UtcDateTime` field.
///
/// The text is parsed inside a verified region. Refusing the request when it
/// does not parse depends on what the text says, which is a flow out of the
/// PCon, so this is only for fields with no policy, such as deadlines. A
/// datetime under some other policy would need that policy checked first.
#[rocket::async_trait]
impl<'a, 'r> FromPConFormField<'a, 'r> for UtcDateTime<NoPolicy> {
    fn from_pcon_value(
        field: PConValueField<'a>,
        req: PConRequest<'a, 'r>,
    ) -> PConFormResult<'a, Self> {
        let name = field.name;
        let text: PCon<String, NoPolicy> = PCon::from_pcon_value(field, req)?;
        let parsed = text.into_verified(VerifiedRegion::new(|text: String| {
            parse_rfc3339(&text).ok_or_else(|| DateTimeParseError(text))
        }));
        match parsed.discard_box() {
            Ok(datetime) => Ok(UtcDateTime(PCon::new(datetime, NoPolicy {}))),
            Err(error) => Err(rocket::form::Error::validation(error.to_string())
                .with_name(name)
                .into()),
        }
    }
}

impl<P: Policy + Clone> Clone for UtcDateTime<P> {
    fn clone(&self) -> Self {
        UtcDateTime(self.0.clone())
    }
}

/// Form structs derive Debug; this shows the type, never the moment.
impl<P: Policy> fmt::Debug for UtcDateTime<P> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("UtcDateTime(<boxed>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn naive(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(year, month, day)
            .unwrap()
            .and_hms_opt(hour, minute, 0)
            .unwrap()
    }

    fn parsed(text: &str) -> Option<NaiveDateTime> {
        UtcDateTime::parse(text, NoPolicy {}).ok().map(|d| d.into_pcon().discard_box())
    }

    #[test]
    fn parses_utc_and_converts_other_offsets() {
        // What the forms' scripts send.
        assert_eq!(parsed("2026-09-17T15:00:00.000Z"), Some(naive(2026, 9, 17, 15, 0)));
        // 11am in New York, in daylight saving time and out of it.
        assert_eq!(parsed("2026-09-17T11:00:00-04:00"), Some(naive(2026, 9, 17, 15, 0)));
        assert_eq!(parsed(" 2026-11-03T11:00:00-05:00 "), Some(naive(2026, 11, 3, 16, 0)));
    }

    #[test]
    fn refuses_text_without_an_offset() {
        for text in ["", "2026-09-17T11:00", "2026-09-17 11:00:00", "not a date"] {
            assert!(UtcDateTime::parse(text, NoPolicy {}).is_err(), "accepted {:?}", text);
        }
    }

    #[test]
    fn converts_for_pages_and_queries_keeping_the_policy() {
        let datetime = UtcDateTime::from_pcon(PCon::new(naive(2026, 9, 17, 15, 0), NoPolicy {}));
        assert_eq!(datetime.clone().to_rfc3339().discard_box(), "2026-09-17T15:00:00Z");
        assert_eq!(
            datetime.to_param().discard_box(),
            Value::from(naive(2026, 9, 17, 15, 0))
        );
        assert_eq!(parsed("2026-09-17T15:00:00Z"), Some(naive(2026, 9, 17, 15, 0)));
    }


    #[test]
    fn checks_a_moment_against_a_limit() {
        let at = |hour, minute| UtcDateTime::from_pcon(PCon::new(naive(2026, 9, 17, hour, minute), NoPolicy {}));
        // On time up to and including the deadline itself.
        assert_eq!(at(14, 59).check_not_after(at(15, 0)).fold_in().map(|_| ()), Ok(()));
        assert_eq!(at(15, 0).check_not_after(at(15, 0)).fold_in().map(|_| ()), Ok(()));
        assert_eq!(at(15, 1).check_not_after(at(15, 0)).fold_in().map(|_| ()), Err(()));
    }
}
