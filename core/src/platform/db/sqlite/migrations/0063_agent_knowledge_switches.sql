-- Per-agent knowledge switches: each agent may override a hook switch. A
-- missing row falls back to the global value in agent_hook_switches.
CREATE TABLE IF NOT EXISTS agent_knowledge_switches (
  agent TEXT NOT NULL,
  name TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 1,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (agent, name)
);
