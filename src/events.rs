use anyhow::Result;
use calcard::icalendar::{
    ICalendar, ICalendarComponentType, ICalendarParameterName, ICalendarParameterValue,
    ICalendarProperty, ICalendarValue, ICalendarValueType,
};
use calcard::common::timezone::Tz;
use chrono::{DateTime, NaiveDate, TimeZone, Utc};

/// A single (possibly recurring) event occurrence.
#[derive(Debug, Clone)]
pub struct Event {
    pub uid: String,
    pub summary: String,
    pub description: Option<String>,
    pub location: Option<String>,
    /// Start time in UTC
    pub start: DateTime<Utc>,
    /// End time in UTC
    pub end: DateTime<Utc>,
    /// True if this is a date-only (all-day) event
    pub all_day: bool,
}

impl Event {
    pub fn start_date(&self) -> NaiveDate {
        self.start.date_naive()
    }

    pub fn end_date(&self) -> NaiveDate {
        let d = self.end.date_naive();
        // For all-day events CalDAV uses exclusive DTEND (day after last day)
        if self.all_day && d > self.start.date_naive() {
            d.pred_opt().unwrap_or(d)
        } else {
            d
        }
    }

    /// Does this event occurrence cover the given date?
    pub fn covers_date(&self, date: NaiveDate) -> bool {
        date >= self.start_date() && date <= self.end_date()
    }
}

/// Parse all events from a raw ICS string, expanding recurrences.
/// Returns events whose occurrences overlap [range_start, range_end].
pub fn parse_and_expand(
    ics: &str,
    range_start: NaiveDate,
    range_end: NaiveDate,
    limit: usize,
) -> Result<Vec<Event>> {
    let mut parser = calcard::Parser::new(ics);
    let entry = parser.entry();

    let ical = match entry {
        calcard::Entry::ICalendar(ic) => ic,
        _ => return Ok(Vec::new()),
    };

    collect_events(&ical, range_start, range_end, limit)
}

fn collect_events(
    ical: &ICalendar,
    range_start: NaiveDate,
    range_end: NaiveDate,
    limit: usize,
) -> Result<Vec<Event>> {
    use calcard::icalendar::dates::TimeOrDelta;

    let expanded = ical.expand_dates(Tz::UTC, limit);
    let mut events = Vec::new();

    let range_start_ts = range_start.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
    let range_end_ts = range_end.and_hms_opt(23, 59, 59).unwrap().and_utc().timestamp();

    for cal_event in &expanded.events {
        let start = &cal_event.start;

        let end = match &cal_event.end {
            TimeOrDelta::Time(t) => t.clone(),
            TimeOrDelta::Delta(delta) => *start + *delta,
        };

        let start_ts = start.timestamp();
        let end_ts = end.timestamp();

        // Filter to our date range
        if end_ts < range_start_ts || start_ts > range_end_ts {
            continue;
        }

        let comp_id = cal_event.comp_id as usize;
        if comp_id >= ical.components.len() {
            continue;
        }
        let component = &ical.components[comp_id];

        if component.component_type != ICalendarComponentType::VEvent {
            continue;
        }

        let uid = get_text_property(component, ICalendarProperty::Uid)
            .unwrap_or_else(|| format!("event-{comp_id}"));
        let summary = get_text_property(component, ICalendarProperty::Summary)
            .unwrap_or_default();
        let description = get_text_property(component, ICalendarProperty::Description);
        let location = get_text_property(component, ICalendarProperty::Location);
        let all_day = is_all_day(component);

        let start_utc = Utc.timestamp_opt(start_ts, 0).unwrap();
        let end_utc = Utc.timestamp_opt(end_ts, 0).unwrap();

        events.push(Event {
            uid,
            summary,
            description,
            location,
            start: start_utc,
            end: end_utc,
            all_day,
        });
    }

    Ok(events)
}

fn get_text_property(
    component: &calcard::icalendar::ICalendarComponent,
    prop: ICalendarProperty,
) -> Option<String> {
    component.entries.iter().find(|e| e.name == prop).and_then(|e| {
        e.values.first().and_then(|v| {
            if let ICalendarValue::Text(s) = v {
                Some(s.clone())
            } else {
                None
            }
        })
    })
}

fn is_all_day(component: &calcard::icalendar::ICalendarComponent) -> bool {
    component
        .entries
        .iter()
        .find(|e| e.name == ICalendarProperty::Dtstart)
        .map_or(false, |entry| {
            // Check VALUE=DATE parameter
            let has_date_param = entry.params.iter().any(|p| {
                p.name == ICalendarParameterName::Value
                    && matches!(&p.value, ICalendarParameterValue::Value(ICalendarValueType::Date))
            });
            if has_date_param {
                return true;
            }
            // Also check if PartialDateTime has no hour component (date-only)
            entry.values.first().map_or(false, |v| {
                if let ICalendarValue::PartialDateTime(dt) = v {
                    dt.hour.is_none()
                } else {
                    false
                }
            })
        })
}

/// Collect all dates in [range_start, range_end] that have at least one event.
pub fn dates_with_events(
    ics_entries: impl Iterator<Item = String>,
    range_start: NaiveDate,
    range_end: NaiveDate,
) -> Vec<NaiveDate> {
    use std::collections::BTreeSet;
    let mut dates: BTreeSet<NaiveDate> = BTreeSet::new();

    for ics in ics_entries {
        if let Ok(events) = parse_and_expand(&ics, range_start, range_end, 5000) {
            for event in events {
                let mut d = event.start_date().max(range_start);
                let end = event.end_date().min(range_end);
                while d <= end {
                    dates.insert(d);
                    match d.succ_opt() {
                        Some(next) => d = next,
                        None => break,
                    }
                }
            }
        }
    }

    dates.into_iter().collect()
}

/// Find events on a specific date, sorted by start time.
pub fn events_on_date(
    ics_entries: impl Iterator<Item = String>,
    date: NaiveDate,
) -> Vec<Event> {
    let mut events: Vec<Event> = Vec::new();

    for ics in ics_entries {
        if let Ok(mut evs) = parse_and_expand(&ics, date, date, 5000) {
            events.append(&mut evs);
        }
    }

    events.sort_by_key(|e| e.start);
    events
}
