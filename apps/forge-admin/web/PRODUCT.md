# Forge Admin

## Register

product

## Product

Forge Admin is the reference administration product built on the Forge Rust
kernel. It gives operations teams a single place to manage identity, access,
organization structure, audit, jobs, files, orders, and CRM records while
allowing engineering teams to compose the same backend into smaller Profiles.

## Users

- Operators who manage users, roles, departments, sessions, and audit trails.
- Business teams who work with orders and CRM records.
- Developers who add a first-class Module and register its typed Contributions.
- Platform engineers who deploy Admin, API-only, or worker Profiles.

## Core Jobs

1. Sign in securely and see only permitted entries and actions.
2. Find, filter, inspect, create, and update operational records.
3. Recover mistakes through recycle bin, optimistic locking, and clear errors.
4. Understand login, service, and background-job health.
5. Author Modules with the same conventions as the shipped system.

## Brand Personality

Precise, durable, calm. The shell should feel like a trustworthy operations
console (FastAPI Admin / Ant Design Pro class), not a marketing site.

## Anti-references

- Purple-on-white SaaS gradients and glow halos
- Ornamental glassmorphism and display fonts in data UI
- Nested card grids and hero-metric template clutter
- Extension / plugin marketplace chrome

## Product Commitments

- Authorization is enforced by the backend and fails closed.
- Destructive actions are explicit and auditable.
- Tables prioritize scanability and predictable controls over decoration.
- Light and dark themes preserve task clarity and accessibility.
- Navigation is organised by operator domain, not by implementation package.
- Internal field names, permission codes, and developer documentation never
  substitute for operator-facing labels.
- Composition vocabulary is Module, Bundle, Profile, Seam, and Contribution.

## Out of Scope

- A visual low-code data-model studio.
- A second Admin frontend shell.
- Embedded Temporal History or Langfuse-equivalent trace storage.
- Dynamic Extension or plugin ecosystems.
