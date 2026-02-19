/// XML namespaces used in CalDAV
pub const NS_DAV: &str = "DAV:";
pub const NS_CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
pub const NS_CS: &str = "http://calendarserver.org/ns/";

// ─── XML Builders ────────────────────────────────────────────────────────────

pub fn propfind_principal() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<propfind xmlns="DAV:">
  <prop>
    <current-user-principal/>
  </prop>
</propfind>"#
        .to_string()
}

pub fn propfind_calendar_home() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<propfind xmlns="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <prop>
    <c:calendar-home-set/>
  </prop>
</propfind>"#
        .to_string()
}

pub fn propfind_calendars() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<propfind xmlns="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/">
  <prop>
    <resourcetype/>
    <displayname/>
    <cs:getctag/>
    <sync-token/>
  </prop>
</propfind>"#
        .to_string()
}

pub fn report_calendar_query_all_etags() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<calendar-query xmlns="urn:ietf:params:xml:ns:caldav" xmlns:d="DAV:">
  <d:prop>
    <d:getetag/>
  </d:prop>
  <filter>
    <comp-filter name="VCALENDAR">
      <comp-filter name="VEVENT"/>
    </comp-filter>
  </filter>
</calendar-query>"#
        .to_string()
}

pub fn report_multiget(hrefs: &[String]) -> String {
    let href_lines: String = hrefs
        .iter()
        .map(|h| format!("  <d:href>{h}</d:href>\n"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<calendar-multiget xmlns="urn:ietf:params:xml:ns:caldav" xmlns:d="DAV:">
  <d:prop>
    <d:getetag/>
    <calendar-data/>
  </d:prop>
{href_lines}</calendar-multiget>"#
    )
}

pub fn report_sync_collection(sync_token: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sync-collection xmlns="DAV:">
  <sync-token>{sync_token}</sync-token>
  <sync-level>1</sync-level>
  <prop>
    <getetag/>
  </prop>
</sync-collection>"#
    )
}

// ─── XML Parsers ─────────────────────────────────────────────────────────────

use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Default, Clone)]
pub struct DavResponse {
    pub href: String,
    /// HTTP status string from this response (e.g. "HTTP/1.1 200 OK")
    pub status: Option<String>,
    pub etag: Option<String>,
    pub displayname: Option<String>,
    pub ctag: Option<String>,
    pub sync_token: Option<String>,
    pub calendar_data: Option<String>,
    pub is_calendar: bool,
    pub is_collection: bool,
    pub principal_href: Option<String>,
    pub calendar_home_href: Option<String>,
}

/// Properties collected within one <propstat> block
#[derive(Debug, Default)]
struct PropstatProps {
    etag: Option<String>,
    displayname: Option<String>,
    ctag: Option<String>,
    sync_token: Option<String>,
    calendar_data: Option<String>,
    is_calendar: bool,
    is_collection: bool,
    principal_href: Option<String>,
    calendar_home_href: Option<String>,
}

pub fn parse_multistatus(xml: &str) -> Vec<DavResponse> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut responses: Vec<DavResponse> = Vec::new();
    // Current response being built
    let mut current: Option<DavResponse> = None;
    // Properties collected in the current propstat
    let mut propstat_props = PropstatProps::default();
    // All propstat blocks for the current response: (status_ok, props)
    let mut propstat_list: Vec<(bool, PropstatProps)> = Vec::new();

    let mut path: Vec<String> = Vec::new();
    let mut text_buf = String::new();
    let mut propstat_status = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let local = local_name(e.name().as_ref());
                path.push(local.clone());
                text_buf.clear();

                match local.as_str() {
                    "response" => {
                        current = Some(DavResponse::default());
                        propstat_list.clear();
                    }
                    "propstat" => {
                        propstat_props = PropstatProps::default();
                        propstat_status.clear();
                    }
                    "calendar" => {
                        propstat_props.is_calendar = true;
                    }
                    "collection" => {
                        propstat_props.is_collection = true;
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let local = local_name(e.name().as_ref());
                match local.as_str() {
                    "calendar" => propstat_props.is_calendar = true,
                    "collection" => propstat_props.is_collection = true,
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                text_buf = e.decode().unwrap_or_default().into_owned();
            }
            Ok(Event::CData(e)) => {
                text_buf = String::from_utf8_lossy(e.as_ref()).into_owned();
            }
            Ok(Event::End(e)) => {
                let local = local_name(e.name().as_ref());
                path.pop();
                let parent = path.last().map(|s| s.as_str()).unwrap_or("");

                match local.as_str() {
                    "href" => {
                        if parent == "response" {
                            if let Some(ref mut r) = current {
                                r.href = text_buf.trim().to_string();
                            }
                        } else if parent == "current-user-principal" {
                            propstat_props.principal_href = Some(text_buf.trim().to_string());
                        } else if parent == "calendar-home-set" {
                            propstat_props.calendar_home_href = Some(text_buf.trim().to_string());
                        }
                    }
                    "status" => {
                        if parent == "propstat" {
                            propstat_status = text_buf.trim().to_string();
                        } else if parent == "response" {
                            // top-level response status (for sync-collection 404s)
                            if let Some(ref mut r) = current {
                                r.status = Some(text_buf.trim().to_string());
                            }
                        }
                    }
                    "getetag" => {
                        propstat_props.etag =
                            Some(text_buf.trim().trim_matches('"').to_string());
                    }
                    "displayname" => {
                        propstat_props.displayname = Some(text_buf.trim().to_string());
                    }
                    "getctag" => {
                        propstat_props.ctag = Some(text_buf.trim().to_string());
                    }
                    "sync-token" => {
                        propstat_props.sync_token = Some(text_buf.trim().to_string());
                    }
                    "calendar-data" => {
                        propstat_props.calendar_data = Some(text_buf.clone());
                    }
                    "propstat" => {
                        // Commit propstat: remember status + props
                        let ok = propstat_status.contains("200");
                        let props = std::mem::take(&mut propstat_props);
                        propstat_list.push((ok, props));
                        propstat_status.clear();
                    }
                    "response" => {
                        if let Some(mut resp) = current.take() {
                            // Merge properties from all 200-OK propstats
                            for (ok, props) in propstat_list.drain(..) {
                                if ok {
                                    if props.etag.is_some() {
                                        resp.etag = props.etag;
                                    }
                                    if props.displayname.is_some() {
                                        resp.displayname = props.displayname;
                                    }
                                    if props.ctag.is_some() {
                                        resp.ctag = props.ctag;
                                    }
                                    if props.sync_token.is_some() {
                                        resp.sync_token = props.sync_token;
                                    }
                                    if props.calendar_data.is_some() {
                                        resp.calendar_data = props.calendar_data;
                                    }
                                    if props.is_calendar {
                                        resp.is_calendar = true;
                                    }
                                    if props.is_collection {
                                        resp.is_collection = true;
                                    }
                                    if props.principal_href.is_some() {
                                        resp.principal_href = props.principal_href;
                                    }
                                    if props.calendar_home_href.is_some() {
                                        resp.calendar_home_href = props.calendar_home_href;
                                    }
                                }
                            }
                            responses.push(resp);
                        }
                    }
                    _ => {}
                }
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }

    responses
}

fn local_name(name: &[u8]) -> String {
    let s = std::str::from_utf8(name).unwrap_or("");
    s.split(':').last().unwrap_or(s).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_multistatus_with_ctag() {
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/" xmlns:cal="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/calendars/test/default/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/><cal:calendar/></d:resourcetype>
        <d:displayname>Default calendar</d:displayname>
        <cs:getctag>http://sabre.io/ns/sync/1</cs:getctag>
        <d:sync-token>http://sabre.io/ns/sync/1</d:sync-token>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;
        let responses = parse_multistatus(xml);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].href, "/calendars/test/default/");
        assert_eq!(responses[0].displayname.as_deref(), Some("Default calendar"));
        assert_eq!(responses[0].ctag.as_deref(), Some("http://sabre.io/ns/sync/1"));
        assert!(responses[0].is_calendar);
        assert!(responses[0].is_collection);
    }
}
