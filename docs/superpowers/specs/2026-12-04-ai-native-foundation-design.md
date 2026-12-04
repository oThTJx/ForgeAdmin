# AI-Native Foundation Design

**Date:** 2026-12-04

## Intent

Forge should be a foundation for building real software by having AI write
project-specific production code, not a low-code CRUD generator and not a
fixed template system that happens to call an LLM.

The foundation must make AI-authored code:

- composable;
- inspectable;
- secure by default;
- independently testable;
- upgradeable over time;
- callable by humans, services, and agents.

## Professional Assessment

The stated direction is mostly correct:

- Fixed table-to-API and template generators are too rigid for heterogeneous
  business behavior.
- AI should be able to create simple CRUD, custom commands, state machines,
  approvals, policies, events, jobs, adapters, and tests as the business
  requires.
- CRUD remains a valid product-level implementation choice; it should not be
  the foundation's central abstraction.

One correction is necessary:

> A foundation without explicit contracts would merely be a collection of
> AI-written code. It would compile, but not reliably compose.

The foundation must also avoid a second conceptual error: capability contract
metadata is not the same thing as a Seam, a Contribution, or a Tool projection.
The ontology must be fixed before implementation:

> ADR-021 remains the authoritative top-level vocabulary: Module / Bundle /
> Profile / Seam / Contribution. "Capability" in this design is subordinate
> contract metadata carried by a Contribution. It is not a new top-level
> composition noun and does not revive `crates/capabilities/`.

```text
Module
  owns one or more Contributions

Contribution
  registers concrete runtime artifacts and a CapabilityBinding

Capability contract metadata
  a stable invokable command, query, or event contract described and bound by a
  Module Contribution

Seam
  a dependency contract between Modules

Projection
  HTTP, Admin, CLI, or Agent Tool surface that references a Capability
```

An Agent Tool is a projection, not a capability contract kind.

AI-generated code still needs deterministic boundaries. The correct model is:

```text
AI authors code
  → code declares Modules, Seams, Contributions, Capabilities, Policies
  → compile/runtime validation derives machine-readable descriptors
  → Profiles compose validated capabilities
  → HTTP, Admin, CLI, and Agent tools are projections
```

Descriptors are outputs of real code and architecture. They are not a second
hand-written source of truth and not input to a business-code generator.

A capability descriptor and its invokable binding must be registered as one
atomic contribution inside `CapabilityContribution`. This prevents a declared
contract from existing without a handler or a handler from existing without a
descriptor. Existing Router, Job, Migration, AdminResource, and Provider
contributions remain valid compatibility projections and are not required to
adopt capability metadata in the first phase.

## Goals

1. Make adding a Module possible without editing an Admin God Assembler.
2. Support both simple CRUD and non-CRUD capabilities under the same composition
   model.
3. Make capability identity, effects, permissions, idempotency, approvals, and
   trace behavior machine-readable without introducing a second protocol.
4. Give AI a fast, deterministic feedback loop through compiler diagnostics,
   contract checks, conformance suites, and executable examples.
5. Keep runtime behavior deterministic; no production request may rely on
   prompt-generated API, SQL, or authorization logic.
6. Ensure Admin, Agent, HTTP, and future projections consume the same
   capability contracts.
7. Preserve Postgres, Temporal, OTel, and object storage as external
   infrastructure boundaries.

## Non-Goals

- Table introspection as the authority for APIs or permissions.
- A visual schema builder or no-code data platform as the foundation.
- A fixed Form/Table DSL that every business must fit.
- Runtime LLM generation of endpoints, SQL, or policy decisions.
- Dynamic native ABI loading or a revived Extension system.
- A second ORM, HTTP framework, Temporal implementation, or Langfuse clone.

## Anti-Goals

The design fails if:

- an AI-authored Module must modify the Kernel or host wiring;
- a non-CRUD capability cannot be expressed without bypassing contributions;
- descriptors drift from compiled Modules;
- capability discovery uses a hand-maintained second catalog;
- Agent tools can invoke effects that are not declared, authorized, or traced;
- ordinary CRUD generation becomes the only supported path;
- generated code cannot be reviewed, tested, and versioned as normal source.

## Approaches Considered

### A. Metadata Runtime

Treat fields, resources, forms, and actions as runtime metadata, similar to a
headless data platform.

Benefits:

- uniform UI and API;
- fast simple-resource onboarding;
- strong central validation.

Rejected as the foundation model because it constrains heterogeneous business
semantics and encourages reflection or generators as the primary path.

### B. AI-Filled Generator

Have AI populate a manifest, which fixed scripts turn into APIs and pages.

Benefits:

- predictable output;
- easier validation.

Rejected because it is still template generation. Business-specific behavior
becomes configuration escape hatches or generated-code patches.

### C. Code-First AI Authoring With Derived Contracts

AI writes ordinary Rust, SQL, TypeScript, and tests under strong architecture.
Compilation and registration derive descriptors; conformance and profiles
validate composition; Admin and Agent surfaces are projections.

Selected because it preserves dynamic business expression while keeping the
runtime and security model deterministic.

## Architecture

### Foundation Core

- Kernel lifecycle and DI
- Module graph and Seam topology
- typed Contribution slots
- generic capability ownership references
- cancellation and graceful shutdown
- contract versioning and conformance

The Kernel owns generic Module/Seam/Contribution mechanics. Detailed capability
catalog construction belongs to composition or Profile assembly and may depend
on `forge-contracts`; the Kernel must not depend on `forge-contracts`.

### Optional Runtime Capabilities

- identity and session
- authorization and row/field policy
- data access
- jobs and schedules
- events and outbox
- object storage
- workflow adapters
- Agent runtime
- observability

### Product Projections

- HTTP/OpenAPI
- Admin UI
- CLI
- Agent tools
- event consumers

### Authoring Layer

- standards and examples
- executable conformance
- diagnostics
- machine-readable inspect output
- migration and compatibility rules

## Required Contracts

### Module

Must expose a stable id, version, dependencies, required/provided Seams, and
lifecycle.

### Capability Contract Metadata

Must identify:

- stable capability id and version;
- command/query/event kind;
- input and output schema reference with schema version/checksum;
- named policy requirements plus explicit permission/obligation composition;
- effect class;
- idempotency and approval requirements;
- audit and trace metadata.

Capability registration is atomic with binding:

```text
CapabilityContribution
  descriptor + invokable binding
```

Catalog construction requires both. A descriptor-only list is invalid.

JSON invocation is a Projection boundary only. Module internals remain typed Rust
handlers. Input and output JSON must be validated against the referenced
`SchemaRef` before invocation. Runtime SQL, authorization, or business behavior
must never be generated from JSON or an LLM.

Event capability metadata describes a versioned publishable event contract and
optional consumer projection. It does not replace `JobHandlerContribution`,
`forge-events`, or the outbox mechanism.

### Projection

HTTP, Admin, CLI, and Agent Tool projections reference capabilities; they do not
own separate business semantics.

```text
ProjectionDescriptor
  projection kind
  capability id + version
  projection-specific rendering or routing metadata
```

`Tool` belongs to ProjectionKind, not CapabilityKind.

### Frozen Error and Diagnostic Codes

These codes are defined before implementation and are shared by inspection,
preflight, and runtime diagnostics:

```text
CAPABILITY_UNKNOWN
CAPABILITY_DUPLICATE
CAPABILITY_OWNER_CONFLICT
CAPABILITY_VERSION_INCOMPATIBLE
CAPABILITY_BINDING_MISSING
CAPABILITY_POLICY_UNKNOWN
CAPABILITY_SCHEMA_INVALID
CAPABILITY_SCHEMA_VERSION_UNSUPPORTED
CAPABILITY_EFFECT_CONTRACT_INVALID
PROJECTION_CAPABILITY_MISSING
PROJECTION_KIND_UNSUPPORTED
INSPECT_SCHEMA_VERSION_UNSUPPORTED
```

### Contribution

Every contribution must declare its owner and capability. Unknown or duplicate
contributions fail before side effects.

### Policy

Policy decisions must remain explicit and testable. AI may author policy code
and tests, but runtime authorization never depends on an LLM judgement.

Capabilities may reference named policy requirements, approval policies, and
scope rules. A flat permission-code list alone is insufficient.

### Evidence

Module conformance must prove:

- graph/Seam validity;
- lifecycle and shutdown;
- authorization failures;
- idempotency;
- transaction and audit behavior;
- observability propagation;
- projection consistency.

## Development Loop

1. AI reads business context and existing architecture.
2. AI proposes Module boundaries and capabilities.
3. AI writes source, migrations, policies, projections, and tests.
4. `forge check`, compiler, clippy, tests, and conformance verify the change.
5. AI repairs diagnostics and supplies domain-level tests.
6. Human review focuses on business choices, security, and contract evolution.
7. Code is shipped as a normal deterministic artifact.

## Success Measures

- A new Module can be added without editing the Kernel or Admin host wiring.
- Simple CRUD and an approval workflow both fit the same composition model.
- A capability is visible consistently to HTTP, Admin, and Agent projections.
- A capability catalog is derived from atomic descriptor/binding
  contributions, with no hand-maintained catalog.
- `forge inspect --json` has a versioned schema and deterministic output.
- Profile preflight catches graph, Seam, capability, and contract errors before
  migrations or listener startup.
- Removing a Module leaves no host edits, implicit handlers, or orphaned
  descriptors.
- AI-authored code passes the same gates as human-authored code.
- Third-party Modules can be developed outside the repository using a published
  authoring/test contract.
- Clean-repository AI acceptance scenarios add both simple CRUD and non-CRUD
  capabilities without editing the Kernel or Profile host wiring.

## Addendum: MCP Projection (0.2)

**Decision (2026-12-04):** MCP tools and an approval-gated assistant enter 0.2.
The review found that `AdminResourceSpec` is already a tool schema in disguise;
this addendum fixes the projection contract before implementation.

### Projection kind

`ProjectionKind` gains `mcp-tool`. An MCP tool is a projection of an existing
Admin resource, not a new business surface.

| Tool | Capability | Effect |
|------|------------|--------|
| `admin.list_resources` | enumerate authorized resources | read |
| `admin.describe_resource` | field/filter/permission metadata | read |
| `admin.query_records` | list with declared filters | read |
| `admin.get_record` | single record by id | read |

Write tools are out of scope for 0.2. A future write tool must reference an
approval policy and an idempotency contract before it can be registered.

### Derivation and invariants

- The input schema is derived from `AdminResourceSpec` (`fields`, `filters`,
  `permissions`); a hand-written tool list is a defect.
- Filter fields and operators are enums taken from the spec; unknown values are
  rejected, never coerced or ignored.
- Tool results pass through field and scope obligations: unauthorized fields are
  omitted, unauthorized records are absent, and an unauthorized resource id is
  an explicit error rather than an empty result.

### Transport and identity

- **stdio first:** `forge-mcp --actor <user-id>` for a local operator. The actor
  is explicit; there is no ambient "admin" identity.
- **HTTP second:** `POST /mcp` (streamable HTTP) behind the existing session
  cookie, same-origin policy, per-session rate limit, and the shared error
  envelope. Feature `mcp-http`, off by default.
- Every invocation writes one audit row `mcp.tool_call` with actor, tool,
  resource, decision, and transport. No silent tool calls.

### Assistant

- The assistant is a client of the same tool registry and the same policy path;
  it never receives raw SQL or a bypass credential.
- Read tool calls run inline. Write intents return a server-generated
  `pending_approval` bound to the actor with a TTL; execution requires the
  approval id plus the underlying write permission and is idempotent.
- Model access is feature-gated and unconfigured by default; a missing key
  disables the route rather than degrading to an unauthenticated one.

### Acceptance for the addendum

1. Adding a resource in Rust adds its tools after restart with no manual edits.
2. An actor without `resource.read` gets an explicit error and leaves an audit
   row; no record data appears in the error.
3. A feature-off build contains no MCP route, no MCP dependency, and no
   assistant endpoint.
4. Replaying the three transcripts (read, refused write, approved write)
   produces identical tool-call sequences.
