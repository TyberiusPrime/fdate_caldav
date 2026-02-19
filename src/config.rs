use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub calendars: HashMap<String, CalendarConfig>,
}

#[derive(Debug, Deserialize)]
pub struct CalendarConfig {
    pub url: String,
    pub username: String,
    /// Plaintext password (use only for testing)
    pub password: Option<String>,
    /// Shell command whose stdout is the password
    pub password_command: Option<String>,
    /// If set, only sync calendars whose displayName is in this list
    pub calendar_names: Option<Vec<String>>,
}

impl CalendarConfig {
    pub fn get_password(&self) -> Result<String> {
        if let Some(p) = &self.password {
            return Ok(p.clone());
        }
        if let Some(cmd) = &self.password_command {
            let output = std::process::Command::new("sh")
                .arg("-c")
                .arg(cmd)
                .output()
                .with_context(|| format!("Failed to run password_command: {cmd}"))?;
            if !output.status.success() {
                bail!(
                    "password_command failed with status {}: {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return Ok(String::from_utf8(output.stdout)
                .context("password_command output is not UTF-8")?
                .trim()
                .to_string());
        }
        bail!("Calendar config has neither 'password' nor 'password_command'")
    }
}

impl Config {
    /// Load config from ~/.config/fdate-caldav/config.toml or ./fdate.toml
    pub fn load() -> Result<Self> {
        let path = Self::find_config_path()?;
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("Failed to read config from {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("Failed to parse config at {}", path.display()))
    }

    fn find_config_path() -> Result<PathBuf> {
        if let Some(dir) = dirs::config_dir() {
            let p = dir.join("fdate-caldav").join("config.toml");
            if p.exists() {
                return Ok(p);
            }
        }
        let p = PathBuf::from("fdate.toml");
        if p.exists() {
            return Ok(p);
        }
        bail!("No config found. Create ~/.config/fdate-caldav/config.toml or ./fdate.toml")
    }
}
