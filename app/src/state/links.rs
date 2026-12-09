//! Deep links and Dispatch conversation references.
//!
//! `haunt://project/<id>/<kind>/<id-or-slug>` opens the project and the
//! record's page after the store confirms the record exists; a link that names
//! nothing says "Link not found". `ListRecordConversations` feeds the compact
//! "Made in Dispatch" row a record's header shows, cached by record.

use gpui::{AppContext as _, Context};

use super::{AppState, BoardRoute, KnowledgeTab, Load, Route, Section};
use crate::client::{Core, CoreError};
use crate::contracts::{
    ListCanvasesRequest, ListKnowledgeRequest, ListMilestonesRequest,
    ListRecordConversationsRequest, ListRulesRequest, ListStructureRequest, ListWorkCardsRequest,
    RecordConversation,
};
use crate::deeplink::{DeepLink, RecordKind};

/// What a deep link opened once the store confirmed it.
enum LinkTarget {
    Card { slug: String, milestone_id: String },
    Milestone { id: String },
    Canvas { id: String },
    Doc { id: String },
    Rule { id: String },
    Node { id: String },
}

impl AppState {
    /// Opens a `haunt://` link. Before the projects are read the link waits for them.
    pub fn open_deep_link(&mut self, link: DeepLink, cx: &mut Context<Self>) {
        if !matches!(self.projects, Load::Ready(_)) {
            self.pending_link = Some(link);
            return;
        }
        self.apply_deep_link(link, cx);
    }

    /// Opens the link that waited for the first projects read.
    pub(crate) fn take_pending_link(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.projects, Load::Ready(_)) {
            return;
        }
        if let Some(link) = self.pending_link.take() {
            self.apply_deep_link(link, cx);
        }
    }

    fn apply_deep_link(&mut self, link: DeepLink, cx: &mut Context<Self>) {
        let known = matches!(&self.projects, Load::Ready(projects)
            if projects.iter().any(|project| project.id == link.project_id));
        let Some(core) = self.ready_core().filter(|_| known) else {
            self.toast("Link not found", true);
            cx.notify();
            return;
        };
        let DeepLink {
            project_id,
            kind,
            id,
        } = link;
        cx.spawn(async move |this, cx| {
            let wanted = project_id.clone();
            let result = cx
                .background_spawn(async move { resolve(&core, &project_id, kind, &id) })
                .await;
            let _ = this.update(cx, |state, cx| match result {
                Ok(target) => state.navigate_link(&wanted, target, cx),
                Err(_) => {
                    state.toast("Link not found", true);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn navigate_link(&mut self, project: &str, target: LinkTarget, cx: &mut Context<Self>) {
        let project = project.to_string();
        let (section, tab, board, page) = match target {
            LinkTarget::Card { slug, milestone_id } => (
                Section::Milestones,
                KnowledgeTab::default(),
                BoardRoute {
                    view: (!milestone_id.is_empty()).then_some(milestone_id),
                    ..BoardRoute::default()
                },
                Some(slug),
            ),
            LinkTarget::Milestone { id } => (
                Section::Milestones,
                KnowledgeTab::default(),
                BoardRoute {
                    view: Some(id),
                    ..BoardRoute::default()
                },
                None,
            ),
            LinkTarget::Doc { id } => (
                Section::Knowledge,
                KnowledgeTab::Docs,
                BoardRoute::default(),
                Some(id),
            ),
            LinkTarget::Rule { id } => (
                Section::Knowledge,
                KnowledgeTab::Rules,
                BoardRoute::default(),
                Some(id),
            ),
            LinkTarget::Node { id } => (
                Section::Structure,
                KnowledgeTab::default(),
                BoardRoute::default(),
                Some(id),
            ),
            LinkTarget::Canvas { id } => {
                self.navigate(
                    Route::Project {
                        id: project,
                        section: Section::Canvas,
                        tab: KnowledgeTab::default(),
                        board: BoardRoute::default(),
                        page: None,
                    },
                    cx,
                );
                self.open_linked_canvas(id, cx);
                return;
            }
        };
        self.navigate(
            Route::Project {
                id: project,
                section,
                tab,
                board,
                page,
            },
            cx,
        );
    }

    /// The conversations Dispatch recorded for one record, when they were read.
    pub fn record_conversations(
        &self,
        kind: &str,
        id: &str,
    ) -> Option<&Load<Vec<RecordConversation>>> {
        self.record_conversations.get(&record_key(kind, id))
    }

    /// Reads the conversations that touched one record, once per record.
    pub fn ensure_record_conversations(&mut self, kind: &str, id: &str, cx: &mut Context<Self>) {
        if kind.is_empty() || id.is_empty() {
            return;
        }
        let key = record_key(kind, id);
        if self.record_conversations.contains_key(&key) {
            return;
        }
        let (Some(core), Some(project)) = (self.ready_core(), self.project_id()) else {
            return;
        };
        let project = project.to_string();
        let kind = kind.to_string();
        let id = id.to_string();
        self.record_conversations.insert(key.clone(), Load::Loading);
        cx.spawn(async move |this, cx| {
            let request = ListRecordConversationsRequest {
                project_id: project,
                kind,
                id,
            };
            let result = cx
                .background_spawn(
                    async move { core.agent_run().list_record_conversations(&request) },
                )
                .await;
            let _ = this.update(cx, |state, cx| {
                state.record_conversations.insert(
                    key,
                    match result {
                        Ok(response) => Load::Ready(response.conversations),
                        Err(error) => Load::Failed(error.to_string()),
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }
}

fn record_key(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

/// Finds the record a link names, by id or by the slug, name, or title it may carry.
fn resolve(
    core: &Core,
    project: &str,
    kind: RecordKind,
    key: &str,
) -> Result<LinkTarget, CoreError> {
    match kind {
        RecordKind::Card => {
            let cards = core
                .work()
                .list_work_cards(&ListWorkCardsRequest {
                    project_id: project.to_string(),
                    ..ListWorkCardsRequest::default()
                })?
                .cards;
            let card = cards
                .into_iter()
                .find(|card| card.id == key || card.slug == key)
                .ok_or_else(not_found)?;
            Ok(LinkTarget::Card {
                slug: card.slug,
                milestone_id: card.milestone_id,
            })
        }
        RecordKind::Milestone => {
            let milestones = core
                .work()
                .list_milestones(&ListMilestonesRequest {
                    project_id: project.to_string(),
                })?
                .milestones;
            let milestone = milestones
                .into_iter()
                .find(|milestone| milestone.id == key || milestone.slug == key)
                .ok_or_else(not_found)?;
            Ok(LinkTarget::Milestone { id: milestone.id })
        }
        RecordKind::Canvas => {
            let canvases = core
                .canvas()
                .list_canvases(&ListCanvasesRequest {
                    project_id: project.to_string(),
                    ..ListCanvasesRequest::default()
                })?
                .canvases;
            let canvas = canvases
                .into_iter()
                .find(|canvas| canvas.id == key || canvas.name == key)
                .ok_or_else(not_found)?;
            Ok(LinkTarget::Canvas { id: canvas.id })
        }
        RecordKind::Doc => {
            let items = core
                .knowledge()
                .list_knowledge(&ListKnowledgeRequest {
                    project_id: project.to_string(),
                    kind: "doc".to_string(),
                    ..ListKnowledgeRequest::default()
                })?
                .items;
            let item = items
                .into_iter()
                .find(|item| item.id == key || item.title == key)
                .ok_or_else(not_found)?;
            Ok(LinkTarget::Doc { id: item.id })
        }
        RecordKind::Rule => {
            let rules = core
                .work()
                .list_rules(&ListRulesRequest {
                    project_id: project.to_string(),
                    ..ListRulesRequest::default()
                })?
                .rules;
            let rule = rules
                .into_iter()
                .find(|rule| rule.id == key || (!rule.slug.is_empty() && rule.slug == key))
                .ok_or_else(not_found)?;
            Ok(LinkTarget::Rule { id: rule.id })
        }
        RecordKind::Node => {
            let nodes = core
                .work()
                .list_structure(&ListStructureRequest {
                    project_id: project.to_string(),
                    ..ListStructureRequest::default()
                })?
                .nodes;
            let node = nodes
                .into_iter()
                .find(|node| {
                    node.id == key
                        || (!node.slug.is_empty() && node.slug == key)
                        || node.path == key
                })
                .ok_or_else(not_found)?;
            Ok(LinkTarget::Node { id: node.id })
        }
    }
}

fn not_found() -> CoreError {
    CoreError::Rpc("link not found".to_string())
}

#[cfg(test)]
mod tests {
    use super::record_key;

    #[test]
    fn a_record_key_separates_kind_and_id() {
        assert_eq!(record_key("card", "link-card"), "card:link-card");
        assert_eq!(record_key("doc", "kn-1"), "doc:kn-1");
    }
}
