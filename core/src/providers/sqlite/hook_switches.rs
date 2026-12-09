//! The per-hook switches, stored.
//!
//! The agent hooks a person can turn off. A hook with no row is on.

use std::collections::HashMap;

use rusqlite::params;
use time::OffsetDateTime;

use super::{Result, format_rfc3339};

impl super::Store {
    /// Returns the stored switches; a hook with no row is on.
    pub fn hook_switches(&self) -> Result<HashMap<String, bool>> {
        let mut stmt = self
            .db
            .prepare(r#"SELECT name, enabled FROM agent_hook_switches"#)?;
        let rows = stmt.query_map([], |row| {
            let name: String = row.get(0)?;
            let enabled: i64 = row.get(1)?;
            Ok((name, enabled != 0))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (name, enabled) = row?;
            out.insert(name, enabled);
        }
        Ok(out)
    }

    /// Returns each agent's own switches as `(agent, name)`; a pair with no row
    /// follows the global switch.
    pub fn agent_hook_switches(&self) -> Result<HashMap<(String, String), bool>> {
        let mut stmt = self
            .db
            .prepare(r#"SELECT agent, name, enabled FROM agent_knowledge_switches"#)?;
        let rows = stmt.query_map([], |row| {
            let agent: String = row.get(0)?;
            let name: String = row.get(1)?;
            let enabled: i64 = row.get(2)?;
            Ok(((agent, name), enabled != 0))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (key, enabled) = row?;
            out.insert(key, enabled);
        }
        Ok(out)
    }

    /// Turns one hook on or off for one agent.
    pub fn set_agent_hook_switch(&self, agent: &str, name: &str, enabled: bool) -> Result<()> {
        self.db.execute(
            r#"INSERT INTO agent_knowledge_switches(agent, name, enabled, updated_at) VALUES(?,?,?,?)
		 ON CONFLICT(agent, name) DO UPDATE SET enabled=excluded.enabled, updated_at=excluded.updated_at"#,
            params![
                agent,
                name,
                i64::from(enabled),
                format_rfc3339(OffsetDateTime::now_utc())
            ],
        )?;
        Ok(())
    }

    /// Explicit agent levels; missing entries derive from installed hooks.
    pub fn agent_levels(&self) -> Result<HashMap<String, String>> {
        let mut stmt = self.db.prepare("SELECT agent, level FROM agent_levels")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<std::result::Result<HashMap<_, _>, _>>()
            .map_err(Into::into)
    }

    pub fn set_agent_level(&self, agent: &str, level: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO agent_levels(agent, level, updated_at) VALUES(?,?,?) ON CONFLICT(agent) DO UPDATE SET level=excluded.level, updated_at=excluded.updated_at",
            params![agent, level, format_rfc3339(OffsetDateTime::now_utc())],
        )?;
        Ok(())
    }

    /// Turns one hook on or off.
    pub fn set_hook_switch(&self, name: &str, enabled: bool) -> Result<()> {
        let value = i64::from(enabled);
        self.db.execute(
            r#"INSERT INTO agent_hook_switches(name, enabled, updated_at) VALUES(?,?,?)
		 ON CONFLICT(name) DO UPDATE SET enabled=excluded.enabled, updated_at=excluded.updated_at"#,
            params![name, value, format_rfc3339(OffsetDateTime::now_utc())],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::providers::sqlite::test_support::TempStore;

    #[test]
    fn levels_persist_independently() {
        let holder = TempStore::new();
        let store = &holder.store;
        assert!(store.agent_levels().unwrap().is_empty());
        store.set_agent_level("codex", "spec").unwrap();
        store.set_agent_level("claude", "context").unwrap();
        store.set_agent_level("codex", "off").unwrap();
        let levels = store.agent_levels().unwrap();
        assert_eq!(levels.get("codex").map(String::as_str), Some("off"));
        assert_eq!(levels.get("claude").map(String::as_str), Some("context"));
        assert!(store.set_agent_level("codex", "invalid").is_err());
    }

    #[test]
    fn hook_switches_default_on_and_round_trip() {
        let holder = TempStore::new();
        let store = &holder.store;
        let switches = store.hook_switches().expect("switches");
        assert!(
            switches.is_empty(),
            "a fresh store must have no rows (hooks default on): {switches:?}"
        );
        store.set_hook_switch("session-start", false).expect("off");
        store.set_hook_switch("stop", true).expect("on");
        // Updating an existing switch must not create a second row.
        store.set_hook_switch("session-start", true).expect("on");
        store.set_hook_switch("session-start", false).expect("off");
        let switches = store.hook_switches().expect("switches");
        assert_eq!(switches.len(), 2, "switches = {switches:?}");
        assert_eq!(switches.get("session-start"), Some(&false));
        assert_eq!(switches.get("stop"), Some(&true));
    }

    #[test]
    fn agent_switches_are_kept_apart_from_the_global_ones() {
        let holder = TempStore::new();
        let store = &holder.store;
        assert!(store.agent_hook_switches().expect("switches").is_empty());
        store
            .set_agent_hook_switch("codex", "stop", false)
            .expect("off");
        store
            .set_agent_hook_switch("codex", "stop", true)
            .expect("on");
        store
            .set_agent_hook_switch("codex", "stop", false)
            .expect("off");
        store
            .set_agent_hook_switch("gemini", "stop", true)
            .expect("on");
        let switches = store.agent_hook_switches().expect("switches");
        assert_eq!(switches.len(), 2, "switches = {switches:?}");
        assert_eq!(
            switches.get(&("codex".to_string(), "stop".to_string())),
            Some(&false)
        );
        assert!(store.hook_switches().expect("global").is_empty());
    }
}
