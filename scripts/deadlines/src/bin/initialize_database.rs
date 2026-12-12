//! Set up an empty K9db database for WebSubmit from the course schedule.
//!
//! Creates WebSubmit's schema, then adds one lecture, with no questions yet,
//! for every class meeting in the schedule that has a reading and a
//! reading-question form. Each lecture's deadline is the start of its class,
//! stored in UTC (see `lectures.deadline` in WebSubmit's schema.sql).
//!
//! K9db cannot drop or alter tables, so this only works on an empty
//! database, and WebSubmit must then run with `prime = false`.

use std::env;
use std::fs;
use std::process;

use chrono::{NaiveDateTime, NaiveTime, TimeZone};
use chrono_tz::Tz;
use mysql::prelude::Queryable;
use mysql::{Conn, Opts};

use deadlines::schedule::{parse_schedule, Lecture};

/// WebSubmit's own schema, so the two cannot drift apart.
const SCHEMA: &str = include_str!("../../../../websubmit_boxed/src/db/schema.sql");

const USAGE: &str = "\
usage: initialize_database <schedule> --time HH:MM --timezone <zone>
                           (--config <websubmit.toml> | --dry-run)

  <schedule>   the course website's schedule.in (or schedule_rendered.in)
  --time       when class starts, which is when reading questions are due (24h clock)
  --timezone   the timezone the class meets in, as an IANA name (e.g. America/New_York)
  --config     WebSubmit config file; db_addr, db_user and db_password are read from it
  --dry-run    print what would be run, without connecting to the database

Each deadline is the class date at --time in --timezone, which follows that
zone's daylight saving changes, and is stored converted to UTC.

example:
  initialize_database schedule.in --time 11:00 --timezone America/New_York --config ds593.toml";

struct Args {
    schedule: String,
    config: Option<String>,
    dry_run: bool,
    class_time: NaiveTime,
    timezone: Tz,
}

fn parse_args() -> Result<Args, String> {
    let mut schedule = None;
    let mut config = None;
    let mut dry_run = false;
    let mut class_time = None;
    let mut timezone = None;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-c" | "--config" => {
                config = Some(args.next().ok_or("--config needs a path")?);
            }
            "--time" => {
                let time = args.next().ok_or("--time needs a value")?;
                class_time = Some(
                    NaiveTime::parse_from_str(&time, "%H:%M")
                        .map_err(|_| format!("--time must be HH:MM, got {:?}", time))?,
                );
            }
            "--timezone" => {
                let zone = args.next().ok_or("--timezone needs a value")?;
                timezone = Some(zone.parse::<Tz>().map_err(|_| {
                    format!("--timezone must be an IANA name like America/New_York, got {:?}", zone)
                })?);
            }
            "--dry-run" => dry_run = true,
            "-h" | "--help" => {
                println!("{}", USAGE);
                process::exit(0);
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option {}", arg)),
            _ if schedule.is_none() => schedule = Some(arg),
            _ => return Err(format!("unexpected argument {}", arg)),
        }
    }

    let schedule = schedule.ok_or("missing the schedule file")?;
    let class_time = class_time.ok_or("missing --time")?;
    let timezone = timezone.ok_or("missing --timezone")?;
    if config.is_none() && !dry_run {
        return Err("give --config, or --dry-run".to_string());
    }
    Ok(Args {
        schedule,
        config,
        dry_run,
        class_time,
        timezone,
    })
}

/// The statements of the schema file, one string each. A statement may span
/// several lines and ends at a line ending in ';'. Same rule as WebSubmit's
/// own priming.
fn schema_statements() -> Vec<String> {
    let mut statements = Vec::new();
    let mut statement = String::new();
    for line in SCHEMA.lines() {
        let line = line.trim();
        if line.starts_with("--") || line.is_empty() {
            continue;
        }
        statement += line;
        statement += " ";
        if line.ends_with(';') {
            statements.push(statement.trim_end().to_string());
            statement.clear();
        }
    }
    statements
}

/// Open a connection to the database the WebSubmit config names.
fn connect(config_path: &str) -> Result<Conn, String> {
    let text = fs::read_to_string(config_path)
        .map_err(|e| format!("cannot read {}: {}", config_path, e))?;
    let config: toml::Value = text
        .parse()
        .map_err(|e| format!("cannot parse {}: {}", config_path, e))?;
    let get = |key: &str| -> Result<&str, String> {
        config
            .get(key)
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("{}: {} is missing or not a string", config_path, key))
    };
    let (addr, user, password) = (get("db_addr")?, get("db_user")?, get("db_password")?);

    // K9db has no separate databases, so no database name: WebSubmit
    // connects the same way.
    let url = format!("mysql://{}:{}@{}/", user, password, addr);
    let opts = Opts::from_url(&url).map_err(|e| format!("bad database address: {}", e))?;
    Conn::new(opts).map_err(|e| format!("cannot connect to {}: {}", addr, e))
}

fn run() -> Result<(), String> {
    let args = parse_args().map_err(|e| format!("{}\n\n{}", e, USAGE))?;

    let text = fs::read_to_string(&args.schedule)
        .map_err(|e| format!("cannot read {}: {}", args.schedule, e))?;
    let mut lectures: Vec<Lecture> = parse_schedule(&text)?;
    if lectures.is_empty() {
        return Err(format!(
            "{}: no class meeting has both a reading and a question form",
            args.schedule
        ));
    }
    lectures.sort_by_key(|l| l.id);
    println!("{} lectures in {}:", lectures.len(), args.schedule);

    // (lecture, deadline in UTC)
    let mut due: Vec<(&Lecture, NaiveDateTime)> = Vec::new();
    for l in &lectures {
        let local = NaiveDateTime::new(l.date, args.class_time);
        // None only for a time that a daylight saving change skips or
        // repeats, which a class time never is in practice.
        let zoned = args.timezone.from_local_datetime(&local).single().ok_or_else(|| {
            format!("{} {} does not name a single moment in {}", l.date, args.class_time, args.timezone)
        })?;
        due.push((l, zoned.naive_utc()));
        println!(
            "  {:>3}  due {}  {}",
            l.id,
            zoned.format("%a %Y-%m-%d %H:%M %Z"),
            l.label
        );
    }
    println!("in {}; stored in UTC.", args.timezone);
    for l in lectures.iter().filter(|l| l.id != l.meeting) {
        eprintln!(
            "warning: form /questions/{} is linked from class meeting {} ({})",
            l.id, l.meeting, l.date
        );
    }

    let statements = schema_statements();
    if args.dry_run {
        println!("\nDry run. Would run:");
        for statement in &statements {
            println!("{}", statement);
        }
        for (l, deadline) in &due {
            println!(
                "INSERT INTO lectures VALUES ({}, '{}', '{}');",
                l.id,
                l.label.replace('\'', "''"),
                deadline.format("%Y-%m-%d %H:%M:%S")
            );
        }
        return Ok(());
    }

    let mut db = connect(args.config.as_deref().unwrap())?;
    for statement in &statements {
        db.query_drop(statement)
            .map_err(|e| format!("schema statement failed: {}\n  {}", e, statement))?;
    }
    println!("\nCreated the schema ({} statements).", statements.len());

    for (l, deadline) in &due {
        db.exec_drop(
            "INSERT INTO lectures VALUES (?, ?, ?)",
            (l.id, &l.label, *deadline),
        )
        .map_err(|e| format!("cannot add lecture {}: {}", l.id, e))?;
    }
    println!("Added {} lectures.", lectures.len());
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {}", e);
        process::exit(1);
    }
}
