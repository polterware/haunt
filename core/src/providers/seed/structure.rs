//! The seed project's Structure, cards, and milestones.
//!
//! The Polterware project described in its own Structure: its project Rules,
//! its domains and components, and its Work cards.

/// Polterware in its own Structure. `{web}` and `{cloud}` expand to a `repo:`
/// segment only when that checkout is registered.
pub(crate) const STRUCTURE_POLTER: &str = r#"---
polter: 1
summary: Describe Haunt as a Structure and Work board
rationale: Haunt is managed with its own build, so its structure and roadmap are the seed
---

#### rule no-planned-as-shipped: Never describe planned capabilities as shipped
#### rule no-provider-credentials: Never persist provider credentials in SQLite

# desktop: Desktop
level: domain

The GPUI app, a client of the local core over Connect-JSON.

! The Desktop reads and writes only through the core

# desktop/app: GPUI app
level: component · under: desktop · path: app/src · kind: desktop · tech: Rust, GPUI · repo: main

Product surfaces built on the shared polterware-ui library, the core client, and the updater.

! Use the shared polterware-ui controls, never hand-rolled chrome

# contracts: Contracts
level: domain

One schema source for the Go server and the Rust clients.

# contracts/generated: Schemas and generated code
level: component · under: contracts · path: schemas · kind: spec · tech: Protobuf · repo: main

Protobuf schemas, generated Go in backend/platform/gen and Rust in app/src/contracts.

# core: Local core
level: domain

The polterware serve process. It owns SQLite and serves Connect RPC and MCP.

! Only the core opens SQLite

# core/server: Core server
level: component · under: core · path: backend/compositions/local-core · kind: service · tech: Go, ConnectRPC · repo: main

The Connect RPC and MCP HTTP server, the process lock, and the build handshake.

! One core per database

# core/services: Project services
level: component · under: core · path: backend/compositions/wedge · kind: service · tech: Go · repo: main

Composes the domains into project init, Polter apply, and project model sync.

# core/store: SQLite store
level: component · under: core · path: backend/providers/sqlite · kind: database · tech: SQLite · repo: main

One clean baseline schema and the commit hooks that emit change events.

# core/work: Work model and Polter codec
level: component · under: core · path: backend/domains/polter · kind: service · tech: Go · repo: main

Work cards, tasks, questions, invariants, Rules, claims, and the Polter grammar.

! Polter text is never stored as a blob

# core/canon: Canon graph
level: component · under: core · path: backend/domains/canon · kind: service · tech: Go · repo: main

The project graph: entities, their relationships, and the derived layout.

# core/git: Git history
level: component · under: core · path: backend/providers/git · kind: service · tech: Go · repo: main

HEAD, branch, and recent commits read from the registered checkouts.

# core/commits: Card commits
level: component · under: core · path: backend/compositions/wedge/commits.go · kind: service · tech: Go · repo: main

Shows each card's commits: linked by an agent or a person, or cited as slug#T2 in a commit subject, with a GitHub link when the checkout has a GitHub remote.

! A finding always names its task or commit

# core/context: Context compiler, brief, and search
level: component · under: core · path: backend/domains/context · kind: service · tech: Go · repo: main

Packs the project graph into a budgeted context for an agent session.

! The compiled context never includes credentials

# core/structure: Structure model
level: component · under: core · path: backend/domains/structure · kind: service · tech: Go · repo: main

Domain and component nodes, their derived status, and history.

# core/rules: Rule lifecycle
level: component · under: core · path: backend/domains/rule · kind: service · tech: Go · repo: main

Rule states, replacement, and the scope each one holds for.

! A challenge is never automatic

# core/inbox: Inbox derivation
level: component · under: core · path: backend/domains/inbox · kind: service · tech: Go · repo: main

Question and Conflict items derived on every read.

# core/events: Change events
level: component · under: core · path: backend/platform/events · kind: stream · tech: Go · repo: main

The bus that tells every attached client the store changed.

# core/mcp: MCP server and bridge
level: component · under: core · path: backend/providers/mcp · kind: mcp · tech: Go · repo: main

Audited MCP reads and writes inside the core; polterware mcp is a stdio bridge.

! Every MCP write carries a summary and a rationale

# cli: CLI
level: domain

The single polterware binary: commands, serve, and mcp.

# cli/commands: CLI commands
level: component · under: cli · path: backend/runtimes/cli · kind: cli · tech: Go · repo: main

Thin core clients: apply, query, status, handoff, structure, brief, search, rules, feature, export.

# cli/coreclient: Core client
level: component · under: cli · path: backend/platform/coreclient · kind: cli · tech: Go · repo: main

Finds or starts the local core and attaches to it.

# agents: Agent integration
level: domain

How Claude Code, Codex, and Cursor reach Haunt, and what a session leaves behind.

# agents/setup: Agent setup
level: component · under: agents · path: backend/providers/agentsetup · kind: agent · tech: Go · repo: main

Embedded Claude Code plugin, per-hook switches, Codex skill and AGENTS.md line, Cursor MCP entry.

! The core never edits an agent's own files except through its CLI

# agents/runs: AgentRun audit
level: component · under: agents · path: backend/domains/agentrun · kind: agent · tech: Go · repo: main

One audited run per session, with steps, tool calls, and change batches.

# agents/access: Agent access
level: component · under: agents · path: backend/domains/agentaccess · kind: auth · tech: Go · repo: main

Which agents may read and write a project.

# web: Website and Web App
level: domain

The public Polterware Website. The authenticated Web App is not built yet.

# web/site: Website
level: component · under: web · kind: frontend

Next.js site owned by polterware-web.

! Public or shared frontend code never grants hosted authorization

# cloud: Cloud
level: domain

Hosted identity, sync, and enrichment. Design documents only; nothing here ships yet.

! Cloud never unlocks local Desktop features

# cloud/docs: Cloud design
level: component · under: cloud · kind: spec

Architecture drafts for sync, hosted MCP, and the Judge.

## navigation-swap: Navigation swap
stage: delivered · under: desktop/app

Sidebar surfaces Inbox, Milestones, Structure, Canvas, Knowledge, Activity, with Settings in the footer.

- [x] Sidebar and routes §app/src/views/*§
- [x] Legacy routes redirect
- [x] Commander and docs updated

## work-board: Work board
stage: delivered · under: desktop/app

Five stage columns (Shape, Plan, Build, Verify, Delivered) read from the Work tables.

- [x] Board reads WorkService.ListWorkCards §app/src/views/milestones.rs§
- [x] Stage change, create, and remove go through ApplyPolter
- [x] Specs table over the same cards

## polter-work-model: Polter format and Work model
stage: delivered · under: core/work

Agents create a roadmap with one apply call; the store, not the text, is the truth.

- [x] Work tables and append-only change log §backend/providers/sqlite/*§
- [x] Codec: decode, lint, plan, apply, encode §backend/domains/polter/*§
- [x] CLI apply, lint, format, query §backend/runtimes/cli/*§
! Removal is explicit and rows are never deleted

## agent-channels: Agent channels
stage: delivered · under: agents/setup

The same Polter grammar reaches agents through MCP, the Claude Code plugin, and AGENTS.md.

- [x] MCP polter.format, polter.query, polter.apply §backend/providers/mcp/*§
- [x] Claude Code skill and lint hook
- [x] Session-scoped AgentRun opened on the first real write

## polter-hints: Duplicate and placement hints
stage: delivered · under: core/work

Non-blocking hints for similar cards, questions, and invariants, by normalization, no embeddings.

- [x] Similarity hints on lint and apply §backend/domains/polter/hints.go§
- [x] Suggest under: for new cards

## single-local-core: Single local core with live sync
stage: delivered · under: core/store

One core owns SQLite; every client attaches to it and sees changes without a reload.

- [x] One core per database, idle exit, build handshake
- [x] Change events from commit hooks
- [x] Desktop, CLI, and MCP attach to the running core
! Only the core opens SQLite

## continuity-loop: Continuity loop
stage: verify · under: cli/commands

Switch between Codex and Claude on Haunt's own development without re-explaining context.

- [x] Handoff records and polterware handoff §backend/runtimes/cli/*§
- [x] polterware status with card, branch, and last handoff
- [x] Session hooks for status and the handoff reminder
- [ ] Measure for two weeks whether context had to be re-explained
? Did the next agent start from the right point without help?

## git-metadata-import: Git metadata import
stage: verify · under: core/git

Read HEAD, branch, and recent commits so delivered tasks match commits on main.

- [x] Read HEAD, branch, and up to 20 first-parent commits §backend/providers/git/*§
- [x] Link commits to tasks by explicit citation
- [x] Show a card's commits with their GitHub links
- [ ] Run the manual Git checklist from docs/future.md (session and import)
! No network calls while reading Git

## claims: Task claims
stage: verify · under: core/work

Two agents never claim overlapping scopes.

- [x] task claim, done, and release §backend/domains/work/*§
- [x] Claim owner shown on the board
! A claimed scope is exclusive per checkout

## inbox: Inbox with real items
stage: verify · under: core/work

Question and Conflict items derived on every read.

- [x] Derived items and blocking flag §backend/domains/inbox/*§
- [x] Decide, delegate, defer, and verify actions
- [x] Sidebar count, status, and polterware inbox
! The Inbox has only Question and Conflict items

## structure-hierarchy-oracle: Structure hierarchy and Oracle
stage: verify · under: core/context

Domain and component nodes above Work cards, plus a budgeted Oracle.

- [x] Node model and derived status §backend/domains/structure/*§
- [x] Multi-repository nodes and projections §backend/domains/projection/*§
- [x] polterware structure and oracle
- [x] Structure canvas and Oracle preview
! Oracle uses no model

## new-feature-flow: New-feature flow
stage: verify · under: core/work

A stepper from Intent through Shape and Contract to Plan, with gates.

- [x] Contract and Plan gates §backend/domains/polter/feature.go§
- [x] polterware feature and verify commands
- [x] Oracle impact shown at Shape

## rule-lifecycle: Rule lifecycle
stage: verify · under: core/work

Proposed, active, under review, replaced, and removed, with history kept.

- [x] Lifecycle states and the replacement chain §backend/domains/work/*§
- [x] Rules page and Rule detail actions
- [x] polterware query rules
! A challenge is never automatic

## architecture-evolution: Architecture evolution
stage: verify · under: core/work

Architecture Change cards, node migration state, and the Structure timeline.

- [x] kind: architecture cards and migrating: on nodes
- [x] structure --at and structure history §backend/domains/structure/*§

## agent-sessions: Agents sessions
stage: verify · under: agents/runs

Live sessions, their claims and branch, and recent handoffs.

- [x] WorkService.ListAgentSessions and the Sessions tab
- [x] CLI status rows for claims and Inbox

## agent-setup: Agent setup
stage: verify · under: agents/setup

The operator chooses what Haunt installs into each agent.

- [x] Embedded Claude Code plugin and per-hook switches §backend/providers/agentsetup/*§
- [x] Codex and other agents: skill file and AGENTS.md line
- [x] Setup doctor
- [ ] Register Cursor, Claude Code, and Codex on this machine
! Nothing requires hooks

## local-build-dogfood: Manage Haunt with its own build
stage: build · under: cli/commands

Run Haunt on its own repository from a local build, and judge every seeded item.

- [x] Test sweep green for Go and TypeScript
- [x] Build the CLI and the unsigned macOS app
- [x] Seed the real Haunt project
- [ ] Open the packaged app and confirm it starts and attaches to the core
- [ ] Connect Cursor, Claude Code, and Codex to the built CLI
- [ ] Sign and notarize the macOS build
? Which seeded cards and Rule statuses are wrong?

handoff:
branch: feat/structure-grounded-sdd
agent: claude-code
goal: Manage Haunt with its own build
done: tests green, CLI and macOS app built, real Haunt project seeded
in_progress: reviewing the seeded project in the app
next: open the packaged app and connect the agents
touched: backend/providers/seed/seed.go

## release-workflow: Desktop release workflow
stage: plan · under: desktop/app

Build and publish the GPUI bundle from a release tag, with its signed update feed.

- [ ] Run tooling/release/bundle.sh on a polterware-v<version> tag
- [ ] Sign the Sparkle appcast and attach the DMG and ZIP to a draft release

## structure-upper-levels: Creating the upper Structure levels
stage: shape · under: core/work

Decide who creates System and Domain nodes.

? Who creates the upper levels? [blocking] (by hand | imported from code | agent-suggested and approved)

## external-task-sources: External task sources
stage: shape · under: core/work

Decide whether Haunt owns tasks or reads them from an issue tracker.

? Does Haunt own tasks or read them from GitHub Issues or Linear? (own | read and link | both)

## default-route: Default route
stage: shape · under: desktop/app

The default route is Inbox today; docs/future.md asks whether Work should be the default.

? Should the default route flip from Inbox to Work?

## pretooluse-enforcement: Light enforcement with PreToolUse
stage: shape · under: agents/setup

Tell an agent that a file is governed by a Rule, before it edits.

! Advisory first, never blocking

## engineering-packs: Engineering packs
stage: shape · under: core/work

Packs that generate questions for the Inbox, never rules.

! A pack adds questions, not rules

## retrieval-measurement: Retrieval measurement
stage: shape · under: core/context

Measure duplicate and commit-link misses on real use before adding local embeddings.

- [ ] Count misses of FTS5 and normalization on this repository
! Embeddings are never the source of truth

## cloud-judge: Cloud Judge
stage: shape · under: cloud/docs

Jev as a Cloud-only Judge: Rule conflict detector, invariant guard, handoff verification.

! Never in the Desktop or the local binary without a new Rule
? Which first check headlines the Guard plan?

## cloud-sync: Cloud sync
stage: shape · under: cloud/docs

Project sync across machines, managed backup, and hosted MCP on the same project model.

? For a teammate on Cloud, does delivered mean on main or in production?

## web-app: Haunt Web App
stage: shape · under: web/site

The authenticated hosted surface. The Website exists; the Web App does not.

! Do not present the Web App as shipped
"#;

/// Fills the checkout placeholders, naming a repository only when that
/// checkout is registered.
pub(super) fn structure_text(has_web: bool, has_cloud: bool) -> String {
    let repo = |name: &str, ok: bool| {
        if ok {
            format!(" · repo: {name}")
        } else {
            String::new()
        }
    };
    STRUCTURE_POLTER
        .replace("{web}", &repo("web", has_web))
        .replace("{cloud}", &repo("cloud", has_cloud))
        .replace('§', "`")
}
