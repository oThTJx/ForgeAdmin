/**
 * Layer rules for the admin SPA.
 *
 * Target layering (see docs/superpowers/specs/2026-12-10-admin-frontend-architecture-design.md):
 *
 *   app → layout → ui → runtime → core → spec
 *   modules may use core/runtime/ui, never app/layout
 *
 * Every rule is `warn` on purpose: the repository still has legacy edges, so
 * this config is a ratchet, not a wall. Task 30 (`check:layers` error mode)
 * flips them once the migration is done.
 *
 * Rules that target `src/modules/**` are vacuous until the pages move there in
 * S3; they are declared early so the first violating import fails immediately.
 */

/** @type {import('dependency-cruiser').IConfiguration} */
module.exports = {
  forbidden: [
    {
      name: "no-circular",
      severity: "warn",
      from: {},
      to: { circular: true },
    },
    {
      name: "no-app-from-below",
      severity: "warn",
      comment: "Only app/ may depend on app/.",
      from: { pathNot: "^src/app/" },
      to: { path: "^src/app/" },
    },
    {
      name: "spec-no-outbound",
      severity: "warn",
      comment: "spec/ is the generated contract layer; it imports nothing from above.",
      from: { path: "^src/spec/" },
      to: { pathNot: "^src/spec/" },
    },
    {
      name: "core-no-above",
      severity: "warn",
      from: { path: "^src/core/" },
      to: { path: "^src/(modules|runtime|ui|layout|app)/" },
    },
    {
      name: "runtime-no-above",
      severity: "warn",
      from: { path: "^src/runtime/" },
      to: { path: "^src/(ui|layout|app)/" },
    },
    {
      name: "runtime-no-modules",
      severity: "warn",
      comment:
        "The registry is the single window that may see every page module; nothing else in runtime/ may.",
      from: { path: "^src/runtime/", pathNot: "^src/runtime/registry\\.ts$" },
      to: { path: "^src/modules/" },
    },
    {
      name: "meta-thin",
      severity: "warn",
      // A meta.ts describes a page: key, archetype and a loader. It may name its
      // own page (a dynamic import, so no eager cost) but must never pull UI in.
      comment: "A page's meta.ts must not import UI, layout or app code.",
      from: { path: "^src/modules/.*/meta\\.ts$" },
      to: { path: "^src/(ui|layout|app)/" },
    },
    {
      name: "ui-no-above",
      severity: "warn",
      // Layer order is app -> layout -> ui -> runtime -> core -> spec, so ui may
      // use runtime and core; only modules, layout and app are upward.
      from: { path: "^src/ui/" },
      to: { path: "^src/(modules|layout|app)/" },
    },
    {
      name: "layout-no-above",
      severity: "warn",
      from: { path: "^src/layout/" },
      to: { path: "^src/(modules|app)/" },
    },
    {
      name: "modules-no-app-layout",
      severity: "warn",
      comment: "Pages never reach into the shell; the shell renders them.",
      from: { path: "^src/modules/" },
      to: { path: "^src/(app|layout)/" },
    },
    {
      name: "no-refinedev",
      severity: "error",
      comment: "Refine has been removed; do not reintroduce @refinedev/*.",
      from: {},
      to: { path: "node_modules/@refinedev/" },
    },
  ],
  options: {
    doNotFollow: { path: "node_modules" },
    tsConfig: { fileName: "tsconfig.json" },
    exclude: { path: "^tests/|\\.test\\.tsx?$" },
    enhancedResolveOptions: {
      exportsFields: ["exports"],
      conditionNames: ["import", "require", "node", "default"],
    },
  },
};