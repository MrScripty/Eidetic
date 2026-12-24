# ui/src/lib/components/common

## Purpose
Small controls that more than one part of the interface uses.

## Contents
| File/Folder | Description |
|-------------|-------------|
| `Menu.svelte` | A button with a keyboard-operable menu. |
| `ConfirmDialog.svelte` | The question held by `confirmation.svelte.ts`. |
| `ShortcutsDialog.svelte` | Every keyboard shortcut. |

## Problem
Menus and dialogs need the same focus and Escape behaviour everywhere.

## Constraints
- Native `dialog` elements trap focus and give it back.

## Decision
Keep only controls with more than one possible owner here.

## Alternatives Rejected
- A component library: three controls do not justify the dependency.

## Invariants
- A confirmation names the thing and what is lost, and focuses the safe answer.
- The shortcut list matches the registered shortcuts.

## Revisit Triggers
- A fourth shared control needs shared behaviour.

## Dependencies
**Internal:** `$lib/stores/confirmation.svelte.js`.
**External:** Svelte only.

## Related ADRs
- `ADR-004` page editor.

## Usage Examples
```ts
if (await confirm({ title: 'Delete this clip?', message: '...', action: 'Delete' })) remove();
```
