-- Explicit guidance levels; absent rows derive their default from installed hooks.
CREATE TABLE IF NOT EXISTS agent_levels (
  agent TEXT PRIMARY KEY,
  level TEXT NOT NULL CHECK (level IN ('off', 'context', 'spec')),
  updated_at TEXT NOT NULL
);
