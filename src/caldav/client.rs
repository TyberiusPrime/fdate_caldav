use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use reqwest::Method;

use super::xml::{self, DavResponse};

pub struct CalDavClient {
    pub base_url: String,
    pub username: String,
    pub password: String,
    client: Client,
}

impl CalDavClient {
    pub fn new(base_url: String, username: String, password: String) -> Result<Self> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .context("Failed to create HTTP client")?;
        Ok(Self {
            base_url,
            username,
            password,
            client,
        })
    }

    pub fn propfind(&self, url: &str, depth: &str, body: &str) -> Result<Vec<DavResponse>> {
        let resp = self
            .client
            .request(Method::from_bytes(b"PROPFIND").unwrap(), url)
            .basic_auth(&self.username, Some(&self.password))
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body.to_string())
            .send()
            .with_context(|| format!("PROPFIND {url}"))?;

        let status = resp.status();
        let text = resp.text().context("Failed to read PROPFIND response")?;

        if !status.is_success() && status.as_u16() != 207 {
            bail!("PROPFIND {url} returned {status}:\n{text}");
        }

        Ok(xml::parse_multistatus(&text))
    }

    pub fn report(&self, url: &str, body: &str) -> Result<Vec<DavResponse>> {
        let resp = self
            .client
            .request(Method::from_bytes(b"REPORT").unwrap(), url)
            .basic_auth(&self.username, Some(&self.password))
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body.to_string())
            .send()
            .with_context(|| format!("REPORT {url}"))?;

        let status = resp.status();
        let text = resp.text().context("Failed to read REPORT response")?;

        if !status.is_success() && status.as_u16() != 207 {
            bail!("REPORT {url} returned {status}:\n{text}");
        }

        Ok(xml::parse_multistatus(&text))
    }

    pub fn put(&self, url: &str, ics: &str, etag: Option<&str>) -> Result<String> {
        let mut req = self
            .client
            .put(url)
            .basic_auth(&self.username, Some(&self.password))
            .header("Content-Type", "text/calendar; charset=utf-8");

        if let Some(e) = etag {
            req = req.header("If-Match", format!("\"{e}\""));
        } else {
            req = req.header("If-None-Match", "*");
        }

        let resp = req
            .body(ics.to_string())
            .send()
            .with_context(|| format!("PUT {url}"))?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            bail!("PUT {url} returned {status}:\n{text}");
        }

        // Return the new ETag if provided
        let new_etag = resp
            .headers()
            .get("ETag")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim_matches('"')
            .to_string();

        Ok(new_etag)
    }

    pub fn delete(&self, url: &str, etag: &str) -> Result<()> {
        let resp = self
            .client
            .delete(url)
            .basic_auth(&self.username, Some(&self.password))
            .header("If-Match", format!("\"{etag}\""))
            .send()
            .with_context(|| format!("DELETE {url}"))?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            bail!("DELETE {url} returned {status}:\n{text}");
        }
        Ok(())
    }
}
