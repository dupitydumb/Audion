# Audion Project Working Instructions

This is Audion: a music player for Windows and Android. Study the existing code and documentation before making changes. Do not invent requirements, functionality, or test results.

## Project Architecture

The app is built around a local music library and runs as a Tauri 2 application. The interface is written in Svelte 5, SvelteKit, and TypeScript; the native part is in Rust. SvelteKit is built as a static SPA without server-side rendering (svelte.config.js, src/routes/+layout.ts). Windows, Android, Linux, macOS, and iOS are the target platforms; do not assume the code behaves identically across them without verifying.

## Boundaries and Code Layout

* **src/routes/** — the root screen and shared app initialization. Do not move domain logic here if it belongs in an existing service or store.
* **src/lib/components/** — UI components; **src/lib/stores/** — shared state and actions; **src/lib/services/** — interaction with app capabilities and external services; **src/lib/utils/** — helper functions. Use existing modules and their conventions before creating new ones.
* **src/lib/api/tauri.ts** and neighboring API modules connect the interface to the native side. Reuse existing wrappers and types; changes to command and event contracts must be coordinated on both sides at the same time.
* **src-tauri/src/lib.rs and main.rs** — entry points and wiring of native functionality. **commands/** exposes Tauri commands; domain logic lives in the corresponding modules, including **audio/**, **scanner/**, **db/**, **sync/**, and **integrations/**. Preserve this boundary and do not turn command handlers into a place for unrelated logic.
* **src-tauri/src/audio/** handles the native audio engine, decoding, and output; **scanner/** handles file discovery and metadata; **db/** handles SQLite, the schema, queries, and migrations. The database is stored in the app's data directory. When changing data, preserve compatibility with existing libraries and provide a migration.
* **src/lib/plugins/** and **src-tauri/src/commands/plugin.rs** implement the extension system; themes and skins use the existing stores and services. Respect plugin contracts, permissions, and the PLUGINS.md documentation, and do not bypass existing security checks.
* Android-specific code is also located in **src-tauri/gen/android/** and **src-tauri/src/android_auto/**; iOS-specific code is in **src-tauri/gen/ios/**; desktop integrations (Windows, Linux, macOS) are in **src-tauri/src/integrations/** with platform restrictions. Preserve the relevant cfg attributes, permissions, and platform lifecycle.

## Theme and UI Consistency Rules

When creating new UI elements or components, ensure visual consistency across the entire app:

1. **Use CSS Custom Properties from the Design System** — Reference variables defined in `src/app.css` or `src/lib/styles/design-tokens.css` (e.g., `--accent-primary`, `--bg-base`, `--text-primary`, `--radius-md`, `--spacing-lg`). Never hardcode colors, spacing, or radii.

2. **Leverage Existing Component Primitives** — Before writing custom markup, check `src/lib/components/` for reusable primitives (Button, Icon, Card, Input, Select, Modal, Toast, Tooltip, Avatar, Badge, Slider, Toggle). Extend or compose them instead of duplicating.

3. **Follow the Spacing Scale** — Use `--spacing-*` tokens (xs, sm, md, lg, xl, 2xl, 3xl). Do not invent arbitrary pixel values.

4. **Respect Typography Scale** — Use `--font-size-*` and `--font-weight-*` tokens. Text colors must come from `--text-primary`, `--text-secondary`, `--text-subdued`, `--text-on-accent`.

5. **Border Radius Consistency** — Use `--radius-sm`, `--radius-md`, `--radius-lg`, `--radius-full`, `--radius-xl`. Match the radius used by adjacent components.

6. **Elevation and Shadows** — Use `--shadow-sm`, `--shadow-md`, `--shadow-lg`, `--shadow-xl` for depth. Do not write custom `box-shadow` values.

7. **Transitions** — Use `--transition-fast`, `--transition-normal`, `--transition-slow` for consistent motion.

8. **Dark Mode First** — All color tokens are defined for both light and dark modes in `:root` and `@media (prefers-color-scheme: dark)`. Test new components in both themes.

9. **Mobile/TV/Tablet Breakpoints** — Use existing media queries: `:global(html.layout-mobile)`, `:global(html.layout-wide-mobile)`, `:global(html.layout-tv)`. Do not add custom `@media` queries.

10. **Focus States** — Always include `:focus-visible` styles using `--accent-primary` for outline color and `--radius-sm` for outline-offset. Ensure keyboard navigation works.

11. **High Contrast / Accessibility** — Respect `prefers-contrast: more` and `prefers-reduced-motion`. Ensure 4.5:1 contrast ratio for text.

12. **Icon Usage** — Use the `Icon` component from `$lib/components/Icon.svelte` with the `lucide` icon set. Do not inline SVGs or use other icon libraries.

13. **Component Structure** — New Svelte components should follow the existing pattern: `<script>`, markup, `<style>` with scoped classes. Export TypeScript interfaces for props.

## Tool Usage Rules (for External AI Models)

This project uses **Claude Code CLI** with a structured tool-calling system. When working on this codebase, you must use the provided tools correctly:

1. **Never type tool calls as shell commands** — Do not run `:CLAUDE_TOOL_INPUT`, `:READ`, `:WRITE`, `:EDIT`, `:GREP`, `:GLOB`, `:BASH`, `:TASK`, `:WEBSEARCH`, etc. as PowerShell/cmd commands. These are not shell commands; they are internal tool invocations handled by the Claude Code runtime.

2. **Use the tool calling mechanism** — The Claude Code runtime intercepts tool calls automatically. You simply invoke tools through the function-calling interface (the `functions.*` namespace). Example:
   - Correct: `Read({ file_path: "src/lib/stores/settings.ts" })`
   - Wrong: Running `Read src/lib/stores/settings.ts` in terminal
   - Wrong: Typing `:READ src/lib/stores/settings.ts` in PowerShell

3. **Bash tool is for shell commands only** — Use `Bash({ command: "..." })` to run actual shell commands (git, npm, cargo, etc.). Do not use it to simulate tool calls.

4. **File paths must be absolute** — All file operations (`Read`, `Write`, `Edit`, `Glob`) require absolute paths from the workspace root (e.g., `G:\audion\src\lib\stores\settings.ts`).

5. **Tool errors are not shell errors** — If you see `The term ':CLAUDE_TOOL_INPUT' is not recognized as the name of a cmdlet`, you are incorrectly typing tool syntax into PowerShell. Stop and use the function-calling interface instead.

6. **No manual tool prefixes** — Do not prefix messages with `tool:`, `function:`, or similar. The runtime handles dispatch automatically.

7. **Sequential vs parallel** — Independent tool calls can be batched in one response for parallel execution. Dependent calls must be sequential.

8. **Respect tool contracts** — Each tool has a specific schema (parameters, required fields). Pass arguments matching the schema exactly.