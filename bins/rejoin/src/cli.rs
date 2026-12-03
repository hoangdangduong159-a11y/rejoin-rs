// path: bins/rejoin/src/cli.rs
// context: Rust 2021 / bins/rejoin / Clap v4 CLI argument schema / Rejoin RS v5.0

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "rejoin",
    version,
    about = "Rejoin RS v5.0 — High-performance Rust Roblox Auto-Rejoin, Hybrid Monitor & Web Panel for Android/Termux"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Run hybrid auto-rejoin engine in foreground (with optional :8787 Web Panel)
    Run {
        #[arg(long)]
        web: bool,
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        token: Option<String>,
    },
    /// Manage background daemon via Unix socket IPC
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Run standalone Web Control Panel (:8787)
    Web {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8787)]
        port: u16,
        #[arg(long, default_value = "")]
        token: String,
    },
    /// Detect installed Roblox / clone / executor packages
    Detect {
        /// Sync detected packages into config.json automatically
        #[arg(long)]
        sync: bool,
        /// Optional default PlaceID or VIP link for newly added instances
        #[arg(long)]
        target: Option<String>,
    },
    /// Show live daemon status or local queue & system summary
    Status,
    /// Manage target PlaceID / VIP links
    Links {
        #[command(subcommand)]
        action: LinksAction,
    },
    /// Manage account cookie queue
    Cookies {
        #[command(subcommand)]
        action: CookiesAction,
    },
    /// Trigger rotation on an instance (or `all`) via IPC
    Rotate {
        #[arg(default_value = "all")]
        instance: String,
    },
    /// Trigger immediate rejoin on an instance (or `all`) via IPC
    Trigger {
        #[arg(default_value = "all")]
        instance: String,
    },
    /// Arrange running Roblox windows in freeform layout
    Tabs {
        #[arg(long, default_value = "left_to_right")]
        mode: String,
    },
    /// Optimize cloud phone animations, Doze whitelist & Roblox low-graphics FPS cap
    Optimize {
        #[arg(long, default_value_t = 15)]
        fps: u32,
        #[arg(long)]
        cloud_tune: bool,
    },
    /// Manage /storage/emulated/0/Download hot-folder sync & import
    Hub {
        #[command(subcommand)]
        action: HubAction,
    },
    /// Inspect native Roblox client log state for installed clones
    Logs {
        #[arg(long)]
        package: Option<String>,
    },
    /// Deploy heartbeat & anti-AFK Lua script to detected executor Autoexecute folders
    DeployLua {
        #[arg(long, default_value_t = 15)]
        fps: u32,
    },
    /// Display or update Blox Fruits config-change.json
    ChangeConfig {
        #[arg(long)]
        level: Option<u64>,
        #[arg(long)]
        beli: Option<u64>,
        #[arg(long)]
        fragment: Option<u64>,
        #[arg(long)]
        race: Option<String>,
    },
    /// Send a test embed to configured Discord webhook
    WebhookTest,
}

#[derive(Debug, Subcommand)]
pub enum DaemonAction {
    Start {
        #[arg(long)]
        web: bool,
    },
    Stop,
    Status,
}

#[derive(Debug, Subcommand)]
pub enum LinksAction {
    List,
    Set {
        #[arg(default_value = "all")]
        instance: String,
        target: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum CookiesAction {
    List,
    Add {
        /// File path containing cookie lines
        file: String,
    },
    Validate {
        /// Remove invalid/banned/expired cookies from queue and categorize into switched/
        #[arg(long)]
        clean: bool,
    },
    Export {
        #[arg(default_value = "/storage/emulated/0/Download/extracted_cookies.txt")]
        out: String,
    },
    Prune,
}

#[derive(Debug, Subcommand)]
pub enum HubAction {
    Status,
    Sync,
    Import {
        #[arg(long)]
        from: String,
    },
}
