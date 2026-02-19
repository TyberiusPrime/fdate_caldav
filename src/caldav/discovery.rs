use anyhow::{Context, Result};
use url::Url;

use super::client::CalDavClient;
use super::xml;

#[derive(Debug, Clone)]
pub struct CalendarInfo {
    /// Absolute URL of the calendar collection
    pub href: String,
    pub displayname: String,
    pub ctag: Option<String>,
    pub sync_token: Option<String>,
}

/// Discover all VEVENT-capable calendars accessible via the given client.
///
/// Strategy:
/// 1. PROPFIND base_url for `current-user-principal`
/// 2. PROPFIND principal for `calendar-home-set`
/// 3. PROPFIND calendar-home with Depth:1 to list calendars
///
/// Falls back to treating base_url directly as the calendar home.
pub fn discover_calendars(
    client: &CalDavClient,
    filter_names: Option<&Vec<String>>,
) -> Result<Vec<CalendarInfo>> {
    let base = &client.base_url;

    // Step 1: get principal URL
    let principal_url = get_principal_url(client, base)
        .unwrap_or_else(|_| base.clone());

    // Step 2: get calendar home
    let home_url = get_calendar_home(client, &principal_url)
        .unwrap_or_else(|_| principal_url.clone());

    // Step 3: list calendars
    list_calendars(client, &home_url, filter_names)
}

fn get_principal_url(client: &CalDavClient, url: &str) -> Result<String> {
    let responses = client.propfind(url, "0", &xml::propfind_principal())?;
    let base = Url::parse(url).context("Invalid base URL")?;

    for resp in &responses {
        if let Some(principal) = &resp.principal_href {
            return resolve_url(&base, principal);
        }
    }

    anyhow::bail!("No current-user-principal found at {url}")
}

fn get_calendar_home(client: &CalDavClient, principal_url: &str) -> Result<String> {
    let responses = client.propfind(principal_url, "0", &xml::propfind_calendar_home())?;
    let base = Url::parse(principal_url).context("Invalid principal URL")?;

    for resp in &responses {
        if let Some(home) = &resp.calendar_home_href {
            return resolve_url(&base, home);
        }
    }

    anyhow::bail!("No calendar-home-set found at {principal_url}")
}

fn list_calendars(
    client: &CalDavClient,
    home_url: &str,
    filter_names: Option<&Vec<String>>,
) -> Result<Vec<CalendarInfo>> {
    let responses = client.propfind(home_url, "1", &xml::propfind_calendars())?;
    let base = Url::parse(home_url).context("Invalid calendar home URL")?;

    let mut calendars = Vec::new();
    for resp in responses {
        if !resp.is_calendar {
            continue;
        }
        let displayname = resp.displayname.clone().unwrap_or_default();
        if let Some(names) = filter_names {
            if !names.iter().any(|n| n == &displayname) {
                continue;
            }
        }
        let href = resolve_url(&base, &resp.href)?;
        calendars.push(CalendarInfo {
            href,
            displayname,
            ctag: resp.ctag,
            sync_token: resp.sync_token,
        });
    }

    Ok(calendars)
}

/// Resolve a possibly-relative href against a base URL.
pub fn resolve_url(base: &Url, href: &str) -> Result<String> {
    if href.starts_with("http://") || href.starts_with("https://") {
        return Ok(href.to_string());
    }
    let resolved = base.join(href).with_context(|| format!("Failed to resolve '{href}' against '{base}'"))?;
    Ok(resolved.to_string())
}

/// Refresh ctag/sync-token for a known calendar URL.
pub fn refresh_calendar_info(client: &CalDavClient, href: &str) -> Result<CalendarInfo> {
    let responses = client.propfind(href, "0", &xml::propfind_calendars())?;
    let resp = responses
        .into_iter()
        .next()
        .context("No response from PROPFIND on calendar")?;
    Ok(CalendarInfo {
        href: href.to_string(),
        displayname: resp.displayname.unwrap_or_default(),
        ctag: resp.ctag,
        sync_token: resp.sync_token,
    })
}
