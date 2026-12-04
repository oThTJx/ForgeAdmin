# Forge Admin Design System

## Mode

Operate. The interface should disappear into administration work: clear
hierarchy, dense but readable data, restrained color, and stable interaction
patterns.

## Visual Direction

Forge Admin uses a neutral administrative canvas, deep navy summary surfaces,
and a single accessible cobalt accent. The product should feel precise
and durable rather than decorative. Avoid purple gradients, colored glow halos,
glass effects, and ornamental motion.

## Tokens

- Primary action: `#0958d9`
- Light background: `#f4f7fb`
- Light card: `#ffffff`
- Dark background: `#0a0f1a`
- Dark card: `#111827`
- Muted light text: `#526173`
- Muted dark text: `#cbd5e1`
- Card radius: 16px
- Control radius: 8px
- Motion: 150–220ms for state changes only

## Typography

Use the platform sans stack for all labels, data, buttons, and headings.
Dashboard display headings use 24–30px; operational headings use 16–20px;
table and metadata text uses 12–14px. No gradient text and no display face.

## Layout

- Side navigation for primary operational groups.
- Breadcrumb and persistent multi-tabs for location.
- Page body uses a 12/24px responsive inset.
- Tables own the main task surface; cards group related data rather than every
  individual metric.
- Forms use a 560px drawer with a single column on narrow screens.

## Components

- One primary action per toolbar.
- Table row actions remain text-labeled.
- Filters are explicit field controls, not hidden query syntax.
- Destructive actions use danger styling and confirmation.
- Loading, disabled, empty, error, conflict, and partial-success states are
  required for every asynchronous surface.
- Keyboard focus uses a visible 2px primary outline.

## Accessibility

- Normal text contrast is at least 4.5:1.
- Large text and control boundaries are at least 3:1.
- Target interactive controls at 24px minimum, preferring 32–44px.
- The login and navigation flows must work keyboard-only.
- Motion must not gate focus, reading, or task completion.

