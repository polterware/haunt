//! Agent runs, their steps, and the change log, stored.
//!
//! AgentRuns: their headers, the ordered steps that reconstruct a run, and the
//! justified change history (B9) the Unified Change History reads.

use std::collections::{BTreeMap, HashMap};
use std::result::Result as StdResult;

use rusqlite::Row;
use rusqlite::params;
use rusqlite::params_from_iter;
use rusqlite::types::Value;
use time::OffsetDateTime;

use crate::domains::agentrun;

use super::*;

impl super::Store {
    /// Inserts a run, filling in its id, creation time, status, and actor kind.
    pub fn create_agent_run(&self, mut run: agentrun::Run) -> Result<()> {
        if run.id.is_empty() {
            run.id = agentrun::new_run_id();
        }
        if run.created_at == OffsetDateTime::UNIX_EPOCH {
            run.created_at = OffsetDateTime::now_utc();
        }
        if run.status.is_empty() {
            run.status = agentrun::STATUS_OPEN.to_string();
        }
        if run.actor_kind.is_empty() {
            run.actor_kind = agentrun::ACTOR_KIND_AGENT.to_string();
        }
        let completed = run.completed_at.map(format_rfc3339);
        self.db.execute(
            r#"INSERT INTO agent_runs(id,project_id,task,agent_label,actor_kind,status,created_at,completed_at,card_slug,outcome_json,conversation_id,conversation_title,dispatch_run_id)
		 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)"#,
            params![
                &run.id,
                &run.project_id,
                &run.task,
                &run.agent_label,
                &run.actor_kind,
                &run.status,
                format_rfc3339(run.created_at),
                completed,
                &run.card_slug,
                outcome_json(&run),
                &run.conversation_id,
                &run.conversation_title,
                &run.dispatch_run_id,
            ],
        )?;
        Ok(())
    }

    pub fn get_agent_run(&self, id: &str) -> Result<agentrun::Run> {
        let found = self.db.query_row(
            r#"SELECT id,project_id,task,agent_label,actor_kind,status,created_at,completed_at,card_slug,outcome_json,conversation_id,conversation_title,dispatch_run_id
		 FROM agent_runs WHERE id=?"#,
            params![id],
            scan_run,
        );
        match found {
            Ok(run) => Ok(run),
            Err(rusqlite::Error::QueryReturnedNoRows) => Err(agentrun::Error::UnknownRun.into()),
            Err(err) => Err(err.into()),
        }
    }

    pub fn update_agent_run(&self, run: agentrun::Run) -> Result<()> {
        let completed = run.completed_at.map(format_rfc3339);
        let updated = self.db.execute(
            r#"UPDATE agent_runs SET task=?, agent_label=?, actor_kind=?, status=?, completed_at=?, card_slug=?, outcome_json=?, conversation_id=?, conversation_title=?, dispatch_run_id=? WHERE id=?"#,
            params![
                &run.task,
                &run.agent_label,
                &run.actor_kind,
                &run.status,
                completed,
                &run.card_slug,
                outcome_json(&run),
                &run.conversation_id,
                &run.conversation_title,
                &run.dispatch_run_id,
                &run.id,
            ],
        )?;
        if updated == 0 {
            return Err(agentrun::Error::UnknownRun.into());
        }
        Ok(())
    }

    pub fn append_agent_run_step(&self, mut step: agentrun::Step) -> Result<()> {
        if step.id.is_empty() {
            step.id = agentrun::new_step_id();
        }
        if step.created_at == OffsetDateTime::UNIX_EPOCH {
            step.created_at = OffsetDateTime::now_utc();
        }
        if step.payload_json.is_empty() {
            step.payload_json = "{}".to_string();
        }
        self.db.execute(
            r#"INSERT INTO agent_run_steps(id,agent_run_id,kind,summary,payload_json,created_at)
		 VALUES(?,?,?,?,?,?)"#,
            params![
                &step.id,
                &step.agent_run_id,
                &step.kind,
                &step.summary,
                &step.payload_json,
                format_rfc3339_nano(step.created_at),
            ],
        )?;
        Ok(())
    }

    pub fn list_agent_run_steps(&self, run_id: &str) -> Result<Vec<agentrun::Step>> {
        let mut stmt = self.db.prepare(
            r#"SELECT id,agent_run_id,kind,summary,payload_json,created_at
		 FROM agent_run_steps WHERE agent_run_id=? ORDER BY created_at ASC, rowid ASC"#,
        )?;
        let mut rows = stmt.query(params![run_id])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(agentrun::Step {
                id: row.get(0)?,
                agent_run_id: row.get(1)?,
                kind: row.get(2)?,
                summary: row.get(3)?,
                payload_json: row.get(4)?,
                created_at: parse_agent_run_time(&row.get::<_, String>(5)?),
            });
        }
        Ok(out)
    }

    pub fn get_agent_run_record(&self, id: &str) -> Result<agentrun::Record> {
        let run = self.get_agent_run(id)?;
        let steps = self.list_agent_run_steps(id)?;
        Ok(agentrun::Record { run, steps })
    }

    pub fn list_agent_runs(&self, project_id: &str, limit: i64) -> Result<Vec<agentrun::Run>> {
        let limit = if limit <= 0 || limit > 200 { 50 } else { limit };
        let mut stmt = self.db.prepare(
            r#"SELECT id,project_id,task,agent_label,actor_kind,status,created_at,completed_at,card_slug,outcome_json,conversation_id,conversation_title,dispatch_run_id
		 FROM agent_runs WHERE project_id=? ORDER BY created_at DESC LIMIT ?"#,
        )?;
        let mut rows = stmt.query(params![project_id, limit])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(scan_run(row)?);
        }
        Ok(out)
    }

    /// Returns change steps for a project, newest first, with an optional actor
    /// filter.
    pub fn list_changes(
        &self,
        project_id: &str,
        actor_kind: &str,
        limit: i64,
    ) -> Result<Vec<ChangeRow>> {
        self.query_changes(project_id, actor_kind, "", change_limit(limit))
    }

    /// Returns every change step for a project, newest first.
    pub fn list_all_changes(&self, project_id: &str, actor_kind: &str) -> Result<Vec<ChangeRow>> {
        self.query_changes(project_id, actor_kind, "", 0)
    }

    /// Returns the change steps that name `subject_id` among their subjects,
    /// newest first: the history of one card, Rule, doc, or node.
    pub fn list_subject_changes(
        &self,
        project_id: &str,
        actor_kind: &str,
        subject_id: &str,
        limit: i64,
    ) -> Result<Vec<ChangeRow>> {
        self.query_changes(project_id, actor_kind, subject_id, change_limit(limit))
    }

    fn query_changes(
        &self,
        project_id: &str,
        actor_kind: &str,
        subject_id: &str,
        limit: i64,
    ) -> Result<Vec<ChangeRow>> {
        let mut query = String::from(
            r#"
		SELECT s.id, s.agent_run_id, r.project_id, r.actor_kind, r.agent_label, r.status, r.task,
		       s.summary, s.payload_json, s.created_at, r.conversation_id, r.conversation_title
		FROM agent_run_steps s
		INNER JOIN agent_runs r ON r.id = s.agent_run_id
		WHERE r.project_id = ? AND s.kind = 'change'"#,
        );
        let mut args: Vec<Value> = vec![Value::Text(project_id.to_string())];
        for pattern in HISTORY_HIDDEN_TOOLS {
            query.push_str(" AND COALESCE(json_extract(s.payload_json, '$.tool'), '') NOT LIKE ?");
            args.push(Value::Text(pattern.to_string()));
        }
        if !actor_kind.is_empty() {
            query.push_str(" AND r.actor_kind = ?");
            args.push(Value::Text(actor_kind.to_string()));
        }
        if !subject_id.is_empty() {
            query.push_str(
                " AND EXISTS (SELECT 1 FROM json_each(s.payload_json, '$.subject_ids') WHERE value = ?)",
            );
            args.push(Value::Text(subject_id.to_string()));
        }
        query.push_str(" ORDER BY s.created_at DESC, s.rowid DESC");
        if limit > 0 {
            query.push_str(" LIMIT ?");
            args.push(Value::Integer(limit));
        }

        let mut stmt = self.db.prepare(&query)?;
        let mut rows = stmt.query(params_from_iter(args))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let mut actor_kind: String = row.get(3)?;
            if actor_kind.is_empty() {
                actor_kind = agentrun::ACTOR_KIND_AGENT.to_string();
            }
            out.push(ChangeRow {
                step_id: row.get(0)?,
                agent_run_id: row.get(1)?,
                project_id: row.get(2)?,
                actor_kind,
                agent_label: row.get(4)?,
                run_status: row.get(5)?,
                run_task: row.get(6)?,
                summary: row.get(7)?,
                payload_json: row.get(8)?,
                created_at: parse_agent_run_time(&row.get::<_, String>(9)?),
                conversation_id: row.get(10)?,
                conversation_title: row.get(11)?,
            });
        }
        Ok(out)
    }

    /// Loads the run, ensures it is open, and appends the step `build` returns.
    pub fn append_agent_run_step_if_open(
        &self,
        run_id: &str,
        build: impl FnOnce(&agentrun::Run) -> StdResult<agentrun::Step, agentrun::Error>,
    ) -> Result<()> {
        let run = self.get_agent_run(run_id)?;
        agentrun::can_append(&run)?;
        let step = build(&run)?;
        self.append_agent_run_step(step)
    }

    /// Returns the distinct records a Dispatch conversation's runs touched: the
    /// `change_ops` rows whose run carries the conversation, plus the doc ids the
    /// runs' change steps name (docs have no `change_ops` rows).
    pub fn list_conversation_records(
        &self,
        conversation_id: &str,
    ) -> Result<Vec<ConversationRecord>> {
        let mut touched: HashMap<String, (String, OffsetDateTime)> = HashMap::new();
        self.each_row(
            r#"SELECT c.entity_id, c.project_id, c.created_at
		FROM change_ops c
		INNER JOIN agent_runs r ON r.id = c.agent_run_id
		WHERE r.conversation_id = ?"#,
            params![conversation_id],
            |row| {
                let id: String = row.get(0)?;
                let project: String = row.get(1)?;
                let at = parse_agent_run_time(&row.get::<_, String>(2)?);
                note_touch(&mut touched, id, project, at);
                Ok(())
            },
        )?;
        self.each_row(
            r#"SELECT s.payload_json, r.project_id, s.created_at
		FROM agent_run_steps s
		INNER JOIN agent_runs r ON r.id = s.agent_run_id
		WHERE r.conversation_id = ? AND s.kind = 'change'"#,
            params![conversation_id],
            |row| {
                let payload: String = row.get(0)?;
                let project: String = row.get(1)?;
                let at = parse_agent_run_time(&row.get::<_, String>(2)?);
                let Ok(value) = serde_json::from_str::<serde_json::Value>(&payload) else {
                    return Ok(());
                };
                let Some(subjects) = value.get("subject_ids").and_then(|value| value.as_array())
                else {
                    return Ok(());
                };
                for subject in subjects {
                    if let Some(id) = subject.as_str()
                        && !id.is_empty()
                    {
                        note_touch(&mut touched, id.to_string(), project.clone(), at);
                    }
                }
                Ok(())
            },
        )?;
        let mut records: Vec<ConversationRecord> = Vec::new();
        for (id, (project_id, last_touched_at)) in touched {
            if let Some(record) = self.conversation_record(&id, &project_id, last_touched_at)? {
                records.push(record);
            }
        }
        records.sort_by(|a, b| {
            b.last_touched_at
                .cmp(&a.last_touched_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(records)
    }

    /// Resolves one id to the record it names, or none when the id is not a
    /// card, milestone, canvas, doc, Rule, or Structure node.
    fn conversation_record(
        &self,
        id: &str,
        project_id: &str,
        last_touched_at: OffsetDateTime,
    ) -> Result<Option<ConversationRecord>> {
        let mut record = ConversationRecord {
            id: id.to_string(),
            project_id: project_id.to_string(),
            last_touched_at,
            ..ConversationRecord::default()
        };
        let found = self.db.query_row(
            "SELECT slug,title,status FROM work_cards WHERE id=? AND project_id=?",
            params![id, project_id],
            |row| {
                Ok((
                    "card".to_string(),
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)? == "removed",
                    false,
                ))
            },
        );
        if let Ok((kind, slug, title, removed, archived)) = found {
            record.kind = kind;
            record.slug = slug;
            record.title = title;
            record.removed = removed;
            record.archived = archived;
            return Ok(Some(record));
        }
        let found = self.db.query_row(
            "SELECT slug,name,archived_at<>'' FROM milestones WHERE id=? AND project_id=?",
            params![id, project_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        );
        if let Ok((slug, title, archived)) = found {
            record.kind = "milestone".to_string();
            record.slug = slug;
            record.title = title;
            record.archived = archived;
            return Ok(Some(record));
        }
        let found = self.db.query_row(
            "SELECT name,archived_at<>'' FROM canvases WHERE id=? AND project_id=?",
            params![id, project_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        );
        if let Ok((title, archived)) = found {
            record.kind = "canvas".to_string();
            record.title = title;
            record.archived = archived;
            return Ok(Some(record));
        }
        let found = self.db.query_row(
            "SELECT title,archived_at<>'' FROM knowledge_items WHERE id=? AND project_id=? AND kind='doc'",
            params![id, project_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, bool>(1)?,
                ))
            },
        );
        if let Ok((title, archived)) = found {
            record.kind = "doc".to_string();
            record.title = title;
            record.archived = archived;
            return Ok(Some(record));
        }
        let found = self.db.query_row(
            "SELECT COALESCE(slug,''),statement,status FROM rules WHERE id=? AND project_id=?",
            params![id, project_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        );
        if let Ok((slug, title, status)) = found {
            record.kind = "rule".to_string();
            record.slug = slug;
            record.title = title;
            record.removed = status == "removed";
            return Ok(Some(record));
        }
        let found = self.db.query_row(
            "SELECT slug,path,title,status FROM structure_nodes WHERE id=? AND project_id=?",
            params![id, project_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        );
        if let Ok((slug, path, title, status)) = found {
            record.kind = "node".to_string();
            record.slug = if slug.is_empty() { path } else { slug };
            record.title = title;
            record.removed = status == "removed";
            return Ok(Some(record));
        }
        Ok(None)
    }

    /// Returns the Dispatch conversations whose runs touched one record, newest
    /// first. Docs are resolved from the runs' change steps, other records from
    /// `change_ops`.
    pub fn list_record_conversations(
        &self,
        project_id: &str,
        kind: &str,
        id: &str,
    ) -> Result<Vec<RecordConversation>> {
        let entity = match kind {
            "card" => "card",
            "milestone" => "milestone",
            "canvas" => "canvas",
            "doc" => "doc",
            "rule" => "rule",
            "node" | "structure" => "node",
            other => {
                return Err(Error::message(format!("unknown record kind {other:?}")));
            }
        };
        let mut rows: Vec<RecordConversation> = Vec::new();
        // Every audited write names its record among the change step's subjects,
        // which covers a card whose task changed (no `change_ops` card row).
        self.each_row(
            r#"SELECT r.conversation_id, r.conversation_title, r.dispatch_run_id, s.created_at
		FROM agent_run_steps s
		INNER JOIN agent_runs r ON r.id = s.agent_run_id
		WHERE r.project_id = ? AND r.conversation_id <> '' AND s.kind = 'change'
		  AND EXISTS (SELECT 1 FROM json_each(s.payload_json, '$.subject_ids') WHERE value = ?)"#,
            params![project_id, id],
            |row| {
                rows.push(RecordConversation {
                    conversation_id: row.get(0)?,
                    conversation_title: row.get(1)?,
                    dispatch_run_id: row.get(2)?,
                    last_touched_at: parse_agent_run_time(&row.get::<_, String>(3)?),
                });
                Ok(())
            },
        )?;
        // Structure node writes carry no subject, so their `change_ops` rows are
        // read too (and any other entity's, which dedupe below).
        if entity != "doc" {
            self.each_row(
                r#"SELECT r.conversation_id, r.conversation_title, r.dispatch_run_id, c.created_at
			FROM change_ops c
			INNER JOIN agent_runs r ON r.id = c.agent_run_id
			WHERE c.project_id = ? AND c.entity = ? AND c.entity_id = ? AND r.conversation_id <> ''"#,
                params![project_id, entity, id],
                |row| {
                    rows.push(RecordConversation {
                        conversation_id: row.get(0)?,
                        conversation_title: row.get(1)?,
                        dispatch_run_id: row.get(2)?,
                        last_touched_at: parse_agent_run_time(&row.get::<_, String>(3)?),
                    });
                    Ok(())
                },
            )?;
        }
        // One entry per conversation: its latest touch, and the first title it
        // was given if the newest run carries none.
        let mut by_conversation: BTreeMap<String, RecordConversation> = BTreeMap::new();
        for row in rows {
            match by_conversation.get_mut(&row.conversation_id) {
                Some(existing) => {
                    if row.last_touched_at > existing.last_touched_at {
                        let title = if existing.conversation_title.is_empty() {
                            row.conversation_title.clone()
                        } else {
                            existing.conversation_title.clone()
                        };
                        *existing = row;
                        existing.conversation_title = title;
                    } else if existing.conversation_title.is_empty()
                        && !row.conversation_title.is_empty()
                    {
                        existing.conversation_title = row.conversation_title;
                    }
                }
                None => {
                    by_conversation.insert(row.conversation_id.clone(), row);
                }
            }
        }
        let mut conversations: Vec<RecordConversation> = by_conversation.into_values().collect();
        conversations.sort_by(|a, b| {
            b.last_touched_at
                .cmp(&a.last_touched_at)
                .then_with(|| a.conversation_id.cmp(&b.conversation_id))
        });
        Ok(conversations)
    }
}

/// Keeps the latest touch of one id: its project and timestamp.
fn note_touch(
    touched: &mut HashMap<String, (String, OffsetDateTime)>,
    id: String,
    project_id: String,
    at: OffsetDateTime,
) {
    match touched.get_mut(&id) {
        Some((project, latest)) => {
            if at > *latest {
                *latest = at;
                *project = project_id;
            }
        }
        None => {
            touched.insert(id, (project_id, at));
        }
    }
}

/// One record a Dispatch conversation's runs touched.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversationRecord {
    pub kind: String,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub project_id: String,
    pub archived: bool,
    pub removed: bool,
    pub last_touched_at: OffsetDateTime,
}

impl Default for ConversationRecord {
    fn default() -> Self {
        Self {
            kind: String::new(),
            id: String::new(),
            slug: String::new(),
            title: String::new(),
            project_id: String::new(),
            archived: false,
            removed: false,
            last_touched_at: OffsetDateTime::UNIX_EPOCH,
        }
    }
}

/// One Dispatch conversation whose runs touched a record.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordConversation {
    pub conversation_id: String,
    pub conversation_title: String,
    pub dispatch_run_id: String,
    pub last_touched_at: OffsetDateTime,
}

impl Default for RecordConversation {
    fn default() -> Self {
        Self {
            conversation_id: String::new(),
            conversation_title: String::new(),
            dispatch_run_id: String::new(),
            last_touched_at: OffsetDateTime::UNIX_EPOCH,
        }
    }
}

/// One justified mutation for Unified Change History (B9).
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeRow {
    pub step_id: String,
    pub agent_run_id: String,
    pub project_id: String,
    pub actor_kind: String,
    pub agent_label: String,
    pub run_status: String,
    pub run_task: String,
    pub summary: String,
    pub payload_json: String,
    pub created_at: OffsetDateTime,
    /// The Dispatch conversation the run belongs to; empty outside Dispatch.
    pub conversation_id: String,
    pub conversation_title: String,
}

/// Clamps a history page size. Non-positive and oversized limits fall back to
/// 50, matching [`super::Store::list_changes`].
pub fn change_limit(limit: i64) -> i64 {
    if limit <= 0 || limit > 200 {
        return 50;
    }
    limit
}

/// Write tools whose change steps stay audited (`change_ops` keep the run) but
/// are left out of the history: canvas edits are workspace layout, not project
/// truth, and every autosave would add a row.
const HISTORY_HIDDEN_TOOLS: [&str; 1] = ["desktop.canvas.%"];

/// The outcome a run stores, empty when Dispatch reported none.
fn outcome_json(run: &agentrun::Run) -> String {
    run.outcome
        .as_ref()
        .filter(|outcome| !outcome.is_empty())
        .and_then(|outcome| serde_json::to_string(outcome).ok())
        .unwrap_or_default()
}

/// Reads a run row in `SELECT id,project_id,task,agent_label,actor_kind,status,
/// created_at,completed_at,card_slug,outcome_json,conversation_id,
/// conversation_title,dispatch_run_id` order, defaulting an empty actor kind
/// to agent.
fn scan_run(row: &Row<'_>) -> rusqlite::Result<agentrun::Run> {
    let created: String = row.get(6)?;
    let completed: Option<String> = row.get(7)?;
    let mut actor_kind: String = row.get(4)?;
    if actor_kind.is_empty() {
        actor_kind = agentrun::ACTOR_KIND_AGENT.to_string();
    }
    Ok(agentrun::Run {
        id: row.get(0)?,
        project_id: row.get(1)?,
        task: row.get(2)?,
        agent_label: row.get(3)?,
        actor_kind,
        status: row.get(5)?,
        created_at: parse_rfc3339(&created),
        completed_at: parse_optional_rfc3339(&completed.unwrap_or_default()),
        card_slug: row.get(8)?,
        outcome: serde_json::from_str::<agentrun::Outcome>(&row.get::<_, String>(9)?).ok(),
        conversation_id: row.get(10)?,
        conversation_title: row.get(11)?,
        dispatch_run_id: row.get(12)?,
    })
}

/// Reads a step's stamp: an empty value is Go's zero time, which the port
/// keeps as the Unix epoch.
fn parse_agent_run_time(value: &str) -> OffsetDateTime {
    if value.is_empty() {
        return OffsetDateTime::UNIX_EPOCH;
    }
    parse_rfc3339(value)
}

#[cfg(test)]
mod tests {
    use crate::providers::sqlite::test_support::{TempStore, save_project};

    use super::*;

    fn now() -> OffsetDateTime {
        OffsetDateTime::now_utc()
            .replace_nanosecond(0)
            .expect("second precision")
    }

    #[test]
    fn agent_run_lifecycle() {
        let holder = TempStore::new();
        let store = &holder.store;
        let at = now();
        save_project(store, "proj-a", at);

        let run = agentrun::start("proj-a", "Ship the build", "codex", Some(at)).expect("start");
        store.create_agent_run(run.clone()).expect("create");

        let got = store.get_agent_run(&run.id).expect("get");
        assert_eq!(got.status, agentrun::STATUS_OPEN);
        assert_eq!(got.task, "Ship the build");
        assert_eq!(got.agent_label, "codex");
        assert!(got.completed_at.is_none(), "run = {got:?}");

        let done =
            agentrun::complete(got, Some(at + time::Duration::seconds(1))).expect("complete");
        store.update_agent_run(done).expect("update");
        let got = store.get_agent_run(&run.id).expect("completed run");
        assert_eq!(got.status, agentrun::STATUS_COMPLETED);
        assert!(got.completed_at.is_some(), "completed run = {got:?}");
        assert!(
            agentrun::complete(got, Some(at)).is_err(),
            "a completed run must not complete again"
        );
    }

    #[test]
    fn agent_run_list_is_scoped_to_project() {
        let holder = TempStore::new();
        let store = &holder.store;
        let at = now();
        save_project(store, "proj-a", at);
        save_project(store, "proj-empty", at);

        let before = store.list_agent_runs("proj-a", 50).expect("before");
        let run = agentrun::start("proj-a", "One", "claude", Some(at)).expect("start");
        store.create_agent_run(run).expect("create");
        let after = store.list_agent_runs("proj-a", 50).expect("after");
        assert_eq!(after.len(), before.len() + 1);

        let empty = store.list_agent_runs("proj-empty", 50).expect("other");
        assert!(
            empty.is_empty(),
            "other project must see no runs: {empty:?}"
        );
        let limited = store.list_agent_runs("proj-a", 1).expect("limited");
        assert!(limited.len() <= 1, "limit ignored: {} rows", limited.len());
    }

    #[test]
    fn agent_run_steps_are_ordered_and_validated() {
        let holder = TempStore::new();
        let store = &holder.store;
        let at = now();
        save_project(store, "proj-a", at);
        let run = agentrun::start("proj-a", "Audit", "codex", Some(at)).expect("start");
        store.create_agent_run(run.clone()).expect("create");

        let base = now();
        for (i, kind) in [
            agentrun::KIND_CONTEXT,
            agentrun::KIND_CHANGE,
            agentrun::KIND_CONTEXT,
        ]
        .into_iter()
        .enumerate()
        {
            let step = agentrun::Step {
                agent_run_id: run.id.clone(),
                kind: kind.to_string(),
                summary: kind.to_string(),
                created_at: base + time::Duration::seconds(i as i64),
                ..agentrun::Step::default()
            };
            store.append_agent_run_step(step).expect("append");
        }

        let steps = store.list_agent_run_steps(&run.id).expect("steps");
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].kind, agentrun::KIND_CONTEXT);
        assert_eq!(steps[2].kind, agentrun::KIND_CONTEXT);
        assert_eq!(
            steps[0].payload_json, "{}",
            "empty payload must default to {{}}, got {:?}",
            steps[0].payload_json
        );

        let record = store.get_agent_run_record(&run.id).expect("record");
        assert_eq!(record.steps.len(), 3);
        assert_eq!(record.run.id, run.id);

        assert!(
            store
                .append_agent_run_step(agentrun::Step {
                    agent_run_id: run.id.clone(),
                    kind: "bogus".to_string(),
                    ..agentrun::Step::default()
                })
                .is_err(),
            "unknown step kind must be rejected"
        );
        assert!(
            store
                .append_agent_run_step(agentrun::Step {
                    agent_run_id: "missing".to_string(),
                    kind: agentrun::KIND_CHANGE.to_string(),
                    ..agentrun::Step::default()
                })
                .is_err(),
            "a step for an unknown run must be rejected"
        );
    }

    #[test]
    fn get_agent_run_unknown() {
        let holder = TempStore::new();
        let err = holder
            .store
            .get_agent_run("missing")
            .expect_err("want error for an unknown run");
        assert!(
            matches!(err, Error::AgentRun(agentrun::Error::UnknownRun)),
            "err = {err:?}"
        );
        assert_eq!(err.to_string(), "unknown agent run");
    }

    #[test]
    fn a_conversation_lists_the_records_its_runs_touched() {
        let holder = TempStore::new();
        let store = &holder.store;
        let at = now();
        save_project(store, "proj-a", at);
        store
            .db
            .execute(
                r#"INSERT INTO work_cards(id,project_id,slug,title,created_at,updated_at)
			VALUES('card-1','proj-a','link-card','Link card','t','t')"#,
                [],
            )
            .expect("card");
        store
            .db
            .execute(
                r#"INSERT INTO milestones(id,project_id,slug,name,created_at,updated_at)
			VALUES('ms-1','proj-a','m-one','M one','t','t')"#,
                [],
            )
            .expect("milestone");
        store
            .db
            .execute(
                r#"INSERT INTO canvases(id,project_id,name,created_at,updated_at)
			VALUES('cv-1','proj-a','Systems','t','t')"#,
                [],
            )
            .expect("canvas");
        store
            .db
            .execute(
                r#"INSERT INTO knowledge_items(id,project_id,title,body,kind,doc_type,created_at,updated_at)
			VALUES('doc-1','proj-a','Doc one','','doc','doc','t','t')"#,
                [],
            )
            .expect("doc");
        store
            .db
            .execute(
                r#"INSERT INTO rules(id,project_id,slug,statement,created_at,updated_at)
			VALUES('rule-1','proj-a','one','Keep it','t','t')"#,
                [],
            )
            .expect("rule");
        store
            .db
            .execute(
                r#"INSERT INTO structure_nodes(id,project_id,level,slug,path,title,created_at,updated_at)
			VALUES('node-1','proj-a','component','api','api','API','t','t')"#,
                [],
            )
            .expect("node");

        let mut run = agentrun::start("proj-a", "Link work", "dispatch", Some(at)).expect("start");
        run.conversation_id = "conv-1".to_string();
        run.conversation_title = "Link the apps".to_string();
        run.dispatch_run_id = "run-1".to_string();
        store.create_agent_run(run.clone()).expect("run");
        store
            .db
            .execute(
                r#"INSERT INTO change_ops(id,project_id,agent_run_id,batch_id,entity,entity_id,op,created_at)
			VALUES
			 ('op-1','proj-a',?1,'b','card','card-1','update','2026-01-02T00:00:00Z'),
			 ('op-2','proj-a',?1,'b','milestone','ms-1','create','2026-01-01T00:00:00Z'),
			 ('op-3','proj-a',?1,'b','canvas','cv-1','create','2026-01-01T00:00:00Z'),
			 ('op-4','proj-a',?1,'b','rule','rule-1','create','2026-01-01T00:00:00Z'),
			 ('op-5','proj-a',?1,'b','node','node-1','update','2026-01-03T00:00:00Z')"#,
                params![run.id],
            )
            .expect("change ops");
        let step = agentrun::new_batch_change_step(
            &run.id,
            "Save doc",
            "Record it",
            "doc.upsert",
            "b",
            &["doc-1".to_string()],
            &[],
            Some(at),
        )
        .expect("step");
        store.append_agent_run_step(step).expect("step saved");

        let records = store
            .list_conversation_records("conv-1")
            .expect("conversation records");
        let kinds: Vec<(&str, &str)> = records
            .iter()
            .map(|record| (record.kind.as_str(), record.id.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("doc", "doc-1"),
                ("node", "node-1"),
                ("card", "card-1"),
                ("canvas", "cv-1"),
                ("milestone", "ms-1"),
                ("rule", "rule-1"),
            ]
        );
        let card_record = records
            .iter()
            .find(|record| record.kind == "card")
            .expect("card record");
        assert_eq!(card_record.title, "Link card");
        assert_eq!(card_record.slug, "link-card");

        let card = store
            .list_record_conversations("proj-a", "card", "card-1")
            .expect("card conversations");
        assert_eq!(card.len(), 1);
        assert_eq!(card[0].conversation_id, "conv-1");
        assert_eq!(card[0].conversation_title, "Link the apps");
        assert_eq!(card[0].dispatch_run_id, "run-1");

        let doc = store
            .list_record_conversations("proj-a", "doc", "doc-1")
            .expect("doc conversations");
        assert_eq!(doc.len(), 1);
        assert_eq!(doc[0].conversation_id, "conv-1");

        let none = store
            .list_record_conversations("proj-a", "card", "missing")
            .expect("none");
        assert!(none.is_empty());
        let unknown = store
            .list_record_conversations("proj-a", "bogus", "card-1")
            .expect_err("unknown kind");
        assert_eq!(unknown.to_string(), "unknown record kind \"bogus\"");
    }

    #[test]
    fn changes_carry_the_dispatch_conversation() {
        let holder = TempStore::new();
        let store = &holder.store;
        let at = now();
        save_project(store, "proj-a", at);
        let mut run = agentrun::start("proj-a", "Link work", "dispatch", Some(at)).expect("start");
        run.conversation_id = "conv-1".to_string();
        run.conversation_title = "Link the apps".to_string();
        store.create_agent_run(run.clone()).expect("run");
        let step = agentrun::new_batch_change_step(
            &run.id,
            "Changed",
            "Because",
            "polter.apply",
            "b",
            &[],
            &[],
            Some(at),
        )
        .expect("step");
        store.append_agent_run_step(step).expect("step");

        let changes = store.list_changes("proj-a", "", 10).expect("changes");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].conversation_id, "conv-1");
        assert_eq!(changes[0].conversation_title, "Link the apps");
    }
}
