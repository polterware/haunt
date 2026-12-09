-- A delegated AgentRun remembers the Dispatch conversation that started it
-- (its id and the title it shows) and the Dispatch run it belongs to, so
-- Activity can link back to the chat.
ALTER TABLE agent_runs ADD COLUMN conversation_id TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_runs ADD COLUMN conversation_title TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_runs ADD COLUMN dispatch_run_id TEXT NOT NULL DEFAULT '';
