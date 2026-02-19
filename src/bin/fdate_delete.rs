use anyhow::{bail, Context, Result};
use chrono::{NaiveDate, Timelike};
use fdate_caldav::{
    cache::CalendarCache,
    caldav::client::CalDavClient,
    config::Config,
    events::events_on_date,
};
use std::io::Write;
use std::path::PathBuf;

fn main() {
    if let Err(e) = run() {
        eprintln!("fdate-delete error: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: fdate-delete <date> <number>");
        eprintln!("  date:   same as fdate-search (YYYY-MM-DD, today, tomorrow, mon, ...)");
        eprintln!("  number: event number from fdate-search output");
        std::process::exit(1);
    }

    let date = parse_date(&args[1]).with_context(|| format!("Invalid date: {}", args[1]))?;
    let number: usize = args[2].parse().context("Event number must be a positive integer")?;
    if number == 0 {
        bail!("Event number must be >= 1");
    }

    let config = Config::load()?;

    // Collect events the same way fdate-search does, but also track
    // which cache file and href each event came from.
    let mut all_events: Vec<EventWithSource> = Vec::new();

    // Per-key caches
    for (cal_key, _) in &config.calendars {
        let cache_path = CalendarCache::cache_path(cal_key);
        let cache = CalendarCache::load(&cache_path).unwrap_or_default();
        collect_events_with_source(&cache, &cache_path, date, &mut all_events);
    }

    // Scan all json caches in cache dir
    if let Ok(base_dir) = std::fs::read_dir(
        dirs::cache_dir()
            .unwrap_or_default()
            .join("fdate-caldav"),
    ) {
        for entry in base_dir.flatten() {
            let path = entry.path();
            if path.extension().map_or(false, |e| e == "json") {
                if let Ok(cache) = CalendarCache::load(&path) {
                    collect_events_with_source(&cache, &path, date, &mut all_events);
                }
            }
        }
    }

    // Deduplicate and sort identically to fdate-search
    all_events.dedup_by_key(|e| (e.event.uid.clone(), e.event.start));
    all_events.sort_by(|a, b| {
        (a.event.all_day, a.event.start, &a.event.summary)
            .cmp(&(b.event.all_day, b.event.start, &b.event.summary))
    });

    if all_events.is_empty() {
        bail!("No events found on {date}");
    }

    let idx = number - 1;
    if idx >= all_events.len() {
        bail!("Event #{number} does not exist (only {} events on {date})", all_events.len());
    }

    let target = &all_events[idx];

    // Show what we're about to delete
    eprint!("{:>2}. ", number);
    print_event(&target.event);
    eprint!("Delete this event? [y/N] ");
    std::io::stderr().flush()?;

    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        eprintln!("Cancelled.");
        return Ok(());
    }

    // Find the calendar config that owns this cache
    let (cal_key, cal_cfg) = config
        .calendars
        .iter()
        .find(|(k, _)| {
            let p = CalendarCache::cache_path(k);
            p == target.cache_path
        })
        .or_else(|| {
            // Try matching by cache href prefix
            config.calendars.iter().next()
        })
        .context("Cannot determine which calendar config to use")?;

    let password = cal_cfg.get_password()?;
    let client = CalDavClient::new(cal_cfg.url.clone(), cal_cfg.username.clone(), password)?;

    // Resolve relative href against the server base URL
    let base = url::Url::parse(&cal_cfg.url).context("Invalid base URL in config")?;
    let full_url = base.join(&target.event_href)
        .with_context(|| format!("Failed to resolve event href '{}'", target.event_href))?;

    // Delete from server
    client.delete(full_url.as_str(), &target.etag)?;
    eprintln!("Deleted from server.");

    // Remove from local cache
    let mut cache = CalendarCache::load(&target.cache_path).unwrap_or_default();
    cache.events.remove(&target.event_href);
    cache.save(&target.cache_path)?;
    eprintln!("Removed from local cache.");

    let _ = cal_key; // used above in find
    Ok(())
}

struct EventWithSource {
    event: fdate_caldav::events::Event,
    event_href: String,
    etag: String,
    cache_path: PathBuf,
}

fn collect_events_with_source(
    cache: &CalendarCache,
    cache_path: &PathBuf,
    date: NaiveDate,
    out: &mut Vec<EventWithSource>,
) {
    for (href, cached) in &cache.events {
        let events = events_on_date(std::iter::once(cached.ics.clone()), date);
        for event in events {
            out.push(EventWithSource {
                event,
                event_href: href.clone(),
                etag: cached.etag.clone(),
                cache_path: cache_path.clone(),
            });
        }
    }
}

fn print_event(event: &fdate_caldav::events::Event) {
    if event.all_day {
        eprint!("(all day)  ");
    } else {
        let h = event.start.hour();
        let m = event.start.minute();
        let eh = event.end.hour();
        let em = event.end.minute();
        eprint!("{h:02}:{m:02}-{eh:02}:{em:02}  ");
    }
    eprint!("{}", event.summary);
    if let Some(loc) = &event.location {
        if !loc.is_empty() {
            eprint!("  @ {loc}");
        }
    }
    eprintln!();
}

fn parse_date(s: &str) -> Result<NaiveDate> {
    temporis::parse_date(s).with_context(|| format!("Cannot parse date '{s}'"))
}
