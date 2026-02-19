use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use fdate_caldav::{
    cache::{CalendarCache, sync_calendar},
    caldav::{client::CalDavClient, discovery},
    config::Config,
    events::dates_with_events,
};
use std::io::Write;

fn main() {
    if let Err(e) = run() {
        eprintln!("fdate-highlight error: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let config = Config::load()?;

    // Date range: previous, current, and next month
    let today = chrono::Local::now().date_naive();
    let (range_start, range_end) = three_month_range(today);

    let mut all_dates: std::collections::BTreeSet<NaiveDate> = Default::default();

    // Read all cache files from the cache directory
    let cache_dir = dirs::cache_dir()
        .unwrap_or_else(|| std::path::PathBuf::from(".cache"))
        .join("fdate-caldav");
    if let Ok(dir) = std::fs::read_dir(&cache_dir) {
        for entry in dir.flatten() {
            let path = entry.path();
            if path.extension().map_or(false, |e| e == "json") {
                if let Ok(cache) = CalendarCache::load(&path) {
                    let ics_iter = cache.events.values().map(|e| e.ics.clone());
                    let dates = dates_with_events(ics_iter, range_start, range_end);
                    all_dates.extend(dates);
                }
            }
        }
    }

    // Output comma-separated dates FIRST so caller gets data immediately
    let output: Vec<String> = all_dates
        .into_iter()
        .map(|d| format!("{}", d.format("%Y-%m-%d")))
        .collect();
    println!("{}", output.join(","));
    std::io::stdout().flush().ok();

    // Now do background sync (updates cache for next run)
    for (cal_key, cal_cfg) in &config.calendars {
        let password = match cal_cfg.get_password() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("fdate-highlight [{cal_key}]: failed to get password: {e:#}");
                continue;
            }
        };
        if let Err(e) = background_sync(cal_key, &cal_cfg.url, &cal_cfg.username, &password, cal_cfg.calendar_names.as_ref()) {
            eprintln!("fdate-highlight sync [{cal_key}]: {e:#}");
        }
    }

    Ok(())
}

fn three_month_range(today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let prev_month = if today.month() == 1 {
        NaiveDate::from_ymd_opt(today.year() - 1, 12, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(today.year(), today.month() - 1, 1).unwrap()
    };

    let next_month_first = if today.month() == 12 {
        NaiveDate::from_ymd_opt(today.year() + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(today.year(), today.month() + 2, 1).unwrap()
    };
    let next_month_last = next_month_first.pred_opt().unwrap();

    (prev_month, next_month_last)
}

fn background_sync(
    cal_key: &str,
    base_url: &str,
    username: &str,
    password: &str,
    filter_names: Option<&Vec<String>>,
) -> Result<()> {
    let client = CalDavClient::new(base_url.to_string(), username.to_string(), password.to_string())?;
    let calendars = discovery::discover_calendars(&client, filter_names)?;

    for cal_info in calendars {
        let cache_key = format!("{cal_key}_{}", sanitize(&cal_info.displayname));
        let cache_path = CalendarCache::cache_path(&cache_key);
        let mut cache = CalendarCache::load(&cache_path).unwrap_or_default();
        cache.name = cal_info.displayname.clone();
        cache.href = cal_info.href.clone();

        let changed = sync_calendar(
            &client,
            &cal_info.href,
            cal_info.ctag.as_deref(),
            cal_info.sync_token.as_deref(),
            &mut cache,
        )?;

        if changed || cache.ctag.is_none() {
            cache.save(&cache_path)?;
        }
    }

    Ok(())
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .collect()
}
