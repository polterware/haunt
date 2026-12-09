//! Agent setup detection and actions: the `polterware` command on PATH
//! (`~/.local/bin/polterware`), the `polter` skill across the skills folders
//! agents read, the Claude Code plugin, and each agent's SessionStart hook.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::command::env_value;
use super::plugin::{marketplace_dir, skill_file};
use super::{Error, Result};

pub const LINKED: &str = "linked";
pub const OTHER: &str = "other";
pub const MISSING: &str = "missing";
pub const CURRENT: &str = "current";
pub const OUTDATED: &str = "outdated";
pub const NOT_INSTALLED: &str = "not_installed";
pub const NO_CLAUDE: &str = "no_claude";
pub const DISABLED: &str = "disabled";

pub const SKILL_NAME: &str = "polter";

/// The agents that read the shared Agent Skills folder, `~/.agents/skills`.
pub const SHARED_READERS: [&str; 9] = [
    "codex", "cursor", "gemini", "opencode", "grok", "pi", "qwen", "kimi", "copilot",
];

/// The agents with a SessionStart hook, in the order Settings lists them.
pub const HOOK_AGENTS: [&str; 7] = [
    "claude", "codex", "cursor", "gemini", "qwen", "copilot", "grok",
];

/// Follows the binary in the hook command (`polterware hook`).
pub const HOOK_SUFFIX: &str = " hook";

/// Follows the binary and `HOOK_SUFFIX` for every agent but Claude Code.
pub const AGENT_FLAG: &str = " --agent ";

pub const SESSION_START: &str = "SessionStart";
pub const DEFAULT_TIMEOUT: u64 = 10;

/// The `polterware` command agents run: `linked` when it points at `binary`,
/// `other` when another file holds its place, `missing` otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cli {
    pub path: String,
    pub state: String,
    pub target: String,
    pub binary: String,
}

/// The `polter` skill in one skills folder: `current`, `outdated`, or `missing`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skill {
    pub dir: String,
    pub path: String,
    pub agents: Vec<String>,
    pub state: String,
    pub extra: bool,
}

/// The Polterware plugin in Claude Code and its local marketplace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaudePlugin {
    pub dir: String,
    pub state: String,
    pub version: String,
    pub embedded_version: String,
    pub enabled: bool,
    pub problem: String,
}

/// One agent's SessionStart hook in its own settings file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionHook {
    pub agent: String,
    pub on: bool,
    pub settings: String,
    pub command: String,
    pub current: bool,
}

/// The whole agent setup report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetupReport {
    pub cli: Cli,
    pub skills: Vec<Skill>,
    pub plugin: ClaudePlugin,
    pub hooks: Vec<SessionHook>,
    pub agents: Vec<String>,
    pub doctor: super::Report,
}

/// A skills folder and the agents that read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub dir: PathBuf,
    pub agents: Vec<String>,
    pub extra: bool,
}

impl Folder {
    fn new(dir: PathBuf, agents: &[&str], extra: bool) -> Self {
        Self {
            dir,
            agents: agents.iter().map(|a| (*a).to_string()).collect(),
            extra,
        }
    }

    pub fn skill_path(&self) -> PathBuf {
        skill_path(&self.dir)
    }
}

fn lossy(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn io_error(err: std::io::Error) -> Error {
    Error(err.to_string())
}

fn env_dir(key: &'static str) -> Option<PathBuf> {
    let value = env_value(key)?;
    if value.is_empty() {
        return None;
    }
    let dir = PathBuf::from(value);
    dir.is_absolute().then_some(dir)
}

pub(crate) fn claude_config_dir() -> Option<PathBuf> {
    let value = env_value("CLAUDE_CONFIG_DIR")?;
    (!value.is_empty()).then(|| PathBuf::from(value))
}

/// Claude Code's skills folder: `$CLAUDE_CONFIG_DIR/skills`, else `~/.claude/skills`.
pub fn claude_skill_dir(home: &Path) -> PathBuf {
    match claude_config_dir() {
        Some(ccd) => ccd.join("skills"),
        None => home.join(".claude").join("skills"),
    }
}

/// Where the `polterware` command is linked: `~/.local/bin/polterware`.
pub fn cli_path(home: &Path) -> PathBuf {
    home.join(".local").join("bin").join("haunt")
}

/// Resolves the `polterware` binary that `link_cli` and session hooks point at:
/// `POLTERWARE_BIN` when set, else the bundled `Contents/Resources/polterware`
/// or `/Applications/Haunt.app/Contents/Resources/polterware`, else this
/// executable.
pub fn command_binary() -> Result<PathBuf> {
    if let Some(bin) = env_value("POLTERWARE_BIN").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(bin));
    }
    let exe = std::env::current_exe()
        .map_err(|e| Error(format!("resolve polterware executable: {e}")))?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    if let Some(contents) = exe
        .parent()
        .filter(|d| d.ends_with("Contents/MacOS"))
        .and_then(Path::parent)
    {
        for name in ["haunt", "polterware"] {
            let bundled = contents.join("Resources").join(name);
            if bundled.is_file() {
                return Ok(fs::canonicalize(&bundled).unwrap_or(bundled));
            }
        }
    }
    if matches!(
        exe.file_name().and_then(|n| n.to_str()),
        Some("haunt" | "polterware")
    ) {
        return Ok(exe);
    }
    for path in [
        "/Applications/Haunt.app/Contents/Resources/haunt",
        "/Applications/Haunt.app/Contents/Resources/polterware",
        "/Applications/Polterware.app/Contents/Resources/haunt",
        "/Applications/Polterware.app/Contents/Resources/polterware",
    ] {
        let app_bundled = PathBuf::from(path);
        if app_bundled.is_file() {
            return Ok(app_bundled);
        }
    }
    Ok(exe)
}

/// Reports the setup for `binary`, the `polterware` executable agents should run.
pub fn read(home: &Path, binary: &str, state_dir: &Path) -> SetupReport {
    let doctor = super::doctor(&lossy(state_dir));
    let plugin = read_plugin(&doctor);
    let mut r = SetupReport {
        cli: read_cli(home, binary),
        plugin,
        doctor,
        ..SetupReport::default()
    };
    let mut seen = HashSet::new();
    let content = skill_file();
    for folder in folders(home) {
        if !seen.insert(folder.dir.clone()) {
            continue;
        }
        let path = folder.skill_path();
        let state = match fs::read(&path) {
            Ok(b) if b == content => CURRENT,
            Ok(_) => OUTDATED,
            Err(_) => MISSING,
        };
        if folder.extra && state == MISSING {
            continue;
        }
        r.skills.push(Skill {
            dir: lossy(&folder.dir),
            path: lossy(&path),
            agents: folder.agents,
            state: state.into(),
            extra: folder.extra,
        });
    }
    r.agents = present_agents(home);
    let enabled = is_session_hook_enabled(state_dir);
    for agent in HOOK_AGENTS {
        let Some(h) = agent_hook(home, agent) else {
            continue;
        };
        let command = h.registered();
        if command.is_empty() && !r.agents.iter().any(|a| a == agent) {
            continue;
        }
        r.hooks.push(SessionHook {
            agent: agent.into(),
            on: !command.is_empty() && enabled,
            settings: lossy(&h.path),
            current: !command.is_empty() && command == agent_hook_command(binary, agent),
            command,
        });
    }
    r
}

fn read_plugin(doctor: &super::Report) -> ClaudePlugin {
    let state = if doctor.claude_path.is_empty() {
        NO_CLAUDE
    } else if !doctor.plugin.installed {
        NOT_INSTALLED
    } else if doctor.plugin.version != doctor.embedded_ver {
        OUTDATED
    } else if !doctor.plugin.enabled {
        DISABLED
    } else {
        CURRENT
    };
    ClaudePlugin {
        dir: doctor.marketplace.clone(),
        state: state.into(),
        version: doctor.plugin.version.clone(),
        embedded_version: doctor.embedded_ver.clone(),
        enabled: doctor.plugin.enabled,
        problem: doctor.problem.clone(),
    }
}

/// The agents whose config folder is on this machine.
pub fn present_agents(home: &Path) -> Vec<String> {
    let config = env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    let claude = claude_config_dir().unwrap_or_else(|| home.join(".claude"));
    let codex = env_dir("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    let signs: [(&str, Vec<PathBuf>); 11] = [
        ("claude", vec![claude]),
        ("codex", vec![codex]),
        ("cursor", vec![home.join(".cursor")]),
        (
            "gemini",
            vec![
                home.join(".gemini/settings.json"),
                home.join(".gemini/oauth_creds.json"),
            ],
        ),
        ("antigravity", vec![home.join(".gemini/antigravity")]),
        (
            "opencode",
            vec![config.join("opencode"), home.join(".local/share/opencode")],
        ),
        ("grok", vec![home.join(".grok")]),
        ("pi", vec![home.join(".pi/agent")]),
        ("qwen", vec![home.join(".qwen")]),
        ("kimi", vec![home.join(".kimi-code"), home.join(".kimi")]),
        ("copilot", vec![home.join(".copilot")]),
    ];
    signs
        .into_iter()
        .filter(|(_, paths)| paths.iter().any(|p| fs::metadata(p).is_ok()))
        .map(|(agent, _)| agent.to_string())
        .collect()
}

fn read_cli(home: &Path, binary: &str) -> Cli {
    let path = cli_path(home);
    let mut c = Cli {
        path: lossy(&path),
        state: MISSING.into(),
        target: String::new(),
        binary: binary.to_string(),
    };
    let Ok(info) = fs::symlink_metadata(&path) else {
        return c;
    };
    c.state = OTHER.into();
    c.target = c.path.clone();
    if info.file_type().is_symlink()
        && let Ok(target) = fs::canonicalize(&path)
    {
        c.target = lossy(&target);
    }
    if same(Path::new(&c.target), Path::new(binary)) {
        c.state = LINKED.into();
    }
    c
}

fn same(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ra), Ok(rb)) => ra == rb,
        _ => false,
    }
}

/// Links the bundled CLI without replacing a user-managed installation.
pub fn auto_link_cli(home: &Path, executable: &Path, binary: &Path) -> Result<Option<PathBuf>> {
    if unstable_bundle_path(executable) || unstable_bundle_path(binary) {
        return Ok(None);
    }
    let Some(contents) = executable
        .parent()
        .filter(|p| p.ends_with("Contents/MacOS"))
        .and_then(Path::parent)
    else {
        return Ok(None);
    };
    let bundled = contents.join("Resources/polterware");
    if !is_bundle_cli(&bundled) || !same(&bundled, binary) {
        return Ok(None);
    }
    let path = cli_path(home);
    match fs::symlink_metadata(&path) {
        Ok(info) if info.file_type().is_symlink() => {
            if same(&path, binary) {
                return Ok(None);
            }
            match fs::canonicalize(&path) {
                Ok(target) if !is_bundle_cli(&target) => return Ok(None),
                Err(err) if err.kind() != ErrorKind::NotFound => return Err(io_error(err)),
                _ => {}
            }
        }
        Ok(_) => return Ok(None),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(io_error(err)),
    }
    fs::create_dir_all(parent_dir(&path)).map_err(io_error)?;
    // Each invocation owns its temporary link, even for concurrent launches.
    let temporary = loop {
        let name = format!(
            ".haunt.{}.{:016x}.tmp",
            std::process::id(),
            rand::random::<u64>()
        );
        let candidate = parent_dir(&path).join(name);
        match std::os::unix::fs::symlink(binary, &candidate) {
            Ok(()) => break candidate,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(io_error(err)),
        }
    };
    if let Err(err) = fs::rename(&temporary, &path) {
        let _ = fs::remove_file(&temporary);
        return Err(io_error(err));
    }
    Ok(Some(path))
}

fn unstable_bundle_path(path: &Path) -> bool {
    path.starts_with("/Volumes")
        || path.components().any(|part| {
            matches!(part, std::path::Component::Normal(name) if name == "target" || name == "AppTranslocation")
        })
}

fn is_bundle_cli(path: &Path) -> bool {
    path.ends_with("Contents/Resources/polterware")
        && path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .is_some_and(|p| p.extension().is_some_and(|e| e == "app"))
}

/// Points the `polterware` command at `binary`, replacing whatever held its
/// place: a link, or an older polterware copy. It refuses a folder.
pub fn link_cli(home: &Path, binary: &str) -> Result<PathBuf> {
    let path = cli_path(home);
    if let Ok(info) = fs::symlink_metadata(&path) {
        if info.is_dir() {
            return Err(Error(format!("{} is a folder", path.display())));
        }
        fs::remove_file(&path).map_err(io_error)?;
    }
    fs::create_dir_all(parent_dir(&path)).map_err(io_error)?;
    std::os::unix::fs::symlink(binary, &path).map_err(io_error)?;
    Ok(path)
}

/// The skills folders under `home`: the three Polterware installs into (the
/// shared one, Claude Code's, Antigravity's), then the agents' own folders.
pub fn folders(home: &Path) -> Vec<Folder> {
    let codex = env_dir("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    let config = env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    vec![
        Folder::new(home.join(".agents").join("skills"), &SHARED_READERS, false),
        Folder::new(claude_skill_dir(home), &["claude"], false),
        Folder::new(home.join(".gemini/config/skills"), &["antigravity"], false),
        Folder::new(home.join(".cursor").join("skills"), &["cursor"], true),
        Folder::new(codex.join("skills"), &["codex"], true),
        Folder::new(home.join(".gemini").join("skills"), &["gemini"], true),
        Folder::new(config.join("opencode").join("skills"), &["opencode"], true),
        Folder::new(home.join(".grok").join("skills"), &["grok"], true),
        Folder::new(home.join(".pi/agent/skills"), &["pi"], true),
        Folder::new(home.join(".qwen").join("skills"), &["qwen"], true),
        Folder::new(home.join(".kimi-code").join("skills"), &["kimi"], true),
        Folder::new(home.join(".copilot").join("skills"), &["copilot"], true),
    ]
}

/// The folder `key` names: a folder's path, or an agent, which means the
/// folder Polterware installs into for it (the shared one for most).
pub fn resolve_skill(home: &Path, key: &str) -> Option<Folder> {
    let key = key.trim();
    let all = folders(home);
    if let Some(folder) = all.iter().find(|f| f.dir.as_os_str() == key) {
        return Some(folder.clone());
    }
    all.into_iter()
        .find(|f| !f.extra && f.agents.iter().any(|a| a == key))
}

fn skill_folder(home: &Path, key: &str) -> Result<Folder> {
    resolve_skill(home, key)
        .ok_or_else(|| Error(format!("unknown agent or skills folder {:?}", key.trim())))
}

fn skill_path(dir: &Path) -> PathBuf {
    dir.join(SKILL_NAME).join("SKILL.md")
}

/// Reports whether the `polter` skill exists in `dir`.
pub fn is_skill_installed(dir: &Path) -> bool {
    fs::metadata(skill_path(dir)).is_ok()
}

/// Writes `SKILL.md` into `dir/polter/`. Refuses to overwrite an existing
/// skill unless `force` is set.
pub fn install_skill_dir(dir: &Path, force: bool) -> Result<PathBuf> {
    let path = skill_path(dir);
    if fs::metadata(&path).is_ok() && !force {
        return Err(Error(format!(
            "{} already exists (use --force)",
            path.display()
        )));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    write_file(&path, skill_file(), 0o644)?;
    Ok(path)
}

/// Removes the `polter` skill from `dir`: its `SKILL.md`, then its folder when
/// nothing else is in it. A `polter` link is removed itself, never what it
/// points at.
pub fn remove_skill_dir(dir: &Path) -> Result<Option<PathBuf>> {
    let folder = dir.join(SKILL_NAME);
    let info = match fs::symlink_metadata(&folder) {
        Ok(info) => info,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(e)),
    };
    if info.file_type().is_symlink() {
        fs::remove_file(&folder).map_err(io_error)?;
        return Ok(Some(folder));
    }
    let path = skill_path(dir);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(e)),
    }
    let _ = fs::remove_dir(&folder);
    Ok(Some(path))
}

/// Writes the current skill into the folder `key` names (a folder's path, or
/// an agent), or into the three Polterware installs into when it is empty,
/// over any older copy.
pub fn install_skill(home: &Path, key: &str) -> Result<Vec<PathBuf>> {
    if !key.trim().is_empty() {
        let folder = skill_folder(home, key)?;
        return Ok(vec![install_skill_dir(&folder.dir, true)?]);
    }
    let mut out = Vec::new();
    for folder in folders(home).into_iter().filter(|f| !f.extra) {
        out.push(install_skill_dir(&folder.dir, true)?);
    }
    Ok(out)
}

/// Removes the skill from the folder `key` names (a folder's path, or an
/// agent), or from every folder when it is empty.
pub fn remove_skill(home: &Path, key: &str) -> Result<Vec<PathBuf>> {
    let targets = if key.trim().is_empty() {
        folders(home)
    } else {
        vec![skill_folder(home, key)?]
    };
    let mut out = Vec::new();
    for folder in targets {
        out.extend(remove_skill_dir(&folder.dir)?);
    }
    Ok(out)
}

/// Installs or updates the Claude Code plugin in `db_dir`.
pub fn install_plugin(db_dir: &str) -> Result<PathBuf> {
    super::install_claude(db_dir)?;
    Ok(marketplace_dir(db_dir))
}

/// Removes the Claude Code plugin and deletes its local marketplace folder.
pub fn remove_plugin(db_dir: &str) -> Result<PathBuf> {
    super::uninstall_claude()?;
    let dir = marketplace_dir(db_dir);
    match fs::remove_dir_all(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(io_error(e)),
    }
    Ok(dir)
}

/// The path to the session hooks enabled flag file.
pub fn enabled_path(state_dir: &Path) -> PathBuf {
    state_dir.join("enabled")
}

/// Reports whether the session hooks enabled flag exists.
pub fn is_session_hook_enabled(state_dir: &Path) -> bool {
    fs::metadata(enabled_path(state_dir)).is_ok()
}

/// Creates or removes the session hooks enabled flag file.
pub fn set_session_hook_enabled(state_dir: &Path, enabled: bool) -> Result<()> {
    let p = enabled_path(state_dir);
    if enabled {
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir).map_err(io_error)?;
        }
        return write_file(&p, b"", 0o644);
    }
    match fs::remove_file(&p) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(io_error(e)),
        _ => Ok(()),
    }
}

/// Registers `agent`'s SessionStart hook for `binary` and sets the enabled
/// flag, or removes the hook, and the flag with the last one. An empty `agent`
/// is Claude Code.
pub fn set_hook(home: &Path, binary: &str, state_dir: &Path, agent: &str, on: bool) -> Result<()> {
    let agent = match agent.trim() {
        "" => "claude",
        agent => agent,
    };
    let Some(h) = agent_hook(home, agent) else {
        return Err(Error(format!(
            "{agent:?} has no session hook: use one of {}",
            HOOK_AGENTS.join(", ")
        )));
    };
    if on {
        set_session_hook_enabled(state_dir, true)?;
        return h.install(binary);
    }
    h.uninstall()?;
    let none_left = HOOK_AGENTS
        .iter()
        .filter_map(|a| agent_hook(home, a))
        .all(|h| h.registered().is_empty());
    if none_left {
        set_session_hook_enabled(state_dir, false)?;
    }
    Ok(())
}

/// How an agent's hooks file lists a command under `hooks.<event>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Groups, each with a `hooks` list of `{type, command, timeout}`.
    Grouped,
    /// `{command, timeout}` entries, under `version: 1` (Cursor).
    Flat,
    /// `{type, bash, timeoutSec}` entries, under `version: 1` (Copilot).
    Copilot,
}

impl Layout {
    fn command_key(self) -> &'static str {
        match self {
            Layout::Copilot => "bash",
            Layout::Grouped | Layout::Flat => "command",
        }
    }

    fn timeout_key(self) -> &'static str {
        match self {
            Layout::Copilot => "timeoutSec",
            Layout::Grouped | Layout::Flat => "timeout",
        }
    }

    fn versioned(self) -> bool {
        self != Layout::Grouped
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spec {
    layout: Layout,
    event: &'static str,
    matcher: Option<&'static str>,
    timeout: u64,
}

/// One agent's hook file: where it is, how it is written, and the unit of its
/// timeouts (seconds, or milliseconds for Gemini and Qwen).
struct Base {
    agent: &'static str,
    path: PathBuf,
    own_file: bool,
    layout: Layout,
    timeout_scale: u64,
}

/// One agent's hook for one switch: the file it lives in and how it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentHook {
    pub agent: &'static str,
    pub path: PathBuf,
    pub own_file: bool,
    sub: &'static str,
    spec: Spec,
}

/// The Claude settings path: `$CLAUDE_CONFIG_DIR/settings.json` if set, else
/// `<home>/.claude/settings.json`.
pub fn claude_settings_path(home: &Path) -> PathBuf {
    if let Some(ccd) = claude_config_dir() {
        return ccd.join("settings.json");
    }
    home.join(".claude").join("settings.json")
}

fn base(home: &Path, agent: &str) -> Option<Base> {
    let (agent, path, own_file, layout, timeout_scale) = match agent {
        "claude" => (
            "claude",
            claude_settings_path(home),
            false,
            Layout::Grouped,
            1,
        ),
        "codex" => {
            let dir = env_dir("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
            ("codex", dir.join("hooks.json"), false, Layout::Grouped, 1)
        }
        "cursor" => (
            "cursor",
            home.join(".cursor").join("hooks.json"),
            false,
            Layout::Flat,
            1,
        ),
        "gemini" => (
            "gemini",
            home.join(".gemini").join("settings.json"),
            false,
            Layout::Grouped,
            1000,
        ),
        "qwen" => (
            "qwen",
            home.join(".qwen").join("settings.json"),
            false,
            Layout::Grouped,
            1000,
        ),
        "copilot" => (
            "copilot",
            home.join(".copilot").join("hooks").join("polterware.json"),
            true,
            Layout::Copilot,
            1,
        ),
        "grok" => (
            "grok",
            home.join(".grok").join("hooks").join("polterware.json"),
            true,
            Layout::Grouped,
            1,
        ),
        _ => return None,
    };
    Some(Base {
        agent,
        path,
        own_file,
        layout,
        timeout_scale,
    })
}

/// The SessionStart hook for `agent` under `home`, or `None` for an agent
/// without SessionStart hooks.
pub fn agent_hook(home: &Path, agent: &str) -> Option<AgentHook> {
    agent_hook_for(home, agent, "status")
}

/// The hook of `agent` that carries `switch` under `home`, or `None` when the
/// agent's CLI has no event for it. `status` is the SessionStart hook.
pub fn agent_hook_for(home: &Path, agent: &str, switch: &str) -> Option<AgentHook> {
    let base = base(home, agent)?;
    let e = super::knowledge::event(base.agent, switch)?;
    Some(AgentHook {
        agent: base.agent,
        path: base.path,
        own_file: base.own_file,
        sub: e.sub,
        spec: Spec {
            layout: base.layout,
            event: e.event,
            matcher: e.matcher,
            timeout: DEFAULT_TIMEOUT * base.timeout_scale,
        },
    })
}

/// The full hook command string for `binary_path`.
pub fn hook_command(binary_path: &str) -> String {
    let binary_path = binary_path.trim();
    if binary_path.ends_with(HOOK_SUFFIX) {
        return binary_path.to_string();
    }
    shell_quote(binary_path) + HOOK_SUFFIX
}

/// The hook command `agent` runs for `binary_path`: `<binary> hook`, with
/// `--agent <agent>` for every agent but Claude Code.
pub fn agent_hook_command(binary_path: &str, agent: &str) -> String {
    agent_sub_command(binary_path, agent, "")
}

/// The command of `agent`'s hook for the `polterware hook <sub>` subcommand
/// (the empty one is the SessionStart status).
pub fn agent_sub_command(binary_path: &str, agent: &str, sub: &str) -> String {
    let mut command = hook_command(binary_path);
    if !sub.is_empty() {
        command = format!("{command} {sub}");
    }
    if agent == "claude" {
        return command;
    }
    format!("{command}{AGENT_FLAG}{agent}")
}

fn shell_quote(p: &str) -> String {
    const UNSAFE: &str = " \t\n\"'`$&;|<>()*?[]{}!\\#~";
    if !p.is_empty() && !p.chars().any(|c| UNSAFE.contains(c)) {
        return p.to_string();
    }
    format!("'{}'", p.replace('\'', r"'\''"))
}

/// The subcommands a hook command can run, besides the SessionStart status.
const HOOK_SUBS: [&str; 6] = [
    "stop",
    "lint",
    "context",
    "session-start",
    "session-end",
    "guard",
];

/// Reports whether `cmd` is recognized as our hook command: a `polterware`
/// binary followed by ` hook` (or ` hook status`, or another hook subcommand).
pub fn is_hook_command(cmd: &str) -> bool {
    hook_sub(cmd).is_some()
}

/// The `polterware hook` subcommand `cmd` runs when it is our hook command:
/// empty for the SessionStart status, else the subcommand.
fn hook_sub(cmd: &str) -> Option<&'static str> {
    let mut cmd = cmd.trim();
    if let Some((head, agent)) = cmd.rsplit_once(AGENT_FLAG)
        && !agent.is_empty()
        && agent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        cmd = head.trim_end();
    }
    let cmd = cmd.trim_matches('\'');
    let (bin, sub) = if let Some(bin) = cmd.strip_suffix(" hook status") {
        (bin, "")
    } else if let Some(bin) = cmd.strip_suffix(HOOK_SUFFIX) {
        (bin, "")
    } else {
        HOOK_SUBS.iter().find_map(|sub| {
            cmd.strip_suffix(&format!(" hook {sub}"))
                .map(|bin| (bin, *sub))
        })?
    };
    matches!(
        go_base(bin.trim_end_matches('\'')),
        "haunt" | "polterware" | "haunt-gpui"
    )
    .then_some(sub)
}

fn go_base(p: &str) -> &str {
    if p.is_empty() {
        return ".";
    }
    let p = p.trim_end_matches('/');
    if p.is_empty() {
        return "/";
    }
    match p.rfind('/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

impl AgentHook {
    /// The command of our hook in the agent's file, or `""` when it is not there.
    pub fn registered(&self) -> String {
        let Ok(root) = read_settings(&self.path) else {
            return String::new();
        };
        hook_commands(&root, self.spec.layout, self.spec.event)
            .find(|cmd| hook_sub(cmd) == Some(self.sub))
            .unwrap_or("")
            .to_string()
    }

    /// Adds or updates the hook for `binary_path`, keeping the rest of the file.
    pub fn install(&self, binary_path: &str) -> Result<()> {
        install_at(
            &self.path,
            &self.spec,
            self.sub,
            &agent_sub_command(binary_path, self.agent, self.sub),
        )
    }

    /// Removes the hook, keeping the rest of the file.
    pub fn uninstall(&self) -> Result<()> {
        uninstall_at(&self.path, &self.spec, self.sub, self.own_file)
    }
}

fn hook_commands<'a>(
    root: &'a Map<String, Value>,
    layout: Layout,
    event: &str,
) -> impl Iterator<Item = &'a str> {
    let list = root
        .get("hooks")
        .and_then(Value::as_object)
        .and_then(|h| h.get(event))
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let actions: Vec<&Map<String, Value>> = match layout {
        Layout::Grouped => list
            .filter_map(|g| g.as_object()?.get("hooks")?.as_array())
            .flatten()
            .filter_map(Value::as_object)
            .collect(),
        Layout::Flat | Layout::Copilot => list.filter_map(Value::as_object).collect(),
    };
    let key = layout.command_key();
    actions
        .into_iter()
        .map(move |a| a.get(key).and_then(Value::as_str).unwrap_or(""))
}

fn action_entry(spec: &Spec, command: &str) -> Value {
    let mut action = Map::new();
    if spec.layout != Layout::Flat {
        action.insert("type".into(), Value::String("command".into()));
    }
    // A flat entry carries its own matcher; a grouped one has it on the group.
    if let (Layout::Flat, Some(matcher)) = (spec.layout, spec.matcher) {
        action.insert("matcher".into(), Value::String(matcher.into()));
    }
    action.insert(
        spec.layout.command_key().into(),
        Value::String(command.into()),
    );
    action.insert(spec.layout.timeout_key().into(), Value::from(spec.timeout));
    Value::Object(action)
}

fn install_at(path: &Path, spec: &Spec, sub: &str, command: &str) -> Result<()> {
    let mut root = read_settings(path)?;
    let layout = spec.layout;
    if layout.versioned() && !root.contains_key("version") {
        root.insert("version".into(), Value::from(1));
    }
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks) = hooks.as_object_mut() else {
        return Err(Error(format!(
            "malformed settings {}: 'hooks' is not an object",
            path.display()
        )));
    };
    let event = spec.event;
    let list = hooks
        .entry(event)
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(list) = list.as_array_mut() else {
        return Err(Error(format!(
            "malformed settings {}: 'hooks.{event}' is not an array",
            path.display()
        )));
    };

    let (command_key, timeout_key) = (layout.command_key(), layout.timeout_key());
    let ours = |action: &Map<String, Value>| {
        hook_sub(
            action
                .get(command_key)
                .and_then(Value::as_str)
                .unwrap_or(""),
        ) == Some(sub)
    };
    let found = match layout {
        Layout::Grouped => list.iter().enumerate().find_map(|(g, group)| {
            let inner = group.get("hooks")?.as_array()?;
            let i = inner.iter().position(|h| h.as_object().is_some_and(ours))?;
            Some((Some(g), i))
        }),
        Layout::Flat | Layout::Copilot => list
            .iter()
            .position(|h| h.as_object().is_some_and(ours))
            .map(|i| (None, i)),
    };

    match found {
        Some((group, i)) => {
            let entry = match group {
                Some(g) => &mut list[g]["hooks"][i],
                None => &mut list[i],
            };
            let Some(a) = entry.as_object_mut() else {
                return Ok(());
            };
            let cmd = a.get(command_key).and_then(Value::as_str).unwrap_or("");
            let timeout = a.get(timeout_key).and_then(Value::as_u64);
            if cmd == command && timeout == Some(spec.timeout) {
                return Ok(());
            }
            a.insert(command_key.into(), Value::String(command.into()));
            a.insert(timeout_key.into(), Value::from(spec.timeout));
        }
        None => {
            let entry = action_entry(spec, command);
            if layout == Layout::Grouped {
                let mut group = Map::new();
                if let Some(matcher) = spec.matcher {
                    group.insert("matcher".into(), Value::String(matcher.into()));
                }
                group.insert("hooks".into(), Value::Array(vec![entry]));
                list.push(Value::Object(group));
            } else {
                list.push(entry);
            }
        }
    }

    write_settings_atomic(path, &root)
}

fn uninstall_at(path: &Path, spec: &Spec, sub: &str, own_file: bool) -> Result<()> {
    let mut root = read_settings(path)?;
    if root.is_empty() {
        return Ok(());
    }
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let event = spec.event;
    let Some(list) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
        return Ok(());
    };
    let command_key = spec.layout.command_key();
    let ours = |h: &Value| {
        h.as_object().is_some_and(|a| {
            hook_sub(a.get(command_key).and_then(Value::as_str).unwrap_or("")) == Some(sub)
        })
    };

    let mut modified = false;
    let mut kept = Vec::new();
    for mut g in std::mem::take(list) {
        if spec.layout != Layout::Grouped {
            if ours(&g) {
                modified = true;
            } else {
                kept.push(g);
            }
            continue;
        }
        let Some(inner) = g.get_mut("hooks").and_then(Value::as_array_mut) else {
            kept.push(g);
            continue;
        };
        let before = inner.len();
        inner.retain(|h| !ours(h));
        if inner.len() == before {
            kept.push(g);
            continue;
        }
        modified = true;
        if !inner.is_empty() {
            kept.push(g);
        }
    }
    if !modified {
        *list = kept;
        return Ok(());
    }

    if kept.is_empty() {
        hooks.remove(event);
        if hooks.is_empty() {
            root.remove("hooks");
        }
    } else {
        *list = kept;
    }

    if own_file && root.keys().all(|k| k == "version") {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(io_error(e)),
            _ => Ok(()),
        };
    }
    write_settings_atomic(path, &root)
}

fn read_settings(path: &Path) -> Result<Map<String, Value>> {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(io_error(e)),
    };
    if data.trim_ascii().is_empty() {
        return Ok(Map::new());
    }
    let first = serde_json::Deserializer::from_slice(&data)
        .into_iter::<Value>()
        .next();
    let reason = match first {
        Some(Ok(Value::Object(root))) => return Ok(root),
        Some(Ok(Value::Null)) | None => return Ok(Map::new()),
        Some(Ok(other)) => format!("unexpected JSON value {other}"),
        Some(Err(e)) => e.to_string(),
    };
    Err(Error(format!(
        "malformed settings {}: {reason}",
        path.display()
    )))
}

fn write_settings_atomic(path: &Path, root: &Map<String, Value>) -> Result<()> {
    let dir = parent_dir(path);
    fs::create_dir_all(dir).map_err(io_error)?;
    let sorted = crate::platform::json::sorted(&Value::Object(root.clone()));
    let mut b = serde_json::to_string_pretty(&sorted).map_err(|e| Error(e.to_string()))?;
    b.push('\n');

    let tmp_path = dir.join(format!(
        ".settings-{}-{}.json.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    write_file(&tmp_path, b.as_bytes(), 0o600)?;
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(io_error(e));
    }
    Ok(())
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

fn write_file(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(path)
        .map_err(io_error)?;
    f.write_all(data).map_err(io_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::providers::agentsetup::test_support::{EnvGuard, lock_env};

    struct Fixture {
        _lock: std::sync::MutexGuard<'static, ()>,
        _home_guard: EnvGuard,
        _path_guard: EnvGuard,
        _claude_guard: EnvGuard,
        _codex_guard: EnvGuard,
        _xdg_guard: EnvGuard,
        _home: tempfile::TempDir,
        _bin: tempfile::TempDir,
        home: PathBuf,
        binary: String,
        state: PathBuf,
    }

    fn fixture() -> Fixture {
        let lock = lock_env();
        let home = tempfile::tempdir().expect("temp home");
        let bin = tempfile::tempdir().expect("temp bin");
        let binary = bin.path().join("haunt");
        fs::write(&binary, "new").expect("write binary");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod binary");
        let claude = bin.path().join("claude");
        fs::write(&claude, "#!/bin/sh\necho '[]'\n").expect("write fake claude");
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).expect("chmod claude");
        let home_path = home.path().to_path_buf();
        let state = home_path.join("state");
        let home_guard = EnvGuard::set("HOME", &home_path);
        let path_guard = EnvGuard::set("PATH", bin.path());
        let claude_guard = EnvGuard::set("CLAUDE_CONFIG_DIR", "");
        let codex_guard = EnvGuard::set("CODEX_HOME", "");
        let xdg_guard = EnvGuard::set("XDG_CONFIG_HOME", "");
        Fixture {
            _lock: lock,
            _home_guard: home_guard,
            _path_guard: path_guard,
            _claude_guard: claude_guard,
            _codex_guard: codex_guard,
            _xdg_guard: xdg_guard,
            _home: home,
            _bin: bin,
            home: home_path,
            binary: binary.to_string_lossy().into_owned(),
            state,
        }
    }

    fn skill_state(r: &SetupReport, agent: &str) -> String {
        r.skills
            .iter()
            .find(|s| !s.extra && s.agents.iter().any(|a| a == agent))
            .map(|s| s.state.clone())
            .unwrap_or_default()
    }

    fn hook_of<'a>(r: &'a SetupReport, agent: &str) -> Option<&'a SessionHook> {
        r.hooks.iter().find(|h| h.agent == agent)
    }

    #[test]
    fn read_starts_missing() {
        let f = fixture();
        let r = read(&f.home, &f.binary, &f.state);
        assert!(
            r.cli.state == MISSING && r.hooks.is_empty() && r.agents.is_empty(),
            "report = {r:?}"
        );
        let dirs: Vec<&str> = r.skills.iter().map(|s| s.dir.as_str()).collect();
        let home = f.home.to_string_lossy();
        assert_eq!(
            dirs,
            [
                format!("{home}/.agents/skills"),
                format!("{home}/.claude/skills"),
                format!("{home}/.gemini/config/skills"),
            ],
            "the shared folder, Claude Code's, and Antigravity's"
        );
        for s in &r.skills {
            assert!(s.state == MISSING && !s.extra, "{s:?}");
        }
        assert_eq!(r.plugin.state, NOT_INSTALLED);
        assert_eq!(
            r.plugin.dir,
            marketplace_dir(&f.state.to_string_lossy()).to_string_lossy()
        );
    }

    #[test]
    fn link_cli_replaces_an_older_copy() {
        let f = fixture();
        let path = cli_path(&f.home);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "old").unwrap();
        assert_eq!(read(&f.home, &f.binary, &f.state).cli.state, OTHER);
        link_cli(&f.home, &f.binary).unwrap();
        assert_eq!(read(&f.home, &f.binary, &f.state).cli.state, LINKED);
    }

    #[test]
    fn auto_link_cli_respects_existing_installations() {
        let f = fixture();
        let contents = f.home.join("Haunt.app/Contents");
        let exe = contents.join("MacOS/Haunt");
        let binary = contents.join("Resources/polterware");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(&binary, "binary").unwrap();
        let path = cli_path(&f.home);
        assert_eq!(
            auto_link_cli(&f.home, &exe, &binary).unwrap(),
            Some(path.clone())
        );
        assert_eq!(read_cli(&f.home, binary.to_str().unwrap()).state, LINKED);
        assert_eq!(auto_link_cli(&f.home, &exe, &binary).unwrap(), None);

        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(f.home.join("missing"), &path).unwrap();
        assert_eq!(
            auto_link_cli(&f.home, &exe, &binary).unwrap(),
            Some(path.clone())
        );

        let old = f.home.join("Old.app/Contents/Resources/polterware");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "old").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&old, &path).unwrap();
        assert_eq!(
            auto_link_cli(&f.home, &exe, &binary).unwrap(),
            Some(path.clone())
        );
        assert!(same(&path, &binary));

        fs::remove_file(&path).unwrap();
        fs::write(&path, "user").unwrap();
        assert_eq!(auto_link_cli(&f.home, &exe, &binary).unwrap(), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), "user");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&f.binary, &path).unwrap();
        assert_eq!(auto_link_cli(&f.home, &exe, &binary).unwrap(), None);
        assert_eq!(fs::read_link(&path).unwrap(), PathBuf::from(&f.binary));
        fs::remove_file(&path).unwrap();
        assert_eq!(
            auto_link_cli(&f.home, Path::new(&f.binary), &binary).unwrap(),
            None
        );
        assert!(!path.exists());
    }

    #[test]
    fn auto_link_cli_skips_unstable_bundles() {
        let f = fixture();
        for prefix in ["target/release-bundle/1", "AppTranslocation/random/d"] {
            let contents = f.home.join(prefix).join("Haunt.app/Contents");
            let exe = contents.join("MacOS/Haunt");
            let binary = contents.join("Resources/polterware");
            fs::create_dir_all(binary.parent().unwrap()).unwrap();
            fs::write(&binary, "binary").unwrap();
            assert_eq!(auto_link_cli(&f.home, &exe, &binary).unwrap(), None);
            assert!(!cli_path(&f.home).exists());
        }
        assert!(unstable_bundle_path(Path::new(
            "/Volumes/Polterware/Haunt.app/Contents/MacOS/Haunt"
        )));
    }

    #[test]
    fn auto_link_cli_handles_concurrent_launches() {
        let f = fixture();
        let contents = f.home.join("Haunt.app/Contents");
        let exe = contents.join("MacOS/Haunt");
        let binary = contents.join("Resources/polterware");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(&binary, "binary").unwrap();
        let barrier = std::sync::Barrier::new(16);
        let home = &f.home;
        std::thread::scope(|scope| {
            for _ in 0..16 {
                scope.spawn(|| {
                    barrier.wait();
                    auto_link_cli(home, &exe, &binary).unwrap();
                });
            }
        });
        let path = cli_path(&f.home);
        assert!(same(&path, &binary));
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn guard_hook_installs_and_removes_for_supported_agents() {
        let home = tempfile::tempdir().unwrap();
        for agent in ["claude", "codex", "gemini", "qwen", "copilot", "grok"] {
            let hook = agent_hook_for(home.path(), agent, "guard").unwrap();
            hook.install("/usr/bin/polterware").unwrap();
            assert!(!hook.registered().is_empty(), "{agent}");
            hook.uninstall().unwrap();
            assert!(hook.registered().is_empty(), "{agent}");
        }
        assert!(agent_hook_for(home.path(), "cursor", "guard").is_none());
    }

    #[test]
    fn install_skill_overwrites_an_outdated_copy() {
        let f = fixture();
        let dir = resolve_skill(&f.home, "codex").unwrap().dir;
        assert_eq!(dir, f.home.join(".agents").join("skills"));
        fs::create_dir_all(dir.join(SKILL_NAME)).unwrap();
        fs::write(dir.join(SKILL_NAME).join("SKILL.md"), "old").unwrap();
        let r = read(&f.home, &f.binary, &f.state);
        assert!(
            skill_state(&r, "codex") == OUTDATED && skill_state(&r, "cursor") == OUTDATED,
            "codex and cursor share a folder: {:?}",
            r.skills
        );
        install_skill(&f.home, "codex").unwrap();
        let r = read(&f.home, &f.binary, &f.state);
        assert!(
            skill_state(&r, "grok") == CURRENT && skill_state(&r, "claude") == MISSING,
            "skills = {:?}",
            r.skills
        );
        assert!(
            install_skill(&f.home, "nope").is_err(),
            "an unknown agent must be refused"
        );
        install_skill(&f.home, "").unwrap();
        let r = read(&f.home, &f.binary, &f.state);
        assert!(
            r.skills.iter().all(|s| s.state == CURRENT),
            "{:?}",
            r.skills
        );
    }

    #[test]
    fn an_agents_own_folder_shows_only_while_it_holds_a_copy() {
        let f = fixture();
        let own = f.home.join(".cursor").join("skills");
        install_skill_dir(&own, false).unwrap();
        let r = read(&f.home, &f.binary, &f.state);
        let extra = r.skills.iter().find(|s| s.extra).expect("the second copy");
        assert!(
            extra.dir == own.to_string_lossy() && extra.agents == ["cursor"],
            "{extra:?}"
        );
        let removed = remove_skill(&f.home, &extra.dir).unwrap();
        assert_eq!(removed, [own.join(SKILL_NAME).join("SKILL.md")]);
        assert!(!own.join(SKILL_NAME).exists(), "its folder goes too");
        let r = read(&f.home, &f.binary, &f.state);
        assert!(r.skills.iter().all(|s| !s.extra), "{:?}", r.skills);
    }

    #[test]
    fn remove_skill_keeps_what_is_not_polterwares() {
        let f = fixture();
        let shared = f.home.join(".agents").join("skills");
        install_skill_dir(&shared, false).unwrap();
        fs::write(shared.join(SKILL_NAME).join("notes.md"), "mine").unwrap();
        remove_skill(&f.home, "codex").unwrap();
        assert!(
            shared.join(SKILL_NAME).join("notes.md").exists()
                && !shared.join(SKILL_NAME).join("SKILL.md").exists(),
            "only SKILL.md goes"
        );

        let claude = f.home.join(".claude").join("skills");
        fs::create_dir_all(&claude).unwrap();
        let target = f.home.join("elsewhere");
        install_skill_dir(&target, false).unwrap();
        std::os::unix::fs::symlink(target.join(SKILL_NAME), claude.join(SKILL_NAME)).unwrap();
        remove_skill(&f.home, "claude").unwrap();
        assert!(
            fs::symlink_metadata(claude.join(SKILL_NAME)).is_err(),
            "link removed"
        );
        assert!(is_skill_installed(&target), "the linked skill stays");
        assert!(
            remove_skill(&f.home, "claude").unwrap().is_empty(),
            "removing twice"
        );
    }

    #[test]
    fn set_hook_on_and_off() {
        let f = fixture();
        set_hook(&f.home, &f.binary, &f.state, "", true).unwrap();
        let r = read(&f.home, &f.binary, &f.state);
        let h = hook_of(&r, "claude").expect("a registered hook is listed");
        assert!(h.on && h.current, "hook on = {h:?}");
        set_hook(&f.home, &f.binary, &f.state, "claude", false).unwrap();
        let r = read(&f.home, &f.binary, &f.state);
        let h = hook_of(&r, "claude").expect("~/.claude is there now");
        assert!(!h.on && h.command.is_empty(), "hook off = {h:?}");
        assert!(
            set_hook(&f.home, &f.binary, &f.state, "pi", true).is_err(),
            "pi has no session hook"
        );
    }

    #[test]
    fn hooks_are_listed_for_the_agents_on_this_machine() {
        let f = fixture();
        fs::create_dir_all(f.home.join(".codex")).unwrap();
        fs::create_dir_all(f.home.join(".grok")).unwrap();
        let r = read(&f.home, &f.binary, &f.state);
        let agents: Vec<&str> = r.hooks.iter().map(|h| h.agent.as_str()).collect();
        assert_eq!(agents, ["codex", "grok"]);
        assert!(r.hooks.iter().all(|h| !h.on));
        assert_eq!(r.agents, ["codex", "grok"]);
    }

    #[test]
    fn knowledge_hooks_follow_each_agents_own_events_and_shape() {
        use crate::providers::agentsetup::{apply_knowledge, knowledge_supported};
        let f = fixture();
        let (home, bin, state) = (&f.home, f.binary.as_str(), &f.state);
        let json = |p: PathBuf| -> Value {
            serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
        };
        let cmd = |agent: &str, sub: &str| format!("{bin} hook {sub} --agent {agent}");
        let gemini = home.join(".gemini").join("settings.json");
        fs::create_dir_all(gemini.parent().unwrap()).unwrap();
        fs::write(&gemini, r#"{"general": {"vimMode": true}}"#).unwrap();

        for agent in HOOK_AGENTS {
            for switch in ["status", "stop", "lint", "context", "session"] {
                if knowledge_supported(agent, switch) {
                    apply_knowledge(home, bin, state, agent, switch, true).unwrap();
                }
            }
        }

        let codex = json(home.join(".codex/hooks.json"));
        assert_eq!(
            codex["hooks"]["Stop"][0]["hooks"][0]["command"],
            cmd("codex", "stop")
        );
        let post = codex["hooks"]["PostToolUse"].as_array().unwrap();
        assert_eq!(post.len(), 2, "lint and context are two groups: {post:?}");
        assert_eq!(post[0]["matcher"], "apply_patch|Edit|Write");
        assert_eq!(post[0]["hooks"][0]["command"], cmd("codex", "lint"));
        assert_eq!(post[1]["hooks"][0]["command"], cmd("codex", "context"));
        assert!(codex["hooks"].get("SessionEnd").is_none(), "Codex has none");

        let cursor = json(home.join(".cursor/hooks.json"));
        assert_eq!(cursor["version"], 1);
        assert_eq!(
            cursor["hooks"]["afterFileEdit"][0]["command"],
            cmd("cursor", "lint")
        );
        assert_eq!(cursor["hooks"]["postToolUse"][0]["matcher"], "Read|Write");
        assert_eq!(
            cursor["hooks"]["sessionEnd"][0]["command"],
            cmd("cursor", "session-end")
        );
        assert!(
            cursor["hooks"].get("stop").is_none(),
            "Cursor's stop only re-prompts"
        );

        let g = json(gemini.clone());
        assert_eq!(g["general"]["vimMode"], true);
        assert_eq!(
            g["hooks"]["AfterAgent"][0]["hooks"][0]["command"],
            cmd("gemini", "stop")
        );
        assert_eq!(g["hooks"]["AfterAgent"][0]["hooks"][0]["timeout"], 10000);
        assert_eq!(g["hooks"]["AfterTool"].as_array().unwrap().len(), 2);
        assert_eq!(
            g["hooks"]["SessionEnd"][0]["hooks"][0]["command"],
            cmd("gemini", "session-end")
        );

        let qwen = json(home.join(".qwen/settings.json"));
        assert_eq!(
            qwen["hooks"]["Stop"][0]["hooks"][0]["command"],
            cmd("qwen", "stop")
        );
        assert_eq!(
            qwen["hooks"]["PostToolUse"][1]["matcher"],
            "read_file|write_file|edit"
        );

        let copilot = home.join(".copilot/hooks/polterware.json");
        let cp = json(copilot.clone());
        assert_eq!(
            cp["hooks"]["sessionEnd"][0]["bash"],
            cmd("copilot", "session-end")
        );
        assert!(
            cp["hooks"].get("postToolUse").is_none(),
            "Copilot hooks have no matcher"
        );

        let grok = json(home.join(".grok/hooks/polterware.json"));
        assert_eq!(
            grok["hooks"]["Stop"][0]["hooks"][0]["command"],
            cmd("grok", "stop")
        );
        assert_eq!(
            grok["hooks"]["SessionEnd"][0]["hooks"][0]["command"],
            cmd("grok", "session-end")
        );

        let claude = home.join(".claude/settings.json");
        assert_eq!(
            json(claude)["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            format!("{bin} hook")
        );

        // Installing twice changes nothing; the session start hook is its own entry.
        apply_knowledge(home, bin, state, "codex", "lint", true).unwrap();
        assert_eq!(
            json(home.join(".codex/hooks.json"))["hooks"]["PostToolUse"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let hook = agent_hook_for(home, "codex", "stop").unwrap();
        assert_eq!(hook.registered(), cmd("codex", "stop"));
        assert_eq!(
            agent_hook(home, "codex").unwrap().registered(),
            format!("{bin} hook --agent codex")
        );

        // Off removes only that switch's entry.
        apply_knowledge(home, bin, state, "codex", "lint", false).unwrap();
        let codex = json(home.join(".codex/hooks.json"));
        let post = codex["hooks"]["PostToolUse"].as_array().unwrap();
        assert_eq!(post.len(), 1);
        assert_eq!(post[0]["hooks"][0]["command"], cmd("codex", "context"));
        assert!(
            agent_hook_for(home, "codex", "lint")
                .unwrap()
                .registered()
                .is_empty()
        );
        assert!(!agent_hook(home, "codex").unwrap().registered().is_empty());

        // An agent's own file goes with its last hook.
        apply_knowledge(home, bin, state, "copilot", "session", false).unwrap();
        assert!(copilot.exists(), "its SessionStart hook is still there");
        apply_knowledge(home, bin, state, "copilot", "status", false).unwrap();
        assert!(!copilot.exists());
        assert!(
            apply_knowledge(home, bin, state, "copilot", "lint", true).is_err(),
            "Copilot has no lint event"
        );
    }

    #[test]
    fn each_agent_gets_its_hook_in_its_own_shape() {
        let f = fixture();
        let (home, bin, state) = (&f.home, f.binary.as_str(), &f.state);
        let cursor = home.join(".cursor").join("hooks.json");
        fs::create_dir_all(cursor.parent().unwrap()).unwrap();
        fs::write(&cursor, "{\n  \"hooks\": {},\n  \"version\": 1\n}\n").unwrap();
        let gemini = home.join(".gemini").join("settings.json");
        fs::create_dir_all(gemini.parent().unwrap()).unwrap();
        fs::write(&gemini, r#"{"general": {"vimMode": true}}"#).unwrap();
        for agent in HOOK_AGENTS {
            set_hook(home, bin, state, agent, true).unwrap();
        }
        let json = |p: PathBuf| -> Value {
            serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
        };
        let cmd = |agent: &str| format!("{bin} hook --agent {agent}");

        let codex = json(home.join(".codex/hooks.json"));
        assert_eq!(
            codex["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            cmd("codex")
        );
        assert_eq!(codex["hooks"]["SessionStart"][0]["hooks"][0]["timeout"], 10);

        let c = json(cursor.clone());
        assert_eq!(c["version"], 1);
        assert_eq!(c["hooks"]["sessionStart"][0]["command"], cmd("cursor"));
        assert!(c["hooks"]["sessionStart"][0].get("type").is_none());

        let g = json(gemini.clone());
        assert_eq!(g["general"]["vimMode"], true);
        assert_eq!(
            g["hooks"]["SessionStart"][0]["hooks"][0]["timeout"], 10000,
            "milliseconds"
        );

        let copilot = home.join(".copilot/hooks/polterware.json");
        let cp = json(copilot.clone());
        assert_eq!(cp["version"], 1);
        assert_eq!(cp["hooks"]["sessionStart"][0]["bash"], cmd("copilot"));
        assert_eq!(cp["hooks"]["sessionStart"][0]["timeoutSec"], 10);

        let grok = home.join(".grok/hooks/polterware.json");
        assert_eq!(
            json(grok.clone())["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            cmd("grok")
        );

        let claude = json(home.join(".claude/settings.json"));
        assert_eq!(
            claude["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            format!("{bin} hook")
        );

        let r = read(home, bin, state);
        assert_eq!(r.hooks.len(), 7, "{:?}", r.hooks);
        assert!(r.hooks.iter().all(|h| h.on && h.current), "{:?}", r.hooks);

        for agent in ["claude", "codex", "cursor", "gemini", "qwen", "copilot"] {
            set_hook(home, bin, state, agent, false).unwrap();
            assert!(is_session_hook_enabled(state), "grok's is still on");
        }
        assert_eq!(json(cursor)["version"], 1);
        assert_eq!(json(gemini.clone())["general"]["vimMode"], true);
        assert!(json(gemini).get("hooks").is_none());
        assert!(!copilot.exists(), "Polterware's own file is removed");
        set_hook(home, bin, state, "grok", false).unwrap();
        assert!(!grok.exists());
        assert!(
            !is_session_hook_enabled(state),
            "the last hook takes the flag"
        );
    }
}
