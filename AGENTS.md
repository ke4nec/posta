# Repository Guidelines

## Project Structure

Posta targets Windows x64 with Rust and CPUI. `src/app/` owns the desktop application, `src/components/` the reusable UI, `src/mail/` message parsing and `src/platform.rs` Windows integration. Localized strings live in `src/zh.rs` and `locales/`. Bundled resources and prototype EMLs live in `assets/`, and local dependency patches declared via `[patch.crates-io]` live in `vendor/`. Keep unit tests beside the code and integration tests in `tests/`. Process-level E2E tests live in `tests/e2e.rs` with helpers in `tests/support/`; see `docs/e2e.md`. Write local review reports to `docs/reviews/` (ignored by Git).

## Development Commands

Run these commands from the repository root.

- `git status --short` identifies existing changes before you edit.
- `git diff` shows unstaged edits to tracked files.
- `git diff --cached` shows the proposed commit, including newly staged files.
- `git diff --cached --check` checks staged changes for whitespace errors and conflict markers.

Use Windows 10/11 x64, Rust 1.97.1 (stable MSVC, rustfmt and clippy), Visual Studio C++ build tools and the Windows SDK. Cargo resolves the pinned dependencies in Cargo.lock. Measurements below are from the M0 Windows 11 machine.

- `cargo build --locked --release` builds `target/release/posta.exe`.
- `cargo build --locked --profile dist` builds `target/dist/posta.exe` with the size-optimized profile that the installer and the Release workflow use.
- `& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\MSBuild.exe" packaging\build.proj /nologo /v:minimal` runs the `dist` build, then uses .NET Framework 4.x MSBuild and csc to build and verify the two embedded x64 executables in `target/release/PostaSetup.exe`.
- `cargo run --locked` launches Posta. `cargo run --release --locked -- assets/mail/trip.eml` opens an EML.
- `.\scripts\watch.ps1` (PowerShell 7+) or double-clicking `scripts\watch.bat` watches `src/`, `locales/`, `assets/`, `vendor/`, `Cargo.toml`, and `Cargo.lock` and automatically rebuilds and restarts Posta (supports `-Release`, `-DebounceMs`, and trailing app arguments such as `assets/mail/trip.eml`).
- `cargo test --locked mail::tests` runs the parser subset (0.35 s warm).
- `cargo test --locked` runs the quick regression suite (5.21 s build and 0.66 s tests after edits).
- `cargo fmt --check` and `cargo clippy --locked --all-targets -- -D warnings` check source quality; add `--features e2e-test` to lint the E2E harness as well.
- `.\scripts\e2e.ps1` runs the out-of-process Windows UI Automation E2E suite (`cargo test --locked --features e2e-test --test e2e -- --test-threads=1`). It needs an interactive desktop, uses a temporary data directory, session-only credentials and loopback TLS mail servers, and writes screenshots to `target/e2e/`. The `e2e-test` feature is never enabled in release builds. Use `-Filter <name>` for a single case and `-IncludeIgnored` for the slow cases that wait on real backoff. See `docs/e2e.md`.
- `cargo test --locked --release -- --include-ignored --nocapture --test-threads=1` runs the full Release suite including the two 60-second scrolling runs and 30-sample mailbox timings, renders UI samples in target and exercises a session-only synthetic Windows credential that the test deletes.

## Coding Style and Naming

Follow the language’s standard formatter for indentation and spacing. Document any project-specific settings alongside the formatter and linter configuration. Use consistent names for the same domain concept across modules. Validate external input at the boundary that accepts it. Explain unusual constraints in comments.

## Testing Guidelines

Use Rust tests and cpui-test. Name tests after the behavior they verify, such as `rejects_empty_input`. For a bug fix, reproduce the failure and add a regression test when existing checks would miss it. For documentation changes, check paths, commands, and Markdown formatting.

## Commits and Pull Requests

Use Conventional Commits with a lowercase type, optional scope, and Chinese summary, for example `docs: 添加贡献指南`. Keep the subject within 72 characters and omit the final period. Explain the motivation and compatibility impact in Chinese. Use `Closes #123` in the footer when applicable.

Keep each pull request focused on one change. Describe the behavior affected, link related issues, and report verification commands, results, and remaining gaps. Include screenshots for visible UI changes.

## Agent Workflow

Communicate in Chinese by default. Preserve existing edits. Write review reports only under `docs/reviews/` (ignored by `.gitignore`); never track, stage, or commit review reports in Git. Commit only on explicit request and obtain separate confirmation before pushing.
