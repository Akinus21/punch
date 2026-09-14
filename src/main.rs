use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

const PROJECT: &str = "punch";
const QUALIFIER: &str = "com";
const ORGANIZATION: &str = "akinus21";

#[derive(Subcommand)]
enum Command {
    /// Run the beacon loop (default)
    Run {
        /// Run once and exit instead of looping
        #[arg(long)]
        once: bool,
    },
    /// Interactively set up the config file
    Setup,
    /// Validate the config file and test the endpoint
    Doctor,
}

impl Default for Command {
    fn default() -> Self {
        Command::Run { once: false }
    }
}

#[derive(Parser)]
#[command(name = PROJECT)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Command>,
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

impl Config {
    /// Validate the config values.
    fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();

        if self.endpoint.is_empty() {
            errors.push("endpoint cannot be empty".into());
        } else if !self.endpoint.starts_with("http://") && !self.endpoint.starts_with("https://") {
            errors.push("endpoint must start with http:// or https://".into());
        }

        if self.rivet_key.is_empty() {
            errors.push("rivet_key cannot be empty".into());
        }

        if self.username.is_empty() {
            errors.push("username cannot be empty".into());
        }

        if self.device_name.is_empty() {
            errors.push("device_name cannot be empty".into());
        }

        if self.interval_secs == 0 {
            errors.push("interval_secs must be greater than 0".into());
        }

        errors
    }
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
    let proj = ProjectDirs::from(QUALIFIER, ORGANIZATION, PROJECT)
        .context("could not determine config directory")?;
    let dir = proj.config_dir();
    fs::create_dir_all(dir)?;
    Ok(dir.join("config.toml"))
}

fn load_config() -> Result<Config> {
    let path = config_path()?;
    if !path.exists() {
        bail!(
            "No config found at {}.\n\n\
            Run '{} setup' to create it interactively.",
            path.display(),
            PROJECT
        );
    }
    let content = fs::read_to_string(&path)
        .with_context(|| format!("failed to read config at {}", path.display()))?;
    let cfg: Config = toml::from_str(&content)
        .with_context(|| format!("failed to parse config at {}", path.display()))?;

    let errors = cfg.validate();
    if !errors.is_empty() {
        bail!(
            "Config validation failed:\n{}",
            errors.iter().map(|e| format!("  - {}", e)).collect::<Vec<_>>().join("\n")
        );
    }

    Ok(cfg)
}

fn prompt(prompt: &str, default: Option<&str>) -> String {
    loop {
        print!("{}{}: ", prompt, default.map(|d| format!(" [{}]", d)).unwrap_or_default());
        io::stdout().flush().unwrap();
        let mut line = String::new();
        if io::stdin().read_line(&mut line).is_ok() {
            let line = line.trim();
            if !line.is_empty() {
                return line.to_string();
            }
            if let Some(d) = default {
                return d.to_string();
            }
        }
        if default.is_some() {
            return default.unwrap().to_string();
        }
        println!("  This field is required.");
    }
}

fn prompt_password(prompt: &str) -> String {
    loop {
        print!("{}: ", prompt);
        io::stdout().flush().unwrap();
        let mut line = String::new();
        if io::stdin().read_line(&mut line).is_ok() {
            let line = line.trim();
            if !line.is_empty() {
                return line.to_string();
            }
        }
        println!("  This field is required.");
    }
}

fn do_setup() -> Result<()> {
    let path = config_path()?;

    if path.exists() {
        print!("Config already exists at {}. Overwrite? [y/N]: ", path.display());
        io::stdout().flush().unwrap();
        let mut confirm = String::new();
        io::stdin().read_line(&mut confirm).unwrap();
        if confirm.trim().to_lowercase() != "y" {
            println!("Aborted.");
            return Ok(());
        }
    }

    println!("\n=== {} setup ===\n", PROJECT);
    println!("Press Enter to accept the default value shown in brackets.\n");

    let endpoint = prompt("endpoint", Some("https://whitelist.akinus21.com/update"));
    let rivet_key = prompt_password("rivet_key");
    let username = prompt("username", Some("gabriel"));
    let device_name = prompt("device_name", Some("laptop"));
    let interval_secs = loop {
        let val = prompt("interval_secs (seconds)", Some("300"));
        match val.parse::<u64>() {
            Ok(n) if n > 0 => break n,
            _ => println!("  Must be a positive integer."),
        }
    };

    let cfg = Config {
        endpoint,
        rivet_key,
        username,
        device_name,
        interval_secs,
    };

    let toml = toml::to_string_pretty(&cfg).context("failed to serialize config")?;
    fs::write(&path, &toml).with_context(|| format!("failed to write config to {}", path.display()))?;

    println!("\nConfig written to {}\n", path.display());

    // Validate the written config
    let errors = cfg.validate();
    if errors.is_empty() {
        println!("✓ Config is valid.\n");
    } else {
        println!("✗ Config has validation errors:\n{}", errors.iter().map(|e| format!("  - {}", e)).collect::<Vec<_>>().join("\n"));
    }

    Ok(())
}

fn do_doctor() -> Result<()> {
    let cfg = load_config()?;

    println!("=== {} doctor ===\n", PROJECT);
    println!("Config: {}", config_path().unwrap().display());
    println!("Endpoint: {}", cfg.endpoint);
    println!("Username: {}", cfg.username);
    println!("Device:   {}\n", cfg.device_name);

    // Validate
    let errors = cfg.validate();
    if errors.is_empty() {
        println!("✓ Config is valid.");
    } else {
        println!("✗ Config validation failed:");
        for e in &errors {
            println!("  - {}", e);
        }
        return Ok(());
    }

    // Test endpoint
    println!("\nTesting endpoint...\n");

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .context("failed to build HTTP client")?;

    let body = UpdateRequest {
        username: &cfg.username,
        device_name: &cfg.device_name,
    };

    match client.post(&cfg.endpoint).bearer_auth(&cfg.rivet_key).json(&body).send() {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                match resp.json::<UpdateResponse>() {
                    Ok(parsed) => {
                        println!("✓ Endpoint responded successfully:");
                        if let Some(s) = &parsed.status {
                            println!("  status: {}", s);
                        }
                        if let Some(ip) = &parsed.ip {
                            println!("  ip:     {}", ip);
                        }
                        if let Some(e) = &parsed.error {
                            println!("  error:  {}", e);
                        }
                    }
                    Err(e) => {
                        println!("✓ Request succeeded but failed to parse response: {}", e);
                    }
                }
            } else {
                let parsed: UpdateResponse = resp.json().unwrap_or(UpdateResponse {
                    status: None,
                    ip: None,
                    error: None,
                });
                println!("✗ Request failed ({}): {}", status, parsed.error.unwrap_or_else(|| "unknown error".into()));
            }
        }
        Err(e) => {
            println!("✗ Request failed: {:#}", e);
        }
    }

    Ok(())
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
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.cmd.unwrap_or_default() {
        Command::Setup => do_setup()?,
        Command::Doctor => do_doctor()?,
        Command::Run { once } => {
            let cfg = load_config()?;
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(65))
                .build()?;

            if once {
                beacon(&client, &cfg)?;
            } else {
                println!("Starting {} beacon (interval: {}s)...", PROJECT, cfg.interval_secs);
                loop {
                    if let Err(e) = beacon(&client, &cfg) {
                        eprintln!("[{}] error: {:#}", chrono_now(), e);
                    }
                    thread::sleep(Duration::from_secs(cfg.interval_secs));
                }
            }
        }
    }

    Ok(())
}
