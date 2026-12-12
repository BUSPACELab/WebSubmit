//! Reader for the course website's schedule file (`schedule.in`).
//!
//! The format is the one the course website's `schedule.py` turns into the
//! calendar page, and this follows that script's rules for dates, so both
//! agree on which day each class meeting falls. Only what is needed to find
//! the reading questions is kept: class meetings (`- Lec`) and their
//! preparation (`- Prep`).
//!
//! A WebSubmit lecture is a `LEC` entry whose preparation links to a question
//! form, e.g.
//!
//! ```text
//! LEC
//! - Lec: GDPR Compliance (1)
//! - Prep k9db: Read [...k9db.pdf K9db] (2023) [<%CONFIG.websubmit%>/questions/5 ❓]
//! ```
//!
//! is lecture 5, named "k9db": the id is the one in the link, so the link
//! opens the lecture it names, and the name is the label after `Prep`.
//!
//! The file may be given before or after its pystache pass. Before it, some
//! dates are still `<% ... %>` placeholders; the entries under those are
//! skipped, since they cannot be placed on the calendar.

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, Duration, NaiveDate};

/// The date expression that marks a class meeting in the schedule.
const LECTURE_DATE: &str = "LEC";

/// A class meeting with a reading-question form.
#[derive(Debug, Clone, PartialEq)]
pub struct Lecture {
    /// WebSubmit lecture id: the `N` of the form's `/questions/N` link.
    pub id: u64,
    /// Position of the meeting in the schedule ("Class Meeting N").
    pub meeting: u64,
    /// Day the class meets, which is the day the form is due.
    pub date: NaiveDate,
    /// Topic of the meeting.
    pub topic: String,
    /// WebSubmit lecture name: the label of the `- Prep <label>:` entry.
    pub label: String,
}

/// Find every `LEC` class meeting whose preparation links to a question form.
pub fn parse_schedule(text: &str) -> Result<Vec<Lecture>, String> {
    let mut dates = DateParser::new();
    // Each layer's dates, by index; `Expr::Layer` points into this.
    let mut layers: Vec<HashSet<NaiveDate>> = Vec::new();
    let mut prev_date: Option<NaiveDate> = None;
    let mut min_prev_date: Option<NaiveDate> = None;

    // The date the entries being read belong to; None while there is none,
    // or while it is an unresolved placeholder.
    let mut current: Option<NaiveDate> = None;
    // Whether the current date line is `LEC`.
    let mut current_is_lecture = false;
    let mut meeting_counter: u64 = 1;
    // The class meeting the current date holds: (number, topic).
    let mut current_meeting: Option<(u64, String)> = None;

    let mut lectures: Vec<Lecture> = Vec::new();
    // Forms whose Prep entry has no label, reported together at the end.
    let mut unlabelled: Vec<String> = Vec::new();

    for line in logical_lines(text) {
        let line = line.as_str();
        if let Some((name, expr)) = split_definition(line) {
            let expr = dates.parse(expr, prev_date)?;
            dates.env.insert(name.to_string(), expr);
        } else if let Some(rest) = line.strip_prefix("== ") {
            let name = rest
                .strip_suffix(" ==")
                .ok_or_else(|| format!("unmatched ==: {:?}", line))?
                .trim();
            prev_date = min_prev_date;
            current = None;
            current_is_lecture = false;
            current_meeting = None;
            meeting_counter = 1;
            layers.push(HashSet::new());
            dates
                .env
                .insert(name.to_string(), Expr::Layer(layers.len() - 1));
        } else if line.starts_with("- ") {
            let date = match current {
                Some(date) => date,
                None => continue,
            };
            let item = Item::parse(line)?;
            match item.kind {
                "Lec" => {
                    let topic = item.text.unwrap_or("").trim().to_string();
                    current_meeting = Some((meeting_counter, topic));
                    meeting_counter += 1;
                }
                "Prep" if current_is_lecture => {
                    let id = match question_form_id(item.text.unwrap_or(""))? {
                        Some(id) => id,
                        None => continue,
                    };
                    let (meeting, topic) = current_meeting.clone().ok_or_else(|| {
                        format!("{}: question form {} is not under a class meeting", date, id)
                    })?;
                    let label = match item.extra {
                        Some(label) => label.to_string(),
                        None => {
                            unlabelled.push(format!(
                                "  class meeting {} ({}, {}): question form {}",
                                meeting, date, topic, id
                            ));
                            continue;
                        }
                    };
                    if lectures.iter().any(|l| l.id == id) {
                        return Err(format!("question form {} is linked more than once", id));
                    }
                    lectures.push(Lecture {
                        id,
                        meeting,
                        date,
                        topic,
                        label,
                    });
                }
                _ => {}
            }
        } else if line.starts_with("{{") {
            // Raw HTML for the calendar page.
        } else {
            current_meeting = None;
            current_is_lecture = line.trim() == LECTURE_DATE;
            if line.contains("<%") {
                current = None;
                continue;
            }
            let mut range = Vec::new();
            for part in line.splitn(2, '-') {
                range.push(dates.resolve(part, prev_date, &layers)?);
            }
            let (start, end) = (range[0], range[range.len() - 1]);
            min_prev_date = Some(min_prev_date.map_or(end, |m| m.min(end)));
            prev_date = Some(end + Duration::days(1));
            current = Some(start);
            let layer = layers
                .last_mut()
                .ok_or_else(|| format!("date before the first layer: {:?}", line))?;
            let mut day = start;
            while day <= end {
                layer.insert(day);
                day += Duration::days(1);
            }
        }
    }

    if !unlabelled.is_empty() {
        return Err(format!(
            "these preparation entries link to a question form but have no label, \
             which names the lecture; write them as `- Prep <label>: ...`:\n{}",
            unlabelled.join("\n")
        ));
    }
    Ok(lectures)
}

/// Split the file into logical lines: comments and blank lines are dropped,
/// an entry keeps its indented continuation lines, and a raw `{{ ... }}`
/// block is one line.
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .peekable();
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        let mut logical = line.trim_end().to_string();
        if line.starts_with("- ") {
            while let Some(next) = lines.peek() {
                match next.strip_prefix("  ") {
                    Some(rest) => {
                        logical.push(' ');
                        logical.push_str(rest.trim_end());
                        lines.next();
                    }
                    None => break,
                }
            }
        } else if line.starts_with("{{") && !line.contains("}}") {
            for next in lines.by_ref() {
                logical.push('\n');
                logical.push_str(next);
                if next.contains("}}") {
                    break;
                }
            }
        }
        out.push(logical);
    }
    out
}

/// `NAME = DATE-EXPR`, as (name, expression).
fn split_definition(line: &str) -> Option<(&str, &str)> {
    let name_len = line
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(line.len());
    if name_len == 0 {
        return None;
    }
    let expr = line[name_len..].trim_start().strip_prefix('=')?.trim_start();
    if expr.is_empty() {
        return None;
    }
    Some((&line[..name_len], expr))
}

/// One `- Kind [extra]: text` entry.
struct Item<'a> {
    kind: &'a str,
    /// The words between the kind and the colon: "kda" in "- Lec kda: ...",
    /// "k9db" in "- Prep k9db: ...".
    extra: Option<&'a str>,
    text: Option<&'a str>,
}

impl<'a> Item<'a> {
    fn parse(line: &'a str) -> Result<Item<'a>, String> {
        let bad = || format!("failed to parse entry {:?}", line);
        let rest = line.strip_prefix("- ").ok_or_else(bad)?;
        let kind_len = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let kind = &rest[..kind_len];
        if !kind.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Err(bad());
        }
        // The text starts after the first colon, which may follow an extra
        // word ("- Lec kda: ...") and must be followed by whitespace.
        let rest = &rest[kind_len..];
        // As in schedule.py, the extra runs from the kind to the first colon.
        let extra = if rest.starts_with(char::is_whitespace) {
            let end = rest.find(':').unwrap_or(rest.len());
            Some(rest[..end].trim()).filter(|extra| !extra.is_empty())
        } else {
            None
        };
        let text = match rest.find(':') {
            Some(colon) if colon == 0 || rest.starts_with(char::is_whitespace) => {
                let after = &rest[colon + 1..];
                let text = after.trim_start();
                if text.len() < after.len() {
                    Some(text)
                } else {
                    None
                }
            }
            _ => None,
        };
        Ok(Item { kind, extra, text })
    }
}

/// The id of the question form a preparation entry links to, if any.
/// Links are written "[href text...]".
fn question_form_id(text: &str) -> Result<Option<u64>, String> {
    let mut question_id = None;
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let close = match rest[open..].find(']') {
            Some(len) => open + len,
            None => break,
        };
        let inner = &rest[open + 1..close];
        let href = inner.split_whitespace().next().unwrap_or("");
        if let Some(id) = question_link_id(href) {
            if question_id.is_some() && question_id != Some(id) {
                return Err(format!("two question forms in one entry: {:?}", text));
            }
            question_id = Some(id);
        }
        rest = &rest[close + 1..];
    }
    Ok(question_id)
}

/// The `N` of a link that ends in `/questions/N`.
fn question_link_id(href: &str) -> Option<u64> {
    let href = href.trim_end_matches('/');
    let (_, id) = href.rsplit_once("/questions/")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse().ok()
}

/// A date expression: a test that a day passes or fails.
#[derive(Debug, Clone)]
enum Expr {
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    /// One specific day.
    Day(NaiveDate),
    /// A day of the week, counted from Monday = 0.
    Weekday(u32),
    /// Any day used by the layer with this index.
    Layer(usize),
    /// ".": the day the search starts from.
    Dot(Option<NaiveDate>),
}

impl Expr {
    fn matches(&self, day: NaiveDate, layers: &[HashSet<NaiveDate>]) -> bool {
        match self {
            Expr::Not(e) => !e.matches(day, layers),
            Expr::And(l, r) => l.matches(day, layers) && r.matches(day, layers),
            Expr::Or(l, r) => l.matches(day, layers) || r.matches(day, layers),
            Expr::Day(d) => day == *d,
            Expr::Weekday(w) => day.weekday().num_days_from_monday() == *w,
            Expr::Layer(i) => layers[*i].contains(&day),
            Expr::Dot(d) => Some(day) == *d,
        }
    }
}

/// Parser for date expressions. `env` holds the names an expression may
/// use: weekdays, layers, and `NAME = ...` definitions.
struct DateParser {
    env: HashMap<String, Expr>,
}

/// Parsing state for one expression.
struct Cursor<'a> {
    s: &'a str,
    pos: usize,
    dot: Option<NaiveDate>,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.pos..]
    }

    fn skip_whitespace(&mut self) {
        self.pos = self.s.len() - self.rest().trim_start().len();
    }

    /// Consume `word` if it comes next as a whole word.
    fn keyword(&mut self, word: &str) -> bool {
        let start = self.pos;
        self.skip_whitespace();
        if let Some(after) = self.rest().strip_prefix(word) {
            if !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                self.pos += word.len();
                return true;
            }
        }
        self.pos = start;
        false
    }

    fn symbol(&mut self, symbol: char) -> bool {
        let start = self.pos;
        self.skip_whitespace();
        if self.rest().starts_with(symbol) {
            self.pos += symbol.len_utf8();
            return true;
        }
        self.pos = start;
        false
    }

    /// Consume a date written like "Sep 7, 2026".
    fn absolute(&mut self) -> Option<NaiveDate> {
        let start = self.pos;
        self.skip_whitespace();
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let digits = |from: usize| bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();

        let month_ok = bytes.len() > 4
            && bytes[..3].iter().all(|b| b.is_ascii_alphabetic())
            && bytes[3] == b' ';
        if month_ok {
            let day_len = digits(4);
            let after_day = 4 + day_len;
            if day_len > 0 && rest[after_day..].starts_with(", ") {
                let year_len = digits(after_day + 2);
                let end = after_day + 2 + year_len;
                if year_len > 0 {
                    if let Ok(date) = NaiveDate::parse_from_str(&rest[..end], "%b %d, %Y") {
                        self.pos += end;
                        return Some(date);
                    }
                }
            }
        }
        self.pos = start;
        None
    }

    fn identifier(&mut self) -> Option<&'a str> {
        let start = self.pos;
        self.skip_whitespace();
        let rest = self.rest();
        let len = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        if len == 0 {
            self.pos = start;
            return None;
        }
        self.pos += len;
        Some(&rest[..len])
    }
}

impl DateParser {
    fn new() -> DateParser {
        let mut env = HashMap::new();
        // "Thr", not "Thu": that is how the schedule format spells it.
        for (i, name) in ["Mon", "Tue", "Wed", "Thr", "Fri", "Sat", "Sun"]
            .iter()
            .enumerate()
        {
            env.insert(name.to_string(), Expr::Weekday(i as u32));
        }
        DateParser { env }
    }

    fn parse(&self, s: &str, dot: Option<NaiveDate>) -> Result<Expr, String> {
        let s = s.trim_end();
        let mut cursor = Cursor { s, pos: 0, dot };
        let expr = self.expr(&mut cursor)?;
        if cursor.pos != s.len() {
            return Err(format!("syntax error in date: {:?}", s));
        }
        Ok(expr)
    }

    /// The first day on or after `min_date` that `s` describes. An absolute
    /// date is itself, whatever `min_date` is.
    fn resolve(
        &self,
        s: &str,
        min_date: Option<NaiveDate>,
        layers: &[HashSet<NaiveDate>],
    ) -> Result<NaiveDate, String> {
        let trimmed = s.trim_end();
        let mut cursor = Cursor {
            s: trimmed,
            pos: 0,
            dot: None,
        };
        if let Some(date) = cursor.absolute() {
            if cursor.pos == trimmed.len() {
                return Ok(date);
            }
        }
        let mut day = min_date.ok_or_else(|| format!("first date must be absolute: {:?}", s))?;
        let expr = self.parse(s, min_date)?;
        for _ in 0..100 {
            if expr.matches(day, layers) {
                return Ok(day);
            }
            day += Duration::days(1);
        }
        Err(format!("unresolvable date: {:?} (from {})", s, day))
    }

    // The grammar, as schedule.py has it: "not" applies to everything after
    // it, and the right side of "and"/"or" is a whole expression.

    fn expr(&self, c: &mut Cursor) -> Result<Expr, String> {
        if c.keyword("not") {
            return Ok(Expr::Not(Box::new(self.expr(c)?)));
        }
        self.and(c)
    }

    fn and(&self, c: &mut Cursor) -> Result<Expr, String> {
        let left = self.or(c)?;
        if c.keyword("and") {
            return Ok(Expr::And(Box::new(left), Box::new(self.expr(c)?)));
        }
        Ok(left)
    }

    fn or(&self, c: &mut Cursor) -> Result<Expr, String> {
        let left = self.term(c)?;
        if c.keyword("or") {
            return Ok(Expr::Or(Box::new(left), Box::new(self.expr(c)?)));
        }
        Ok(left)
    }

    fn term(&self, c: &mut Cursor) -> Result<Expr, String> {
        if c.symbol('(') {
            let inner = self.expr(c)?;
            if !c.symbol(')') {
                return Err(format!("unbalanced paren: {:?}", c.s));
            }
            return Ok(inner);
        }
        if let Some(date) = c.absolute() {
            return Ok(Expr::Day(date));
        }
        if let Some(name) = c.identifier() {
            return self
                .env
                .get(name)
                .cloned()
                .ok_or_else(|| format!("unknown date set: {:?}", name));
        }
        if c.s.trim() == "." && c.pos == 0 {
            c.pos = c.s.len();
            return Ok(Expr::Dot(c.dot));
        }
        Err(format!("syntax error in date: {:?}", c.s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    const SCHEDULE: &str = "\
# comment
{{=<% %>=}}
{{
<p>raw html</p>
}}
== Holidays ==

Sep 2, 2026
- Holiday: No discussion

Oct 13, 2026
- Holiday: No class

Nov 25, 2026 - Nov 29, 2026
- Holiday: Thanksgiving Recess

== Lectures ==

LEC = (Tue or Thr) and not Holidays

LEC
- Lec kda: Introduction
- Prep con: Read [{{{ROOT}}}../readings/a.pdf What is Privacy] &
  [https://example.org/b.html Another one]

LEC
- Lec: GDPR Compliance (1)
- Prep k9db: Read [{{{ROOT}}}../readings/k9db.pdf K9db] (2023) [<%CONFIG.websubmit%>/questions/2 ❓] 

LEC
- Lec kda: Information Flow Control
- Prep ifc: No homework!

LEC
- Lec: Decentralized Applications
- Prep nostr: Read Nostr [https://nostr.how/a overview], and
  [https://nostr.how/b relays]  [https://submit.example.org/questions/7 ❓]

Oct 8, 2026
- Lec: Not a LEC line, so not a lecture
- Prep notlec: Read [x.pdf X] [https://submit.example.org/questions/5 ❓]

LEC
- Lec: Skips the Oct 13 holiday
- Prep y: Read [y.pdf Y] [https://submit.example.org/questions/6 ❓]

Nov 24, 2026
- Lec: Before the recess, also not LEC

LEC
- Lec: After the recess
- Prep w: Read [w.pdf W] [https://submit.example.org/questions/9 ❓]

== Labs ==

<% CONFIG.assignments.data.assigned %>
- Assign: <%#released%>[assign/your-data.html <%/released%>Take control<%#released%>]<%/released%>
";

    #[test]
    fn finds_lec_meetings_with_a_question_form() {
        let lectures = parse_schedule(SCHEDULE).unwrap();
        let found: Vec<_> = lectures
            .iter()
            .map(|l| (l.id, l.label.as_str(), l.meeting, l.date))
            .collect();
        assert_eq!(
            found,
            vec![
                (2, "k9db", 2, day(2026, 9, 8)),
                (7, "nostr", 4, day(2026, 9, 15)),
                (6, "y", 6, day(2026, 10, 15)),
                (9, "w", 8, day(2026, 12, 1)),
            ]
        );
        assert_eq!(lectures[0].topic, "GDPR Compliance (1)");
    }

    #[test]
    fn rejects_a_form_linked_twice() {
        let text = "\
== Lectures ==
LEC = Tue or Thr
Sep 1, 2026
LEC
- Lec: One
- Prep a: Read [a.pdf A] [https://s.example.org/questions/1 ?]
LEC
- Lec: Two
- Prep b: Read [b.pdf B] [https://s.example.org/questions/1 ?]
";
        assert!(parse_schedule(text).unwrap_err().contains("more than once"));
    }

    #[test]
    fn rejects_a_form_without_a_label() {
        let text = "\
== Lectures ==
LEC = Tue or Thr
Sep 1, 2026
LEC
- Lec: One
- Prep: Read [a.pdf A] [https://s.example.org/questions/1 ?]
LEC
- Lec: Two
- Prep b: Read [b.pdf B] [https://s.example.org/questions/2 ?]
";
        let error = parse_schedule(text).unwrap_err();
        assert!(error.contains("question form 1"), "{}", error);
        assert!(!error.contains("question form 2"), "{}", error);
    }
}
