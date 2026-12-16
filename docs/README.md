---
audience: developer
status: active
title: Forge documentation
---

# Forge documentation

Live docs only. Historical research and completed work live under
[`archive/`](archive/README.md); active design/plan pairs live under
[`superpowers/`](superpowers/README.md). Contribution workflow:
[`CONTRIBUTING.md`](../CONTRIBUTING.md); vulnerability reporting:
[`SECURITY.md`](../SECURITY.md).

## Module author reading path

1. [GETTING-STARTED.md](GETTING-STARTED.md) — boot
2. [STANDARDS.md](STANDARDS.md) §0 — vocabulary and ownership (normative)
3. [AUTHORING.md](AUTHORING.md) — which shape to use
4. [MODULE-AUTHORING.md](MODULE-AUTHORING.md) — how to implement
5. [TESTING.md](TESTING.md) — how to prove it

## Start and operate

| Path | Content |
|------|---------|
| [GETTING-STARTED.md](GETTING-STARTED.md) | Prerequisites, Docker/local boot, login, first checks |
| [CONFIGURATION.md](CONFIGURATION.md) | Environment variables, Profile/Bundle precedence, features, secrets |
| [USER-GUIDE.md](USER-GUIDE.md) | Operator workflows for identity, resources, files, messaging, AI, jobs |
| [TROUBLESHOOTING.md](TROUBLESHOOTING.md) | Symptom-to-cause guide for boot, DB, frontend, AI, HTTP, realtime |
| [FRONTENDS.md](FRONTENDS.md) | Single Admin SPA layout, ports, schema generation, e2e |
| [PRODUCT.md](../PRODUCT.md) | Shared product brief (users, brand, principles) |
| [design system](../apps/forge-admin/web/DESIGN.md) | Admin SPA visual/interaction system |
| [apps/forge-admin/README.md](../apps/forge-admin/README.md) | Product host quick reference |
| [deploy/README.md](../deploy/README.md) | Compose, containers, reverse proxy, WS/SSE requirements |

## Build and contribute

| Path | Content |
|------|---------|
| [STANDARDS.md](STANDARDS.md) | **Normative norms for AI + humans** |
| [ADR/README.md](ADR/README.md) | Decision index (status, date, one-line decision) |
| [AUTHORING.md](AUTHORING.md) | Choose CRUD, command, job, event, adapter, or projection |
| [MODULE-AUTHORING.md](MODULE-AUTHORING.md) | Module implementation checklist |
| [AI-COLLABORATION.md](AI-COLLABORATION.md) | AI session protocol, evidence, docs matrix, handoff |
| [TESTING.md](TESTING.md) | Test layers, focused commands, PostgreSQL and AI evidence |
| [PLATFORM-CONTRACTS.md](PLATFORM-CONTRACTS.md) | Contract ownership, compatibility, dependency gates |
| [APPLICATION-LAYOUT.md](APPLICATION-LAYOUT.md) | Host/template layout versus Laravel Rust |
| [ARCHITECTURE.md](ARCHITECTURE.md) | One-page architecture |
| [CONTRACT-EVOLUTION.md](CONTRACT-EVOLUTION.md) | Seam and Capability evolution rules |
| [scripts/ai-authoring/README.md](../scripts/ai-authoring/README.md) | Structural AI-authoring fixtures |

## Domain docs

| Path | Content |
|------|---------|
| [DOMAIN-STRUCTURE.md](DOMAIN-STRUCTURE.md) | Sub-domain boundaries and refactor criteria |
| [MIGRATIONS.md](MIGRATIONS.md) | Versioned migrations, expand-contract, modes |
| [COMMERCE.md](COMMERCE.md) | Mall: merchants, catalog, orders, refunds, settlement |
| [CMS.md](CMS.md) | Pages, banners, announcements, public/member reads |
| [DISTRIBUTION.md](DISTRIBUTION.md) | Referral tree, two-tier commission, withdrawals |

## AI product surfaces

| Path | Content |
|------|---------|
| [AI-PLATFORM.md](AI-PLATFORM.md) | Model gateway, assistant, customer scope, KB, MCP, runs, safety |
| [ops/AI-MODEL-GATEWAY.md](ops/AI-MODEL-GATEWAY.md) | Gateway operations |
| [ops/SEARCH.md](ops/SEARCH.md) | Search grades L0 filter / L1 FTS / L2 external |
| [ADR/026](ADR/026-ai-model-gateway.md) | Gateway decision record |

## Operations and security

| Path | Content |
|------|---------|
| [ops/MULTI-TENANCY.md](ops/MULTI-TENANCY.md) | Tenant isolation grades and author checklist |
| [ops/ENTERPRISE-AUTH.md](ops/ENTERPRISE-AUTH.md) | MFA / WebAuthn / API key surface matrix |
| [ops/AUDIT-CONSISTENCY.md](ops/AUDIT-CONSISTENCY.md) | Audit versus write-path transaction policy |
| [ops/INTEGRATIONS.md](ops/INTEGRATIONS.md) | Vault, HotSwap, provider, and webhook operations |
| [ops/WORKFLOW-TEMPORAL.md](ops/WORKFLOW-TEMPORAL.md) | Temporal adapter operations |
| [ops/OPENAPI-CLIENTS.md](ops/OPENAPI-CLIENTS.md) | OpenAPI export and client generation |
| [ops/BACKUP.md](ops/BACKUP.md) | Database backup, run retention, artifacts |
| [ops/RUNBOOKS.md](ops/RUNBOOKS.md) | Symptom → diagnose → remediate → verify |
| [ops/DASHBOARDS.md](ops/DASHBOARDS.md) | Metrics series, panels, alert thresholds |
| [security/THREAT-MODEL.md](security/THREAT-MODEL.md) | Assets, threats, and mitigations |
| [security/SECURITY-REVIEW.md](security/SECURITY-REVIEW.md) | Security release checklist |
| [kb/faq-public.md](kb/faq-public.md) | Public-help indexing example |
| [kb/sop-operator.md](kb/sop-operator.md) | Operator-only indexing example |

## Release and history

| Path | Content |
|------|---------|
| [ROADMAP.md](ROADMAP.md) | Status snapshot (not normative) |
| [STABILITY.md](STABILITY.md) | API stability grades |
| [RELEASE.md](RELEASE.md) | Release checklist |
| [UPGRADING.md](UPGRADING.md) | Format, MSRV, and dependency upgrades |
| [SUPPORTED-VERSIONS.md](SUPPORTED-VERSIONS.md) | Toolchain and infrastructure floors |
| [superpowers/README.md](superpowers/README.md) | Active programs only; completed work is archived |
| [archive/README.md](archive/README.md) | Historical only; never a current authority |

Agent entry: [`AGENTS.md`](../AGENTS.md).
