//! The `DispatchHostService` handlers Polterware Dispatch reads from this core.
//!
//! `DispatchHostService` is what Polterware Dispatch reads from this core: the
//! projects, where a run works and what it works on, the open cards, and the
//! AgentRun a run writes under. Dispatch owns its runs; Polterware keeps none.

use std::sync::Arc;

use crate::compositions::wedge;
use crate::domains::agentrun;
use crate::domains::work;
use crate::local_v1;
use crate::providers::sqlite::{self, format_rfc3339};

use super::connect::{ConnectError, ConnectRequest, Route};
use super::server::{Core, internal, invalid};

pub fn routes() -> Vec<Route> {
    vec![
        Route::unary(
            "/polterware.local.v1.DispatchHostService/ListHostProjects",
            list_host_projects,
        ),
        Route::unary(
            "/polterware.local.v1.DispatchHostService/ResolveHostProject",
            resolve_host_project,
        ),
        Route::unary(
            "/polterware.local.v1.DispatchHostService/ResolveRun",
            resolve_run,
        ),
        Route::unary(
            "/polterware.local.v1.DispatchHostService/ListHostCards",
            list_host_cards,
        ),
        Route::unary(
            "/polterware.local.v1.DispatchHostService/StartHostAgentRun",
            start_host_agent_run,
        ),
        Route::unary(
            "/polterware.local.v1.DispatchHostService/CompleteHostAgentRun",
            complete_host_agent_run,
        ),
        Route::unary(
            "/polterware.local.v1.DispatchHostService/ListConversationRecords",
            list_conversation_records,
        ),
    ]
}

pub fn list_host_projects(
    core: Arc<Core>,
    _request: ConnectRequest<local_v1::ListHostProjectsRequest>,
) -> Result<local_v1::ListHostProjectsResponse, ConnectError> {
    let items = core.store().list_projects(false).map_err(internal)?;
    Ok(local_v1::ListHostProjectsResponse {
        projects: items
            .iter()
            .map(|project| local_v1::HostProject {
                id: project.id.clone(),
                name: project.name.clone(),
            })
            .collect(),
    })
}

/// The project with id, or the one whose repository is cloned at dir.
pub fn resolve_host_project(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::ResolveHostProjectRequest>,
) -> Result<local_v1::ResolveHostProjectResponse, ConnectError> {
    let project = wedge::resolve_project(&core.store(), &request.message.id, &request.message.dir)
        .map_err(|err| ConnectError::not_found(err.to_string()))?;
    Ok(local_v1::ResolveHostProjectResponse {
        project: Some(local_v1::HostProject {
            id: project.id,
            name: project.name,
        }),
    })
}

/// Settles a run of the project: its directory (the request's, else the
/// repository's clone, else the card's component repository, else the only
/// one), the component's kinds and technologies, and the card's text.
pub fn resolve_run(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::ResolveRunRequest>,
) -> Result<local_v1::ResolveRunResponse, ConnectError> {
    let message = request.message;
    let project_id = message.project_id.trim().to_string();
    if core.store().get_project(&project_id).is_err() {
        return Err(invalid(format!("unknown project {project_id}")));
    }
    let card_slug = message.card_slug.trim().to_string();
    let mut dir = wedge::expand_path(&message.dir);
    if dir.is_empty() {
        dir = {
            let store = core.store();
            wedge::run_dir(&store, &project_id, &message.repo, &card_slug)
                .map_err(|err| invalid(err.to_string()))?
        };
    }
    dir = wedge::absolute_path(&dir);
    let mut out = local_v1::ResolveRunResponse {
        dir,
        card_text: {
            let store = core.store();
            wedge::run_card_text(&store, &project_id, &card_slug)
        },
        ..local_v1::ResolveRunResponse::default()
    };
    let node = {
        let store = core.store();
        wedge::run_node(&store, &project_id, &card_slug, &out.dir)
    };
    if let Ok((node, true)) = node {
        out.kinds = split_list(&node.kind);
        out.tech = split_list(&node.tech);
    }
    out.agent_context = {
        let store = core.store();
        wedge::run_agent_context(&store, &project_id, &card_slug, &out.dir).map_err(internal)?
    };
    Ok(out)
}

/// Lists the project's open cards (not removed, not Done) and its
/// repositories, for a run's Card and Repository pills.
pub fn list_host_cards(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::ListHostCardsRequest>,
) -> Result<local_v1::ListHostCardsResponse, ConnectError> {
    let project_id = request.message.project_id.trim().to_string();
    let snapshot = core
        .store()
        .load_work_snapshot(&project_id)
        .map_err(internal)?;
    let mut out = local_v1::ListHostCardsResponse::default();
    for card in &snapshot.cards {
        if card.status != work::CARD_ACTIVE || card.stage == work::STAGE_DELIVERED {
            continue;
        }
        out.cards.push(local_v1::HostCard {
            slug: card.slug.clone(),
            title: card.title.clone(),
            milestone: card.milestone.clone(),
            stage: card.stage.clone(),
        });
    }
    let repos = core
        .store()
        .list_repositories(&project_id)
        .map_err(internal)?;
    for repository in &repos {
        out.repositories.push(local_v1::HostRepository {
            name: repository.name.clone(),
            remote: repository.remote.clone(),
            local_path: repository.local_path.clone(),
        });
    }
    Ok(out)
}

/// Opens the audited AgentRun a Dispatch run's agent writes under, so Activity
/// shows one history for both.
pub fn start_host_agent_run(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::StartHostAgentRunRequest>,
) -> Result<local_v1::StartHostAgentRunResponse, ConnectError> {
    let project_id = request.message.project_id.trim().to_string();
    if core.store().get_project(&project_id).is_err() {
        return Err(invalid(format!("unknown project {project_id}")));
    }
    let mut run = agentrun::start(
        &project_id,
        &host_run_task(&request.message.task),
        "dispatch",
        Some(time::OffsetDateTime::now_utc()),
    )
    .map_err(|err| invalid(err.to_string()))?;
    run.card_slug = request.message.card_slug.trim().to_string();
    run.conversation_id = request.message.conversation_id.trim().to_string();
    run.conversation_title = request.message.conversation_title.trim().to_string();
    run.dispatch_run_id = request.message.dispatch_run_id.trim().to_string();
    let id = run.id.clone();
    core.store().create_agent_run(run).map_err(internal)?;
    Ok(local_v1::StartHostAgentRunResponse { agent_run_id: id })
}

/// Closes an AgentRun StartHostAgentRun opened, keeping what the run did; when
/// the AgentRun has a card, the outcome also joins the card's Activity. A
/// request with no outcome only closes the run, and a closed one stays as it is.
pub fn complete_host_agent_run(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::CompleteHostAgentRunRequest>,
) -> Result<local_v1::CompleteHostAgentRunResponse, ConnectError> {
    let store = core.store();
    let mut run = store
        .get_agent_run(request.message.agent_run_id.trim())
        .map_err(|_| ConnectError::not_found("unknown agent run"))?;
    if run.status != agentrun::STATUS_OPEN {
        return Ok(local_v1::CompleteHostAgentRunResponse {});
    }
    // Complete repeats the conversation start may not have known; it fills
    // only what is still empty.
    let conversation_id = request.message.conversation_id.trim();
    if !conversation_id.is_empty() {
        conversation_id.clone_into(&mut run.conversation_id);
    }
    let conversation_title = request.message.conversation_title.trim();
    if !conversation_title.is_empty() {
        conversation_title.clone_into(&mut run.conversation_title);
    }
    let dispatch_run_id = request.message.dispatch_run_id.trim();
    if !dispatch_run_id.is_empty() {
        dispatch_run_id.clone_into(&mut run.dispatch_run_id);
    }
    let now = time::OffsetDateTime::now_utc();
    let outcome = host_run_outcome(&request.message);
    if !outcome.is_empty() {
        if let Some(card_id) = card_id(&store, &run) {
            let (summary, rationale) = outcome_entry(&outcome);
            store
                .append_agent_run_step_if_open(&run.id, |open| {
                    agentrun::new_mutation_change_step(
                        &open.id,
                        &summary,
                        &rationale,
                        "dispatch.run",
                        &[card_id],
                        &[],
                        Some(now),
                    )
                })
                .map_err(internal)?;
        }
        run.outcome = Some(outcome);
    }
    let done = agentrun::complete(run, Some(now)).map_err(|err| invalid(err.to_string()))?;
    store.update_agent_run(done).map_err(internal)?;
    Ok(local_v1::CompleteHostAgentRunResponse {})
}

/// The records a Dispatch conversation's runs touched, for the conversation page's Haunt
/// section. The same store read serves AgentRunService/ListConversationRecords.
pub fn list_conversation_records(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::DispatchHostServiceListConversationRecordsRequest>,
) -> Result<local_v1::DispatchHostServiceListConversationRecordsResponse, ConnectError> {
    let conversation_id = request.message.conversation_id.trim();
    if conversation_id.is_empty() {
        return Err(invalid("conversation id is required"));
    }
    let records = core
        .store()
        .list_conversation_records(conversation_id)
        .map_err(internal)?;
    Ok(
        local_v1::DispatchHostServiceListConversationRecordsResponse {
            records: records.iter().map(host_conversation_record_proto).collect(),
        },
    )
}

fn host_conversation_record_proto(
    record: &sqlite::ConversationRecord,
) -> local_v1::HostConversationRecord {
    local_v1::HostConversationRecord {
        kind: record.kind.clone(),
        id: record.id.clone(),
        slug: record.slug.clone(),
        title: record.title.clone(),
        project_id: record.project_id.clone(),
        archived: record.archived,
        removed: record.removed,
        last_touched_at: format_rfc3339(record.last_touched_at),
    }
}

/// Bounds the agent's report an AgentRun keeps, in characters.
const OUTCOME_SUMMARY_CHARS: usize = 4000;

/// How many lines of the agent's report its card's Activity entry shows.
const ENTRY_SUMMARY_LINES: usize = 6;

fn host_run_outcome(message: &local_v1::CompleteHostAgentRunRequest) -> agentrun::Outcome {
    agentrun::Outcome {
        dispatch_run_id: message.dispatch_run_id.trim().to_string(),
        status: message.status.trim().to_string(),
        agent: message.agent.trim().to_string(),
        model: message.model.trim().to_string(),
        branch: message.branch.trim().to_string(),
        files_changed: message.files_changed,
        insertions: message.insertions,
        deletions: message.deletions,
        cost_usd: message.cost_usd,
        run_ms: message.run_ms,
        summary: message
            .summary
            .trim()
            .chars()
            .take(OUTCOME_SUMMARY_CHARS)
            .collect(),
    }
}

/// The id of the Work card the AgentRun worked on, when it names one.
fn card_id(store: &sqlite::Store, run: &agentrun::Run) -> Option<String> {
    if run.card_slug.is_empty() {
        return None;
    }
    let snapshot = store.load_work_snapshot(&run.project_id).ok()?;
    snapshot.card(&run.card_slug).map(|card| card.id.clone())
}

/// The card Activity entry that describes a delegation: its title, and the
/// agent and model, the files and lines changed, the cost, the time, the
/// branch, and the first lines of the agent's report as the reason.
fn outcome_entry(outcome: &agentrun::Outcome) -> (String, String) {
    let status = if outcome.status.is_empty() {
        "finished".to_string()
    } else {
        outcome.status.to_lowercase()
    };
    let who = [outcome.agent.as_str(), outcome.model.as_str()]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" / ");
    let summary = if who.is_empty() {
        format!("Delegated run {status}")
    } else {
        format!("Delegated to {who}: {status}")
    };
    let mut facts: Vec<String> = Vec::new();
    if outcome.files_changed > 0 || outcome.insertions > 0 || outcome.deletions > 0 {
        facts.push(format!(
            "{} files changed (+{} -{})",
            outcome.files_changed, outcome.insertions, outcome.deletions
        ));
    }
    if outcome.cost_usd > 0.0 {
        facts.push(format!("${:.2}", outcome.cost_usd));
    }
    if outcome.run_ms > 0 {
        let secs = outcome.run_ms / 1000;
        facts.push(if secs >= 60 {
            format!("{}m {}s", secs / 60, secs % 60)
        } else {
            format!("{secs}s")
        });
    }
    if !outcome.branch.is_empty() {
        facts.push(format!("branch {}", outcome.branch));
    }
    let mut lines: Vec<String> = Vec::new();
    if !facts.is_empty() {
        lines.push(facts.join(" · "));
    }
    lines.extend(
        outcome
            .summary
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.trim().is_empty())
            .take(ENTRY_SUMMARY_LINES)
            .map(str::to_string),
    );
    (summary, lines.join("\n"))
}

/// The one-line task an AgentRun shows for a delegation.
fn host_run_task(task: &str) -> String {
    let trimmed = task.trim();
    let first = trimmed.split_once('\n').map_or(trimmed, |(line, _)| line);
    let mut line = first.trim().to_string();
    if line.len() > 160 {
        line = String::from_utf8_lossy(&line.as_bytes()[..160]).into_owned();
    }
    if line.is_empty() {
        line = "delegated run".to_string();
    }
    line
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compositions::local_core::test_support::{Harness, TEST_TOKEN};

    fn call<Res: serde::de::DeserializeOwned>(harness: &Harness, path: &str, body: &str) -> Res {
        let reply = harness.unary(path, Some(TEST_TOKEN), body);
        assert_eq!(reply.status, 200, "{}", reply.text());
        serde_json::from_slice(&reply.body).expect("response body")
    }

    #[test]
    fn host_run_task_keeps_one_line() {
        assert_eq!(host_run_task("  pay with cards\nmore  "), "pay with cards");
        assert_eq!(host_run_task("   "), "delegated run");
        let long = "x".repeat(200);
        assert_eq!(host_run_task(&long).len(), 160);
    }

    #[test]
    fn split_list_trims_and_drops_empty_parts() {
        assert_eq!(
            split_list(" web app, service ,, database "),
            vec!["web app", "service", "database"]
        );
        assert!(split_list("").is_empty());
    }

    #[test]
    fn outcome_entry_reads_as_one_line_and_a_reason() {
        let (summary, rationale) = outcome_entry(&agentrun::Outcome {
            status: "FAILED".to_string(),
            summary: "one\n\ntwo\nthree\nfour\nfive\nsix\nseven".to_string(),
            ..agentrun::Outcome::default()
        });
        assert_eq!(summary, "Delegated run failed");
        assert_eq!(rationale, "one\ntwo\nthree\nfour\nfive\nsix");
    }

    #[test]
    fn resolve_run_has_no_agent_context_when_the_project_has_nothing() {
        let harness = Harness::start();
        let root = tempfile::tempdir().expect("temp dir");
        let root_path = root.path().to_string_lossy().into_owned();
        let project = {
            let store = harness.core.store();
            crate::compositions::local_core::test_support::init_with_repo(
                &store, "Empty", &root_path,
            )
            .expect("project")
        };
        let run = call::<local_v1::ResolveRunResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/ResolveRun",
            &format!(
                "{{\"projectId\":{},\"dir\":{}}}",
                serde_json::to_string(&project.id).unwrap(),
                serde_json::to_string(&root_path).unwrap()
            ),
        );
        assert_eq!(run.agent_context, "");
    }

    #[test]
    fn dispatch_host_service_resolves_runs_and_opens_their_agent_run() {
        let harness = Harness::start();
        let root = tempfile::tempdir().expect("temp dir");
        let root_path = root.path().to_string_lossy().into_owned();
        if std::process::Command::new("git")
            .args(["-C", &root_path, "init", "-q"])
            .output()
            .is_err()
        {
            return;
        }
        let project = {
            let store = harness.core.store();
            crate::compositions::local_core::test_support::init_with_repo(
                &store, "Shop", &root_path,
            )
            .expect("project with a repository")
        };
        {
            let store = harness.core.store();
            crate::compositions::wedge::apply_polter(
                &store,
                crate::compositions::wedge::ApplyInput {
                    project_id: project.id.clone(),
                    text: "---\npolter: 1\n---\n## checkout: Checkout\nstage: build\n- [ ] Pay\n## old: Old\nstage: delivered\n\n#### rule keep-cents: Money is kept in cents.\n".to_string(),
                    summary: "Plan".to_string(),
                    rationale: "Cards for Dispatch".to_string(),
                    auto_start_label: "cli".to_string(),
                    ..crate::compositions::wedge::ApplyInput::default()
                },
            )
            .expect("apply");
        }

        let listed = call::<local_v1::ListHostProjectsResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/ListHostProjects",
            "{}",
        );
        assert!(
            listed
                .projects
                .iter()
                .any(|item| item.id == project.id && item.name == "Shop")
        );

        let found = call::<local_v1::ResolveHostProjectResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/ResolveHostProject",
            &format!("{{\"dir\":{}}}", serde_json::to_string(&root_path).unwrap()),
        );
        assert_eq!(found.project.map(|item| item.id), Some(project.id.clone()));

        let run = call::<local_v1::ResolveRunResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/ResolveRun",
            &format!(
                "{{\"projectId\":{},\"cardSlug\":\"checkout\"}}",
                serde_json::to_string(&project.id).unwrap()
            ),
        );
        assert!(!run.dir.is_empty(), "dir = {:?}", run.dir);
        assert!(
            !run.card_text.is_empty(),
            "the card's text is what the classifier reads"
        );
        assert!(
            run.agent_context.contains("Money is kept in cents."),
            "the agent reads the active Rules: {:?}",
            run.agent_context
        );
        assert!(
            run.agent_context.contains("checkout"),
            "and the card it works on: {:?}",
            run.agent_context
        );
        assert!(run.agent_context.chars().count() <= wedge::AGENT_CONTEXT_CHARS);

        let cards = call::<local_v1::ListHostCardsResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/ListHostCards",
            &format!(
                "{{\"projectId\":{}}}",
                serde_json::to_string(&project.id).unwrap()
            ),
        );
        assert_eq!(cards.cards.len(), 1, "Done cards are left out");
        assert_eq!(cards.cards[0].slug, "checkout");
        assert_eq!(cards.repositories.len(), 1);

        let started = call::<local_v1::StartHostAgentRunResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/StartHostAgentRun",
            &format!(
                "{{\"projectId\":{},\"task\":\"pay with cards\\nmore\",\"cardSlug\":\"checkout\",\"conversationId\":\"chat-1\",\"conversationTitle\":\"Pay with cards\",\"dispatchRunId\":\"run-1\"}}",
                serde_json::to_string(&project.id).unwrap()
            ),
        );
        assert!(!started.agent_run_id.is_empty());
        let _ = call::<local_v1::CompleteHostAgentRunResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/CompleteHostAgentRun",
            &format!(
                "{{\"agentRunId\":{}}}",
                serde_json::to_string(&started.agent_run_id).unwrap()
            ),
        );
        let run = harness
            .core
            .store()
            .get_agent_run(&started.agent_run_id)
            .expect("agent run");
        assert_ne!(run.status, agentrun::STATUS_OPEN);
        assert_eq!(run.task, "pay with cards");
        assert_eq!(run.card_slug, "checkout");
        assert_eq!(run.conversation_id, "chat-1");
        assert_eq!(run.conversation_title, "Pay with cards");
        assert_eq!(run.dispatch_run_id, "run-1");
        assert_eq!(run.outcome, None, "an empty request only closes the run");
        let card_id = harness
            .core
            .store()
            .load_work_snapshot(&project.id)
            .expect("snapshot")
            .card("checkout")
            .map(|card| card.id.clone())
            .expect("card");
        let history = |harness: &Harness| {
            harness
                .core
                .store()
                .list_subject_changes(&project.id, "", &card_id, 20)
                .expect("history")
        };
        assert!(
            history(&harness)
                .iter()
                .all(|row| row.agent_run_id != started.agent_run_id),
            "an empty request writes no Activity"
        );

        let started = call::<local_v1::StartHostAgentRunResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/StartHostAgentRun",
            &format!(
                "{{\"projectId\":{},\"task\":\"pay with cards\",\"cardSlug\":\"checkout\"}}",
                serde_json::to_string(&project.id).unwrap()
            ),
        );
        let _ = call::<local_v1::CompleteHostAgentRunResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/CompleteHostAgentRun",
            &format!(
                "{{\"agentRunId\":{},\"dispatchRunId\":\"d1\",\"status\":\"COMPLETED\",\"agent\":\"codex\",\"model\":\"gpt-5\",\"branch\":\"dispatch/d1\",\"filesChanged\":\"3\",\"insertions\":\"40\",\"deletions\":\"2\",\"costUsd\":0.25,\"runMs\":\"83000\",\"summary\":\"Added the Pay flow.\\nTests pass.\",\"conversationId\":\"chat-2\",\"conversationTitle\":\"Pay with cards, again\"}}",
                serde_json::to_string(&started.agent_run_id).unwrap()
            ),
        );
        let run = harness
            .core
            .store()
            .get_agent_run(&started.agent_run_id)
            .expect("agent run");
        assert_eq!(run.status, agentrun::STATUS_COMPLETED);
        assert_eq!(
            (
                run.conversation_id.as_str(),
                run.conversation_title.as_str()
            ),
            ("chat-2", "Pay with cards, again"),
            "complete fills what start did not know"
        );
        assert_eq!(run.dispatch_run_id, "d1");
        let outcome = run.outcome.expect("the outcome is stored");
        assert_eq!(outcome.agent, "codex");
        assert_eq!(outcome.model, "gpt-5");
        assert_eq!(outcome.status, "COMPLETED");
        assert_eq!(outcome.branch, "dispatch/d1");
        assert_eq!(
            (outcome.files_changed, outcome.insertions, outcome.deletions),
            (3, 40, 2)
        );
        assert_eq!(outcome.run_ms, 83000);
        let rows = history(&harness);
        let entry = rows
            .iter()
            .find(|row| row.agent_run_id == started.agent_run_id)
            .expect("the delegation is in the card's Activity");
        assert_eq!(entry.summary, "Delegated to codex / gpt-5: completed");
        let payload: serde_json::Value = serde_json::from_str(&entry.payload_json).unwrap();
        let rationale = payload["rationale"].as_str().unwrap();
        assert!(
            rationale.contains("3 files changed (+40 -2)"),
            "{rationale}"
        );
        assert!(rationale.contains("$0.25"), "{rationale}");
        assert!(rationale.contains("1m 23s"), "{rationale}");
        assert!(rationale.contains("branch dispatch/d1"), "{rationale}");
        assert!(
            rationale.contains("Added the Pay flow.\nTests pass."),
            "{rationale}"
        );

        let records = call::<local_v1::DispatchHostServiceListConversationRecordsResponse>(
            &harness,
            "/polterware.local.v1.DispatchHostService/ListConversationRecords",
            "{\"conversationId\":\"chat-2\"}",
        );
        assert!(
            records
                .records
                .iter()
                .any(|record| record.kind == "card" && record.title == "Checkout"),
            "the conversation's Haunt records include the card its run touched: {:?}",
            records
                .records
                .iter()
                .map(|record| (&record.kind, &record.title))
                .collect::<Vec<_>>()
        );

        let refused = harness.unary(
            "/polterware.local.v1.DispatchHostService/ResolveRun",
            Some(TEST_TOKEN),
            "{\"projectId\":\"nope\"}",
        );
        assert_eq!(refused.status, 400);
        assert_eq!(refused.error_code(), "invalid_argument");
    }
}
