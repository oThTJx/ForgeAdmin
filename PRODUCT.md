---
audience: product
status: active
title: Product
---

# Product

## Register

product

## Users

Forge Admin is used by operators, implementation engineers, and administrators who configure and run a typed Rust/Postgres business platform. They work in a dense desktop administration surface, often under time pressure, and need to distinguish saved configuration from configuration that has been validated and is actually serving traffic.

## Product surfaces

- **Forge Admin** (`apps/forge-admin/web`) — reference administration product;
  see [`apps/forge-admin/web/PRODUCT.md`](apps/forge-admin/web/PRODUCT.md) for
  its jobs, commitments, and out-of-scope list.
- **Profiles** — API-only and worker deployments compose the same backend.

## Product Purpose

Forge Admin turns platform contracts into operable product surfaces. Infrastructure configuration must let an operator connect providers, verify them honestly, enable one default provider per capability, observe downstream events, recover from failures, and retain a safe audit trail.

## Brand Personality

Precise, calm, trustworthy. The interface should feel like an experienced operations console: direct labels, restrained color, clear state transitions, and no decorative ambiguity.

## Anti-references

Avoid raw key/value dumps presented as forms, fake green health indicators, card grids without workflow hierarchy, configuration pages that hide destructive consequences, and admin consoles whose visual vocabulary changes from page to page.

## Design Principles

1. Make state truthful: saved, validated, enabled, degraded, and failed are distinct states.
2. Make the next safe action obvious without hiding advanced controls.
3. Prefer one predictable configuration workbench over five bespoke page implementations.
4. Keep secrets write-only and make rotation, clearing, and audit visible without exposing values.
5. Let category-specific operational evidence live beside the configuration it explains.

## Accessibility & Inclusion

Target WCAG 2.2 AA. All controls need keyboard access, visible focus, associated labels, non-color state cues, readable contrast in light and dark themes, and responsive form layouts that do not rely on hover.
