+
# fdate CalDAV Integration — Implementation Plan
 
## CalDAV Library Choice
 
No existing Rust CalDAV client crate fits our needs:
- `kitchen-fridge`: has caching but only supports VTODO (no VEVENT)
- `minicaldav`: supports VEVENT but no caching, GPL-3.0 (which is fine)
 
**Decision:** Write a thin CalDAV client using `reqwest` + `quick-xml`, with `calcard` for iCal parsing + RRULE expansion.
 
## Dependencies
 
- `reqwest` (blocking) — HTTP client for CalDAV
- `quick-xml` — WebDAV/CalDAV XML parsing
- `calcard` — iCalendar parsing + RRULE expansion + timezones
- `toml-pretty-deser` (git, main branch) — Config deserialization
- `jiff` — Date/time
- `serde` / `serde_json` — Cache serialization
- `dirs` — XDG paths
- `uuid` — UID generation for new events
 
## Architecture
 
```
src/
├── lib.rs                    # Re-exports
├── config.rs                 # TOML config
├── caldav/
│   ├── mod.rs
│   ├── client.rs             # PROPFIND, REPORT, PUT
│   ├── discovery.rs          # Principal → calendar-home → calendars
│   └── xml.rs                # XML builders & parsers
├── cache/
│   ├── mod.rs
│   └── store.rs              # File-based cache with ctag/sync-token
├── events.rs                 # Event model + calcard + RRULE
└── bin/
    ├── fdate_highlight.rs    # dates → --highlight args
    ├── fdate_search.rs       # events on a date (for --search)
    └── fdate_add.rs          # quick-add from CLI
```
 
## Config (`~/.config/fdate-caldav/config.toml`)
 
```toml
[calendars.work]
url = "https://nextcloud.example.com/remote.php/dav"
username = "johndoe"
password_command = "pass show nextcloud"
 
[calendars.personal]
url = "https://cloud.example.com/remote.php/dav"
username = "jane"
password_command = "secret-tool lookup service nextcloud"
calendar_names = ["Personal", "Birthdays"]  # optional filter
```
 
## Binary 1: `fdate-highlight`
 
Outputs `date1,date2,...` for prev/current/next month in YYYY-MM-DD format.
uses cache data, expands RRULEs, collects dates for immediate output.
Then kicks of a background sync.

Bacground syncs cache (ctag check).
 
## Binary 2: `fdate-search <date>`
 
Outputs formatted events for a date. Reads cache only (no sync).
 
## Binary 3: `fdate-add <spec>`
 
Parses CLI string, builds VEVENT, PUTs to server.
 
## Caching
 
- File per calendar at `~/.cache/fdate-caldav/` (use XDG)
- ctag/sync-token based invalidation
- sync-collection REPORT for incremental updates
- Fallback to etag diff + multiget
 
## Implementation Order
 
1. Config parsing
2. CalDAV client core
3. Cache layer
4. iCal parsing + RRULE expansion
5. Binary 1: fdate-highlight
6. Binary 2: fdate-search
7. Binary 3: fdate-add



## Tests: 
use /project/fdate.toml for a real world calendar server
