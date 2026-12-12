//! Files compiled into the binary, so every theme serves the same copy.
use rocket::http::ContentType;
use sesame_rocket::rocket::get;

/// Shows times in the viewer's timezone; see static/date.js and
/// helpers/datetime.rs. Included by both layouts.
#[get("/date.js")]
pub(crate) fn date_js() -> (ContentType, &'static str) {
    (ContentType::JavaScript, include_str!("../../static/date.js"))
}
