use anyhow::{bail, Context, Result};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use fdate_caldav::{
    caldav::{client::CalDavClient, discovery},
    config::Config,
};
use uuid::Uuid;

fn main() {
    if let Err(e) = run() {
        eprintln!("fdate-add error: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: fdate-add [--calendar <name>] <date> [<time>] <summary>");
        eprintln!("  date:    YYYY-MM-DD, today, tomorrow, mon, nfri, 2w, eom, 1st, ...");
        eprintln!("  time:    HH:MM or HH:MM-HH:MM");
        eprintln!("  summary: event title (remaining args joined with space)");
        std::process::exit(1);
    }

    let (calendar_name, spec) = parse_args(&args[1..])?;

    let config = Config::load()?;

    // Pick the calendar
    let (cal_key, cal_cfg) = if let Some(ref name) = calendar_name {
        config
            .calendars
            .iter()
            .find(|(k, _)| *k == name)
            .with_context(|| format!("Calendar '{name}' not found in config"))?
    } else {
        // Use first calendar
        config
            .calendars
            .iter()
            .next()
            .context("No calendars configured")?
    };

    let password = cal_cfg.get_password()?;
    let client = CalDavClient::new(
        cal_cfg.url.clone(),
        cal_cfg.username.clone(),
        password,
    )?;

    // Discover calendars
    let calendars = discovery::discover_calendars(&client, cal_cfg.calendar_names.as_ref())?;
    let target_cal = calendars
        .first()
        .with_context(|| format!("No calendars found for '{cal_key}'"))?;

    // Build VEVENT
    let uid = Uuid::new_v4().to_string();
    let ics = build_vevent(&uid, &spec)?;

    // PUT to server
    let event_url = format!(
        "{}/{}.ics",
        target_cal.href.trim_end_matches('/'),
        uid
    );
    client.put(&event_url, &ics, None)?;

    let date_str = if let Some(start) = spec.start_time {
        let end = spec.end_time.unwrap_or_else(|| start + chrono::Duration::hours(1));
        format!("{} {}-{}", spec.date, start.format("%H:%M"), end.format("%H:%M"))
    } else {
        format!("{} (all day)", spec.date)
    };
    println!("Created '{}' on {} in {}", spec.summary, date_str, target_cal.displayname);
    Ok(())
}

struct EventSpec {
    date: NaiveDate,
    start_time: Option<NaiveTime>,
    end_time: Option<NaiveTime>,
    summary: String,
}

fn parse_args(args: &[String]) -> Result<(Option<String>, EventSpec)> {
    let mut calendar_name: Option<String> = None;
    let mut remaining: Vec<&str> = Vec::new();
    let mut i = 0;

    while i < args.len() {
        if args[i] == "--calendar" || args[i] == "-c" {
            i += 1;
            calendar_name = Some(args.get(i).context("--calendar requires an argument")?.clone());
        } else {
            remaining.push(&args[i]);
        }
        i += 1;
    }

    if remaining.is_empty() {
        bail!("No event spec provided");
    }

    let spec = parse_spec(&remaining)?;
    Ok((calendar_name, spec))
}

fn parse_spec(parts: &[&str]) -> Result<EventSpec> {
    if parts.is_empty() {
        bail!("Empty event spec");
    }

    // First token: date
    let date = parse_date(parts[0])?;

    let mut rest_start = 1;
    let mut start_time: Option<NaiveTime> = None;
    let mut end_time: Option<NaiveTime> = None;

    // Second token: optional time or time range (HH:MM or HH:MM-HH:MM)
    if let Some(time_tok) = parts.get(1) {
        if let Some(range) = parse_time_range(time_tok) {
            start_time = Some(range.0);
            end_time = Some(range.1);
            rest_start = 2;
        } else if let Some(t) = parse_time(time_tok) {
            start_time = Some(t);
            rest_start = 2;
        }
    }

    let summary = if rest_start < parts.len() {
        parts[rest_start..].join(" ")
    } else {
        bail!("No event summary provided")
    };

    Ok(EventSpec { date, start_time, end_time, summary })
}

fn build_vevent(uid: &str, spec: &EventSpec) -> Result<String> {
    let now = chrono::Utc::now();
    let dtstamp = now.format("%Y%m%dT%H%M%SZ");

    let (dtstart, dtend) = if let Some(start) = spec.start_time {
        let start_dt = NaiveDateTime::new(spec.date, start);
        let end_dt = spec.end_time
            .map(|t| NaiveDateTime::new(spec.date, t))
            .unwrap_or_else(|| start_dt + chrono::Duration::hours(1));
        (
            format!("DTSTART:{}", start_dt.format("%Y%m%dT%H%M%S")),
            format!("DTEND:{}", end_dt.format("%Y%m%dT%H%M%S")),
        )
    } else {
        // All-day event
        let next_day = spec.date.succ_opt().unwrap_or(spec.date);
        (
            format!("DTSTART;VALUE=DATE:{}", spec.date.format("%Y%m%d")),
            format!("DTEND;VALUE=DATE:{}", next_day.format("%Y%m%d")),
        )
    };

    let summary_escaped = spec.summary.replace('\\', "\\\\").replace('\n', "\\n").replace(',', "\\,").replace(';', "\\;");

    Ok(format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//fdate-caldav//EN\r\n\
         BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:{dtstamp}\r\n\
         {dtstart}\r\n{dtend}\r\nSUMMARY:{summary_escaped}\r\n\
         END:VEVENT\r\nEND:VCALENDAR\r\n"
    ))
}

fn parse_date(s: &str) -> Result<NaiveDate> {
    temporis::parse_date(s).with_context(|| format!("Cannot parse date '{s}'"))
}

fn parse_time(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M").ok()
}

fn parse_time_range(s: &str) -> Option<(NaiveTime, NaiveTime)> {
    let (start_str, end_str) = s.split_once('-')?;
    // Make sure start_str looks like a time (has ':')
    if !start_str.contains(':') {
        return None;
    }
    let start = parse_time(start_str)?;
    let end = parse_time(end_str)?;
    Some((start, end))
}
