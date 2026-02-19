use anyhow::{Context, Result};
use chrono::{NaiveDate, Timelike};
use fdate_caldav::{
    cache::CalendarCache,
    config::Config,
    events::events_on_date,
};

fn main() {
    if let Err(e) = run() {
        eprintln!("fdate-search error: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let date = if args.len() >= 2 {
        parse_date(&args[1]).with_context(|| format!("Invalid date: {}", args[1]))?
    } else {
        chrono::Local::now().date_naive()
    };

    let config = Config::load()?;
    let mut all_events = Vec::new();

    for (cal_key, _) in &config.calendars {
        let cache_path = CalendarCache::cache_path(cal_key);
        let cache = CalendarCache::load(&cache_path).unwrap_or_default();

        let ics_iter = cache.events.values().map(|e| e.ics.clone());
        let mut events = events_on_date(ics_iter, date);
        all_events.append(&mut events);
    }

    // Also search per-calendar caches (from background sync)
    // The highlight binary stores caches with the per-calendar key
    if let Ok(base_dir) = std::fs::read_dir(
        dirs::cache_dir()
            .unwrap_or_default()
            .join("fdate-caldav"),
    ) {
        for entry in base_dir.flatten() {
            let path = entry.path();
            if path.extension().map_or(false, |e| e == "json") {
                if let Ok(cache) = CalendarCache::load(&path) {
                    let ics_iter = cache.events.values().map(|e| e.ics.clone());
                    let mut events = events_on_date(ics_iter, date);
                    all_events.append(&mut events);
                }
            }
        }
    }

    // Deduplicate by UID+start
    all_events.dedup_by_key(|e| (e.uid.clone(), e.start));
    all_events.sort_by(|a, b| {
        (a.all_day, a.start, &a.summary).cmp(&(b.all_day, b.start, &b.summary))
    });

    if all_events.is_empty() {
        return Ok(());
    }

    for (i, event) in all_events.iter().enumerate() {
        print!("{:>2}. ", i + 1);
        print_event(event, date);
    }

    Ok(())
}

fn print_event(event: &fdate_caldav::events::Event, _date: NaiveDate) {
    if event.all_day {
        print!("(all day)  ");
    } else {
        let h = event.start.hour();
        let m = event.start.minute();
        let eh = event.end.hour();
        let em = event.end.minute();
        print!("{h:02}:{m:02}-{eh:02}:{em:02}  ");
    }
    print!("{}", event.summary);
    if let Some(loc) = &event.location {
        if !loc.is_empty() {
            print!("  @ {loc}");
        }
    }
    println!();
    if let Some(desc) = &event.description {
        if !desc.is_empty() {
            for line in desc.lines() {
                println!("               {line}");
            }
        }
    }
}

fn parse_date(s: &str) -> Result<NaiveDate> {
    temporis::parse_date(s).with_context(|| format!("Cannot parse date '{s}'"))
}
