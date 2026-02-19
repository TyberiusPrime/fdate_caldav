use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

use crate::caldav::client::CalDavClient;
use crate::caldav::xml;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CalendarCache {
    /// Display name of the calendar
    pub name: String,
    /// Absolute URL of the calendar collection
    pub href: String,
    /// ctag — cheap server-side change indicator
    pub ctag: Option<String>,
    /// WebDAV sync-token for incremental sync
    pub sync_token: Option<String>,
    /// href → event entry
    pub events: HashMap<String, CachedEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedEvent {
    pub etag: String,
    pub ics: String,
}

impl CalendarCache {
    /// Load a cache from disk, returning default if it doesn't exist.
    pub fn load(path: &PathBuf) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read cache at {}", path.display()))?;
        serde_json::from_str(&text)
            .with_context(|| format!("Failed to parse cache at {}", path.display()))
    }

    /// Persist the cache to disk.
    pub fn save(&self, path: &PathBuf) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create cache dir {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self).context("Failed to serialize cache")?;
        std::fs::write(path, text)
            .with_context(|| format!("Failed to write cache to {}", path.display()))
    }

    /// Returns the XDG cache path for a named calendar.
    pub fn cache_path(calendar_key: &str) -> PathBuf {
        let base = dirs::cache_dir()
            .unwrap_or_else(|| PathBuf::from(".cache"))
            .join("fdate-caldav");
        // Sanitize the key for use as a filename
        let safe_key: String = calendar_key
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        base.join(format!("{safe_key}.json"))
    }
}

/// Perform a full or incremental sync of the given calendar URL into the cache.
/// Returns true if anything changed.
pub fn sync_calendar(
    client: &CalDavClient,
    calendar_href: &str,
    ctag: Option<&str>,
    sync_token: Option<&str>,
    cache: &mut CalendarCache,
) -> Result<bool> {
    // Step 1: check ctag — if same, skip
    if let Some(new_ctag) = ctag {
        if cache.ctag.as_deref() == Some(new_ctag) {
            return Ok(false);
        }
    }

    // Step 2: try incremental sync using the PREVIOUSLY STORED sync-token.
    // We only use cache.sync_token here, NOT the freshly-discovered one —
    // the fresh token is the current server state, not a "since" token.
    if let Some(ref prev_token) = cache.sync_token.clone() {
        if let Ok(changed) = sync_incremental(client, calendar_href, prev_token, cache) {
            if let Some(new_ctag) = ctag {
                cache.ctag = Some(new_ctag.to_string());
            }
            // Update to the latest server sync-token
            if let Some(st) = sync_token {
                cache.sync_token = Some(st.to_string());
            }
            return Ok(changed);
        }
        // Fall through to full sync if incremental failed
    }

    // Step 3: full sync via etag REPORT + multiget.
    // After completion, store the discovered sync-token for future incremental syncs.
    let result = sync_full(client, calendar_href, ctag, cache)?;
    if let Some(st) = sync_token {
        cache.sync_token = Some(st.to_string());
    }
    Ok(result)
}

fn sync_incremental(
    client: &CalDavClient,
    href: &str,
    sync_token: &str,
    cache: &mut CalendarCache,
) -> Result<bool> {
    let body = xml::report_sync_collection(sync_token);
    let responses = client.report(href, &body)?;

    let mut changed = false;
    let mut to_fetch: Vec<String> = Vec::new();
    let mut to_delete: Vec<String> = Vec::new();

    for resp in &responses {
        if resp.href == href || resp.href.is_empty() {
            continue;
        }
        let is_deleted = resp.status.as_deref().map_or(false, |s| s.contains("404"));
        if is_deleted {
            to_delete.push(resp.href.clone());
        } else if let Some(new_etag) = &resp.etag {
            let old_etag = cache.events.get(&resp.href).map(|e| e.etag.as_str());
            if old_etag != Some(new_etag.as_str()) {
                to_fetch.push(resp.href.clone());
            }
        }
    }

    for h in &to_delete {
        cache.events.remove(h);
        changed = true;
    }

    if !to_fetch.is_empty() {
        let fetched = multiget(client, href, &to_fetch)?;
        for (event_href, event) in fetched {
            cache.events.insert(event_href, event);
        }
        changed = true;
    }

    Ok(changed)
}

fn sync_full(
    client: &CalDavClient,
    href: &str,
    ctag: Option<&str>,
    cache: &mut CalendarCache,
) -> Result<bool> {
    // Fetch all ETags
    let body = xml::report_calendar_query_all_etags();
    let responses = client.report(href, &body)?;

    let server_etags: HashMap<String, String> = responses
        .into_iter()
        .filter(|r| !r.href.is_empty() && r.href != href)
        .filter_map(|r| r.etag.map(|e| (r.href, e)))
        .collect();

    // Find hrefs that need fetching (new or changed etag)
    let to_fetch: Vec<String> = server_etags
        .iter()
        .filter(|(event_href, new_etag)| {
            cache.events.get(*event_href).map_or(true, |e| &e.etag != *new_etag)
        })
        .map(|(h, _)| h.clone())
        .collect();

    // Remove hrefs that no longer exist on server
    let to_remove: Vec<String> = cache
        .events
        .keys()
        .filter(|h| !server_etags.contains_key(*h))
        .cloned()
        .collect();

    let changed = !to_fetch.is_empty() || !to_remove.is_empty();

    for h in &to_remove {
        cache.events.remove(h);
    }

    if !to_fetch.is_empty() {
        let fetched = multiget(client, href, &to_fetch)?;
        for (event_href, event) in fetched {
            cache.events.insert(event_href, event);
        }
    }

    if let Some(c) = ctag {
        cache.ctag = Some(c.to_string());
    }

    Ok(changed)
}

fn multiget(
    client: &CalDavClient,
    calendar_href: &str,
    hrefs: &[String],
) -> Result<Vec<(String, CachedEvent)>> {
    const CHUNK_SIZE: usize = 50;
    let mut result = Vec::new();

    for chunk in hrefs.chunks(CHUNK_SIZE) {
        let body = xml::report_multiget(chunk);
        let responses = client.report(calendar_href, &body)?;
        for resp in responses {
            if let (Some(ics), Some(etag)) = (resp.calendar_data, resp.etag) {
                result.push((resp.href, CachedEvent { etag, ics }));
            }
        }
    }

    Ok(result)
}
