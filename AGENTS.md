# Repository Guidelines

## Project Structure

`posta` is a new repository. When adding the first module, follow the chosen language’s standard layout. If the toolchain leaves placement open, use `src/` for source code, `tests/` for automated tests, and `assets/` for runtime resources. Keep test fixtures beside the tests that use them. Create directories as they become necessary.

## Development Commands

Run these commands from the repository root.

- `git status --short` identifies existing changes before you edit.
- `git diff` shows unstaged edits to tracked files.
- `git diff --cached` shows the proposed commit, including newly staged files.
- `git diff --cached --check` checks staged changes for whitespace errors and conflict markers.

Build, local run, and test commands are pending toolchain selection. Document the exact commands and prerequisites here when introducing the first runnable module.

## Coding Style and Naming

Follow the language’s standard formatter for indentation and spacing. Document any project-specific settings alongside the formatter and linter configuration. Use consistent names for the same domain concept across modules. Validate external input at the boundary that accepts it. Explain unusual constraints in comments.

## Testing Guidelines

The repository has no test framework or coverage threshold yet. Name tests after the behavior they verify, such as `rejects_empty_input`. For a bug fix, reproduce the failure and add a regression test when existing checks would miss it. For documentation changes, check paths, commands, and Markdown formatting.

## Commits and Pull Requests

Use Conventional Commits with a lowercase type, optional scope, and Chinese summary, for example `docs: 添加贡献指南`. Keep the subject within 72 characters and omit the final period. Explain the motivation and compatibility impact in Chinese. Use `Closes #123` in the footer when applicable.

Keep each pull request focused on one change. Describe the behavior affected, link related issues, and report verification commands, results, and remaining gaps. Include screenshots for visible UI changes.

## Agent Workflow

Communicate in Chinese by default. Preserve existing edits. Commit only on explicit request and obtain separate confirmation before pushing.
