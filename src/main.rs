#[macro_use]
mod util;

mod mcp;
mod pack;
mod scaffold;
mod security;
mod validate;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use util::state_dir;

#[derive(Parser, Debug)]
#[command(
    name = "skilldevelopment",
    version,
    about = "SkillDevelopment: create, validate and package agent skills (Rust reimplementation of the skill-creator workflow)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Scaffold a new skill: SKILL.md template + resources + evals.json
    Init {
        /// Kebab-case skill name (max 64 chars)
        name: String,
        /// Parent directory; the skill is created as <directory>/<name>
        #[arg(long, default_value = ".")]
        directory: PathBuf,
        /// Optional pushy trigger description to prefill
        #[arg(long)]
        description: Option<String>,
    },
    /// Validate a skill directory (frontmatter, naming, limits, size hints)
    Validate {
        /// Skill directory
        path: PathBuf,
        #[arg(long)]
        json: bool,
        /// Also run SkillScanDetector and fail on DO_NOT_INSTALL
        #[arg(long)]
        security_scan: bool,
    },
    /// Package a validated skill into a distributable .zip
    Pack {
        /// Skill directory
        path: PathBuf,
        /// Output .zip path (default: <dir>/<name>.zip)
        #[arg(long)]
        output: Option<PathBuf>,
        /// Include evals/ in the archive (excluded by default)
        #[arg(long)]
        include_evals: bool,
        /// Run SkillScanDetector before packaging and stop on DO_NOT_INSTALL
        #[arg(long)]
        security_scan: bool,
    },
    /// Register the MCP server in opencode.json without removing existing entries
    Install {
        /// OpenCode configuration directory (defaults to $OPENCODE_CONFIG_DIR or ~/.config/opencode)
        #[arg(long)]
        config_dir: Option<PathBuf>,
    },
    /// Run the MCP stdio server
    Mcp,
    /// Installation health check
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Print version
    Version,
}

fn run_init(name: &str, directory: &PathBuf, description: Option<&str>) -> Result<()> {
    let created = scaffold::init(directory, name, description)?;
    crate::outln!("scaffolded skill at {}", created.display());
    crate::outln!("next steps:");
    crate::outln!("  1. fill in the TODOs in SKILL.md (pushy description first)");
    crate::outln!("  2. draft 2-3 realistic test prompts in evals/evals.json");
    crate::outln!("  3. validate: skilldevelopment validate {}", created.display());
    crate::outln!("  4. package: skilldevelopment pack {}", created.display());
    Ok(())
}

fn run_validate(path: &PathBuf, json_out: bool, security_scan: bool) -> Result<()> {
    let value = validate::validate_with_options(path, security_scan);
    let valid = value["valid"].as_bool().unwrap_or(false);
    if json_out {
        crate::outln!("{}", serde_json::to_string_pretty(&value)?);
        if !valid {
            std::process::exit(1);
        }
        return Ok(());
    }
    crate::outln!(
        "skilldevelopment: {}",
        if valid { "valid" } else { "invalid" }
    );
    for e in value["errors"].as_array().cloned().unwrap_or_default() {
        crate::outln!("error: {}", e.as_str().unwrap_or(""));
    }
    for w in value["warnings"].as_array().cloned().unwrap_or_default() {
        crate::outln!("warning: {}", w.as_str().unwrap_or(""));
    }
    if !valid {
        std::process::exit(1);
    }
    Ok(())
}

fn run_pack(
    path: &PathBuf,
    output: Option<PathBuf>,
    include_evals: bool,
    security_scan: bool,
) -> Result<()> {
    let out = output.unwrap_or_else(|| {
        let name = path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("skill")
            .to_string();
        path.join(format!("{}.zip", name))
    });
    let options = pack::PackOptions {
        include_evals,
        security_scan,
    };
    let added = pack::pack(path, &out, &options)?;
    crate::outln!("packaged {} file(s) into {}", added, out.display());
    Ok(())
}

fn doctor_value() -> serde_json::Value {
    let state = state_dir();
    let writable = util::ensure_dir(&state).is_ok();
    let home = util::home_dir();
    let opencode_dir = std::env::var("OPENCODE_CONFIG_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config").join("opencode"));
    let registered = std::fs::read_to_string(opencode_dir.join("opencode.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| {
            v.pointer("/mcp/skilldevelopment")
                .map(|_| true)
        })
        .unwrap_or(false);
    let scanner = security::find_scanner();
    serde_json::json!({
        "ok": writable,
        "version": env!("CARGO_PKG_VERSION"),
        "state_directory": state.display().to_string(),
        "state_writable": writable,
        "mcp_registered": registered,
        "security_scanner": scanner.as_ref().map(|p| p.display().to_string()),
    })
}

fn run_doctor(json_out: bool) -> Result<()> {
    let v = doctor_value();
    if json_out {
        crate::outln!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    crate::outln!("SkillDevelopment {}", env!("CARGO_PKG_VERSION"));
    crate::outln!("state directory: {}", v["state_directory"].as_str().unwrap_or(""));
    crate::outln!("state writable: {}", v["state_writable"]);
    crate::outln!("mcp registered: {}", v["mcp_registered"]);
    crate::outln!(
        "security scanner: {}",
        v["security_scanner"].as_str().unwrap_or("not found")
    );
    Ok(())
}

fn write_config_atomic(path: &std::path::Path, content: &str) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    if !parent.is_dir() {
        anyhow::bail!("config directory does not exist: {}", parent.display());
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow::anyhow!("invalid config file name"))?;
    let tmp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
    #[cfg(unix)]
    let options = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        options
    };
    #[cfg(not(unix))]
    let mut options = {
        use std::fs::OpenOptions;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        options
    };
    let mut file = options
        .open(&tmp)
        .with_context(|| format!("create {}", tmp.display()))?;
    use std::io::Write;
    file.write_all(content.as_bytes())?;
    file.sync_all().ok();
    drop(file);
    std::fs::rename(&tmp, path)
        .with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

fn run_install(config_dir: Option<PathBuf>) -> Result<()> {
    let config_dir = match config_dir {
        Some(dir) => dir,
        None => match std::env::var_os("OPENCODE_CONFIG_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => util::home_dir().join(".config").join("opencode"),
        },
    };
    let config_dir = config_dir
        .canonicalize()
        .with_context(|| format!("OpenCode config directory not found: {}", config_dir.display()))?;
    let bin = config_dir.join("bin").join("skilldevelopment");
    let bin_text = bin
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("binary path is not valid UTF-8"))?
        .to_string();
    let config_path = config_dir.join("opencode.json");
    let raw = match std::fs::read_to_string(&config_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "{}".to_string(),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot read {}", config_path.display()))
        }
    };
    let mut config: serde_json::Value = serde_json::from_str(&raw)
        .with_context(|| format!("{} is not valid JSON", config_path.display()))?;
    let object = config
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("{} must contain a JSON object", config_path.display()))?;
    let mcp = object
        .entry("mcp")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    let mcp_object = mcp
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("'mcp' in {} must be an object", config_path.display()))?;
    let desired = serde_json::json!({
        "type": "local",
        "command": [bin_text, "mcp"]
    });
    if mcp_object.get("skilldevelopment") == Some(&desired) {
        crate::outln!(
            "skilldevelopment MCP server already registered in {}",
            config_path.display()
        );
        return Ok(());
    }
    mcp_object.insert("skilldevelopment".to_string(), desired);
    let mut rendered = serde_json::to_string_pretty(&config)?;
    rendered.push('\n');
    write_config_atomic(&config_path, &rendered)?;
    crate::outln!("registered skilldevelopment MCP server in {}", config_path.display());
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    let result: Result<()> = match cli.command {
        Commands::Init { name, directory, description } => {
            run_init(&name, &directory, description.as_deref())
        }
        Commands::Validate { path, json, security_scan } => {
            run_validate(&path, json, security_scan)
        }
        Commands::Pack { path, output, include_evals, security_scan } => {
            run_pack(&path, output, include_evals, security_scan)
        }
        Commands::Install { config_dir } => run_install(config_dir),
        Commands::Mcp => {
            let code = mcp::run();
            std::process::exit(code);
        }
        Commands::Doctor { json } => run_doctor(json),
        Commands::Version => {
            crate::outln!("skilldevelopment {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    };
    if let Err(e) = result {
        eprintln!("skilldevelopment: {:#}", e);
        std::process::exit(1);
    }
}
