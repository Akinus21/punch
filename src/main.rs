use anyhow::{Context, Result};
use clap::Parser;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "whitelist-beacon")]
struct Cli {
    /// Run once and exit instead of looping
    #[arg(long)]
    once: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Config {
    endpoint: String,
    rivet_key: String,
    username: String,
    device_name: String,
    /// Interval in seconds between beacons
    interval_secs: u64,
}

#[derive(Serialize)]
struct UpdateRequest<'a> {
    username: &'a str,
    device_name: &'a str,
}

#[derive(Debug, Deserialize)]
struct UpdateResponse {
    status: Option<String>,
    ip: Option<String>,
    error: Option<String>,
}

fn config_path() -> Result<PathBuf> {
    let proj = ProjectDirs::from("com", "akinus21", "whitelist-beacon")
        .context("could not determine config directory")?;
    let dir = proj.config_dir();
    fs::create_dir_all(dir)?;
    Ok(dir.join("config.toml"))
}

fn load_config() -> Result<Config> {
    let path = config_path()?;
    if !path.exists() {
        anyhow::bail!(
            "No config found at {}. Create it with:\n\n\
            endpoint = \"https://whitelist.akinus21.com/update\"\n\
            rivet_key = \"<your_rivet_key>\"\n\
            username = \"gabriel\"\n\
            device_name = \"laptop\"\n\
            interval_secs = 300\n",
            path.display()
        );
    }
    let content = fs::read_to_string(&path)?;
    let cfg: Config = toml::from_str(&content)
        .with_context(|| format!("failed to parse config at {}", path.display()))?;
    Ok(cfg)
}

fn beacon(client: &reqwest::blocking::Client, cfg: &Config) -> Result<()> {
    let body = UpdateRequest {
        username: &cfg.username,
        device_name: &cfg.device_name,
    };

    let resp = client
        .post(&cfg.endpoint)
        .bearer_auth(&cfg.rivet_key)
        .json(&body)
        .send()
        .context("request failed")?;

    let status = resp.status();
    let parsed: UpdateResponse = resp
        .json()
        .unwrap_or(UpdateResponse { status: None, ip: None, error: None });

    if status.is_success() {
        println!(
            "[{}] {} (ip: {})",
            chrono_now(),
            parsed.status.unwrap_or_else(|| "ok".into()),
            parsed.ip.unwrap_or_else(|| "unknown".into())
        );
    } else {
        eprintln!(
            "[{}] request failed ({}): {}",
            chrono_now(),
            status,
            parsed.error.unwrap_or_else(|| "unknown error".into())
        );
    }

    Ok(())
}

fn chrono_now() -> String {
    // Avoids pulling in chrono just for a timestamp
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let cfg = load_config()?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(65)) // Duo push can take up to ~60s on first registration
        .build()?;

    if cli.once {
        beacon(&client, &cfg)?;
        return Ok(());
    }

    loop {
        if let Err(e) = beacon(&client, &cfg) {
            eprintln!("[{}] error: {e:#}", chrono_now());
        }
        thread::sleep(Duration::from_secs(cfg.interval_secs));
    }
}
