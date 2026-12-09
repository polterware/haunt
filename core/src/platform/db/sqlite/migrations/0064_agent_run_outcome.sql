-- A delegated AgentRun remembers the card it worked on and, once it ends, what
-- Dispatch reports about it (status, agent, model, branch, diff size, cost,
-- time, and the agent's summary) as JSON.
ALTER TABLE agent_runs ADD COLUMN card_slug TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_runs ADD COLUMN outcome_json TEXT NOT NULL DEFAULT '';
