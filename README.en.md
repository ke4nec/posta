<p align="center">
  <img src="assets/logo.png" alt="Posta logo" width="96" height="96">
</p>

<h1 align="center">Posta · Email Client for Windows</h1>

<p align="center">Open-source desktop email client for Windows: multiple accounts, IMAP / POP3 / SMTP, offline access, and a native UI written in Rust</p>

<p align="center">
  <a href="README.en.md">English</a> · <a href="README.md">简体中文</a>
</p>

<p align="center">
  <img alt="platform: Windows 10+ x64" src="https://img.shields.io/badge/platform-Windows%2010%2B%20x64-0068d6">
  <img alt="Rust: 1.97 (MSVC)" src="https://img.shields.io/badge/Rust-1.97%20MSVC-dea584">
  <img alt="release: 0.1.0 candidate" src="https://img.shields.io/badge/release-0.1.0%20candidate-ea9a3e">
  <img alt="license: MIT" src="https://img.shields.io/badge/license-MIT-green">
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#install-and-run">Install</a> ·
  <a href="#data-and-privacy">Privacy</a> ·
  <a href="#project-status">Status</a> ·
  <a href="#contributing">Contributing</a>
</p>

## About

Posta is an open-source email client for Windows 10 and 11, written in Rust with [CPUI](https://github.com/DEEIX-AI/cpui/). It connects directly to your own mail servers over standard protocols — IMAP and POP3 for receiving, SMTP for sending — so it works with QQ Mail, NetEase 163 / 126 / yeah, Aliyun Mail, iCloud, Gmail, Fastmail, company mail servers, and anything else that speaks those protocols.

If you keep separate addresses for personal mail, work and newsletters, Posta brings them together in one unified inbox. Every message shows which account it arrived through, and replies automatically use that account's identity and signature. Mail is cached locally, so you can keep reading, searching and organizing it offline.

There is no Posta account to sign up for, and your mail travels only between your computer and your mail servers.

The interface is available in Simplified Chinese and English, follows the Windows display language on first launch, and can be switched from the title bar or settings.

**Highlights**

- **Native UI, no WebView**: The whole app is compiled Rust. It embeds no WebView2 or any other browser engine; HTML messages are sanitized in Rust into a structured document and drawn natively by CPUI.
- **Multiple accounts without identity mix-ups**: Each account syncs and fails on its own, so one expired app password never takes the others down. Replies and forwards stay on the account the message arrived through, and sending from a different account asks for confirmation.
- **Offline first**: Read, search, compose and organize without a connection. Pending changes are reconciled against the server one by one when you are back online.
- **Reliable sending**: The outbox tracks every recipient separately, retries temporary failures, and never submits the same message twice after a crash or a dropped connection.
- **Private by default**: TLS is mandatory, credentials live in Windows Credential Manager, remote images and tracking requests are blocked by default, and there is no telemetry.

## Screenshots

| Light theme | Dark theme |
| --- | --- |
| ![Posta's unified inbox and reading pane in the light theme](docs/images/inbox-light.png) | ![Posta's unified inbox and reading pane in the dark theme](docs/images/inbox-dark.png) |

| Collapsible compose panel | Advanced search |
| --- | --- |
| ![Posta's collapsible compose panel](docs/images/compose.png) | ![Posta's advanced search panel](docs/images/advanced-search.png) |

The screenshots are rendered by the regression suite using bundled sample messages and simulated headers.

## Features

### Accounts and protocols

- **Unified inbox across accounts**: The inbox view aggregates every account's inbox (excluding spam and trash), with the folder tree of each account below it. Each account has its own short name, color, display name, signature, notification and sync settings.
- **Provider presets**: Type an address and Posta fills in the servers, ports and encryption for QQ Mail (`qq.com`, `foxmail.com`), NetEase (`163.com`, `126.com`, `yeah.net`), Aliyun Mail (`aliyun.com`), iCloud (`icloud.com`, `me.com`), Gmail and Fastmail. Anything else can be configured manually with IMAP or POP3 + SMTP.
- **Setup wizard**: Receiving and sending are tested separately before saving, with per-step progress and actionable messages in the current interface language (network or proxy, certificate, authentication, service not enabled, OAuth-only). Failed checks can be retried in place, and you can save a working receive setup while sending is still pending.
- **Authentication**: Passwords and app passwords are supported, and receiving and sending may use different credentials. Credentials can be stored in Windows Credential Manager or kept in memory for the current session only. Providers that only offer OAuth 2.0 are detected and explained; see [current limitations](#current-limitations).
- **IMAP**: Speaks IMAP4rev1 and enables IDLE, MOVE, UIDPLUS and other extensions as the server allows. It sends the IMAP ID command before login for compatibility with Chinese providers such as NetEase, and fully supports Modified UTF-7 folder names. The first sync fetches the newest 50 inbox headers, then indexes the configured window (90 days by default) in the background; bodies and attachments download on demand.
- **POP3**: Downloads whole messages, keeps copies on the server, and relies on UIDL for incremental fetches. A message deleted locally is never downloaded again, and servers without UIDL are reported with a suggestion to switch to IMAP.
- **SMTP**: Submits over implicit TLS on port 465 or STARTTLS on port 587, records the result per recipient, and warns early when a message approaches the size limit the server advertises.
- **Sender identity protection**: New mail from the unified view uses the default account, or asks each time if you prefer. Replies, reply-all and forwards lock to the account the original arrived through, and switching the sender switches the SMTP settings, signature and draft ownership with it.
- **Proxies**: Each account can follow the Windows system proxy, connect directly, or use an HTTP / SOCKS5 proxy.

### Reading

- **HTML mail with native layout**: Headings, lists, bold, italic, colors, links, inline images, data tables and nested quotes are all drawn by CPUI, with a one-click switch to plain text and body zoom from 80% to 160%.
- **Remote content blocking**: Remote images are not loaded by default. You can allow them for the message you are reading or turn blocking off in settings; spam is always blocked. Read receipts are ignored.
- **Encoding support**: UTF-8, GBK / GB18030, Big5 and other common Chinese encodings, plus Chinese headers and attachment names encoded with RFC 2047 / 2231.
- **Anti-phishing hints**: Posta warns when a sender's display name impersonates another address or when the reply-to domain differs from the sender's. Links must be `http://` or `https://` and open in your system browser only after you confirm the real address.
- **Local `.eml` files**: Open them from the app, drop them onto the window, or double-click an associated `.eml` file. They open read-only, and you can save attachments, reply or forward.
- **Headers and source**: Expand the full From / To / Cc / Reply-To / Date, view the raw source, save as EML, find in the message body with next and previous matches (`Ctrl+F`), and page through the body with `PageUp` / `PageDown`.

### Organize and search

- **Mail actions**: Read / unread, star, archive, move, mark as spam, move to trash and restore. Selecting several messages shows a checklist and a bulk organize panel.
- **Precise moves and deletes**: Archiving, moving and permanent deletion only touch the messages confirmed at the time. Without server-side MOVE, Posta falls back to COPY + UID EXPUNGE; with neither, it offers copy-only.
- **Trash undo**: Moving mail to trash shows an 8-second countdown at the bottom of the window, during which the move can be undone.
- **Offline actions and conflicts**: Flags and moves made offline are checked against the server one by one when you reconnect. Completed ones settle silently; anything that cannot be confirmed goes to a conflict list for you to decide.
- **Folder management**: Create, rename and delete custom folders, with special folders detected automatically or mapped by hand. Favorite folders can be pinned to the navigation.
- **Chinese search**: The local full-text index matches Chinese substrings, so searching “发票” finds “电子发票已开具”. Search by sender, recipient, subject, body, attachment name or contact address.
- **Advanced search**: Filter by read state, star, tags, priority, reminders, attachments, size, date range and account, and save the result as a smart folder that updates as mail arrives.
- **Tags and groups**: The tag library is stored locally and shared by all accounts. A message can carry several tags, and tags can be grouped, recolored and reordered.
- **Priority and sorting**: Each message can be high, normal or low priority. Priority stays on your machine and is never sent to anyone. The list sorts by time, starred first, or priority.
- **Contact history and attachments**: See both directions of mail with a contact by exact address, and filter or bulk-save the attachments you have exchanged.
- **Next unread**: Press `F8` to jump to the next unread message within the current filter.

### Reminders

- Set a reminder on any received or sent message with quick picks (in 1 hour, tomorrow at 09:00) or a custom time.
- Reminders are grouped as due, later today, upcoming and completed. When one is due you get a Windows notification that opens the original message; you can snooze, complete or cancel it.
- Each deadline is delivered only once, even after the system clock moves back. Time zone changes and daylight saving time are handled.
- Reminders run entirely on your machine and work offline and while sync is paused. Missed reminders are caught up exactly once at the next start or wake-up.

### Composing and sending

- **Plain-text composer**: Recipient, Cc and Bcc fields use chips, split multiple addresses or `Name <email>` on paste, flag invalid addresses immediately, and complete recent contacts for the current account.
- **Attachments**: Add them from a file picker, by dragging, or by pasting files from the clipboard, with an early warning as the server's size limit approaches.
- **Reply semantics**: Replies prefer Reply-To, reply-all merges and deduplicates recipients while leaving out your own addresses, and forwards carry the original attachments. Bcc addresses go into the SMTP envelope only and are never written to the message headers.
- **Local drafts**: Keep several drafts, autosave, and recover them after a restart. Draft attachments have their own copies, so a moved source file does not break sending.
- **Undo-send buffer**: Off by default. When enabled, it waits a configurable 1–60 seconds before sending, and undo during the countdown restores the editor exactly.
- **Reliable outbox**: Every recipient is tracked as submitted, retrying, failed or unconfirmed. Temporary errors retry with exponential backoff up to 3 times, permanent rejections wait for you, and sending resumes after a restart without resubmitting messages whose outcome is unknown.
- **Sent copies**: When the server does not save sent mail itself, Posta appends a copy to the Sent folder over IMAP; POP3 accounts keep a local copy.

### Windows integration

- **Per-user install**: Installs to `%LOCALAPPDATA%\Programs\Posta` without administrator rights.
- **Single instance**: Launching again, clicking a notification, triggering `mailto:` or double-clicking an `.eml` file brings the running window forward.
- **Protocol and file associations**: Registers as a candidate for `mailto:` and `.eml`, and the settings page shows how to pick it as the default app. `mailto:` links prefill recipients, subject and body and ask you to review them; nothing is ever sent automatically.
- **System tray**: Optionally minimize to the tray when the window is closed. The tray icon shows the unread count and sync errors, and its menu offers open, compose, sync now, pause or resume sync, and quit.
- **Notifications**: Native Windows toast notifications, switched per account, with an optional sender and subject preview. The first sync and history backfill stay silent, and messages arriving within a few seconds are merged into one notification.
- **Start with Windows**: Optional, with a quiet start into the tray.
- **Appearance and accessibility**: Light, dark or follow the system theme, follow the system's high-contrast colors and reduced-motion setting, and a comfortable or compact list density. Window position, size and pane widths are remembered, and a window left on a disconnected monitor returns to a visible area.

### Settings and data management

- **Eight settings groups**: General and appearance, accounts, reading and privacy, organize and search, reminders, composing and sending, notifications, network and data.
- **Storage breakdown**: Per-account name, address, color, share and size.
- **Cache cleanup**: Clear IMAP bodies, attachments and diagnostic logs separately. Only content that can be downloaded again is reclaimed; POP3 mail, drafts, tags and reminders are untouched.
- **Low-disk protection**: Automatic downloads pause when less than 200 MB is free, protecting drafts and queued mail.
- **Removing an account**: Posta first lists the data that exists only locally and any unfinished sending, and can export POP3 mail, drafts and local sent copies as `.eml` files with attachments. After confirmation the account's mail, index, credentials and notifications are removed; mail on the server is left alone.
- **Uninstall**: Keep or fully erase local data, your choice.
- **Diagnostics**: Export a sanitized diagnostics package, `Posta-diagnostics.zip`. Logs record only the protocol phase, error category, an anonymous account number and status codes — never passwords, addresses, subjects or bodies.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` / `Ctrl+E` | Focus the search box |
| `Ctrl+F` | Find in the open message; focuses the search box when no message is open |
| `Ctrl+N` | Compose |
| `Ctrl+R` / `Ctrl+Shift+R` | Reply / reply all |
| `Ctrl+L` | Forward |
| `Ctrl+S` | Save draft now |
| `Ctrl+Enter` | Send |
| `F5` | Sync now |
| `Ctrl+Q` / `Ctrl+U` | Mark as read / unread |
| `Delete` / `Shift+Delete` | Move to trash / delete permanently (asks for confirmation) |
| `Space` | Toggle star when the list has focus |
| `F8` | Jump to the next unread message |
| `Shift+F10` | Open the message context menu |
| `Ctrl+A` | Select the whole list |
| `PageUp` / `PageDown` | Page through the reading pane |
| `↑` / `↓` / `Enter` / `Esc` | Move in the list, open a message, go back or close |

While a Chinese IME is composing, `Enter`, `Esc`, the arrow keys and `Ctrl+Enter` go to the IME first, so nothing is sent or closed by accident.

## Install and run

### System requirements

- Windows 10 x64 or later (including Windows 11 x64)

### Download the installer

Get `PostaSetup-<version>-windows-x64.exe` from the [Releases](https://github.com/ke4nec/posta/releases) page. Each release ships a `SHA256SUMS.txt`; verify with `sha256sum -c SHA256SUMS.txt`.

Installers are built and published by GitHub Actions whenever a `vX.Y.Z` tag is pushed, and release notes are generated automatically. Until the first version is published, build from source as described below.

### Build from source

You need:

- Windows 10 / 11 x64
- Rust 1.97.1 stable with the MSVC toolchain, including rustfmt and clippy
- Visual Studio C++ build tools and the Windows SDK

```powershell
git clone https://github.com/ke4nec/posta.git
cd posta

cargo run --locked                                     # debug build and start
cargo build --locked --release                         # produces target\release\posta.exe
cargo run --release --locked -- assets/mail/trip.eml   # start and open a sample message
```

You can run `posta.exe` without installing. The `mailto:` and `.eml` associations and the Start menu shortcut are only registered by the installer.

### Build the installer

In addition to the tools above you need the MSBuild that ships with .NET Framework 4.x:

```powershell
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\MSBuild.exe" packaging\build.proj /nologo /v:minimal
```

The script first builds `posta.exe` with the size-optimized `dist` profile (`cargo build --profile dist`, output in `target\dist`), then packs it with the uninstaller into `target\release\PostaSetup.exe` and verifies the architecture of both embedded executables. Everyday `--release` builds are tuned for compile speed and skip link-time optimization.

## Quick start

1. Start Posta, choose **Add account** and enter your address, or choose **Skip** to open a local `.eml` file first.
2. Providers such as QQ Mail and 163.com require you to enable IMAP / SMTP in their webmail and generate an app password. Enter that password in Posta. Gmail, iCloud and Fastmail use app passwords in the same way.
3. Test receiving and sending. Save once both pass, or save with one of them pending and finish it later in settings.
4. The first sync shows the newest inbox mail right away and fills in older mail in the background.

To try the interface and the reader without an account, open a sample message from `assets/mail/`, or drop any `.eml` file onto the main window.

## Data and privacy

**Where data lives**

Everything is stored under `%LOCALAPPDATA%\Posta\`, split by purpose:

- `config\`: window position, theme, density and other interface settings.
- `protected\`: the local database `mail.sqlite3` and everything that exists only on this machine, including account settings, the mail index, drafts, the outbox with its attachment copies, POP3 mail, tags and reminders.
- `cache\`: data that can be regenerated, plus diagnostic logs.

**Privacy and safety**

- **Credentials**: Passwords and app passwords are stored in Windows Credential Manager, isolated per Windows user. If the credential store is unavailable they stay in memory for the current session and are never written to disk.
- **Transport encryption**: Every connection completes a TLS handshake (TLS 1.2 minimum) before any credential is sent, and certificates are validated against the Windows root store. A failed check or missing STARTTLS aborts the connection; there is no plaintext fallback and no "ignore certificate errors" option.
- **Remote content**: No remote images, styles or fonts are loaded by default, and read receipts are never returned.
- **Attachment safety**: File names are cleaned of characters Windows forbids, of reserved names and of the direction-control characters used to disguise extensions. Saved files carry a Mark-of-the-Web (`Zone.Identifier`) so SmartScreen and similar protection still apply. Only common document and media types (PDF, Office, images, audio and video) open directly; everything else is save-only.
- **No telemetry**: Posta has no usage statistics and no telemetry.
- **Local data protection**: The mail database relies on Windows user isolation and full-disk encryption such as BitLocker.

## Performance

The figures below come from the regression runs on the development machine: Windows 11 x64, 16 logical processors, 32 GB of RAM, 3 accounts with 100,000 message headers and 10,000 indexed bodies. Startup, opening and search were repeated 30 times and report P95; scrolling was measured continuously for 60 seconds. These numbers are for day-to-day regression. Formal acceptance requires a reference machine with 4 cores and 8 GB of RAM; the method and results are in [docs/m7.md](docs/m7.md).

| Metric | Development machine | Target |
| --- | --- | --- |
| Cold start (process launch to a selectable cached message) | 953 ms | ≤ 1.5 s |
| Open a cached message | 6 ms (79 ms for bodies near 100 KB) | ≤ 150 ms |
| Local search | 10–112 ms | ≤ 300 ms |
| Scroll frame time (offscreen) | 2 ms | ≤ 20 ms |
| Private working set at rest | about 70 MB | ≤ 150 MB |
| CPU at rest (share of the whole machine) | 0.09% | ≤ 1% |
| Installer and binaries | about 13.7 MB | ≤ 60 MB |

## Project status

Posta is in release acceptance for v1.0, currently version 0.1.0. All features in the [requirements baseline](docs/requirements.md) are implemented; verification on real hardware is still in progress.

| Area | Status |
| --- | --- |
| All first-release features | Implemented; the automated regression suite passes on the development machine (loopback TLS / SMTP / POP3 servers, temporary databases and offscreen windows) |
| Windows 11 on real hardware: tray, single-instance forwarding, dual-monitor window restore at the same DPI | Verified |
| Real mailboxes (provider presets and manual setup) | Pending |
| Installing and running on Windows 10 x64 | Pending |
| Toast activation, sleep and resume, dragging between monitors with different DPI | Pending |
| Microsoft Pinyin and third-party IMEs, Narrator and NVDA | Pending |
| Performance acceptance (reference machine) | Pending |

The verification records for every milestone are in the [docs](docs) directory, with per-scenario results for the release candidate in [docs/m7.md](docs/m7.md). These documents, like the requirements baseline and development plan, are written in Chinese.

### Current limitations

- No OAuth 2.0 sign-in. Providers that only offer OAuth (for example some Outlook.com and enterprise accounts) cannot be added yet; the wizard explains why.
- No Exchange EWS, Microsoft Graph, Gmail API or other proprietary protocols.
- Composing is plain text only. Drafts are stored locally and are not synced to the server's Drafts folder.
- Manual proxies must be unauthenticated HTTP or SOCKS5; proxy auto-configuration scripts (PAC) are not supported.
- No master password.

### Roadmap

OAuth 2.0 sign-in, conversation threading, server-side history search (IMAP SEARCH), a standalone compose window, custom shortcuts, automatic filing rules, private notes, plain-text templates, printing and in-app updates.

## Project structure

```
posta/
├── .github/workflows/      # builds and publishes the installer on version tags
├── assets/                 # app icon and sample messages (assets/mail/*.eml)
├── design/                 # HTML design mock-up
├── docs/                   # requirements, development plan, milestone records, images
├── locales/                # Simplified Chinese and English UI strings (Fluent)
├── packaging/              # per-user installer (Setup.cs, build.proj, manifest)
├── src/
│   ├── account.rs          # account model, provider presets, IMAP / POP3 / SMTP, TLS
│   ├── app/                # application state, views, background workers, OS hooks
│   ├── cache.rs            # selective cleanup of cached bodies and attachments
│   ├── catalog.rs          # tags, groups, smart folders, favorite folders, search criteria
│   ├── components/         # reusable UI: reader, editor, wizard, settings and more
│   ├── diagnostics.rs      # rotating diagnostic logs and the sanitized diagnostics package
│   ├── folders.rs          # folder management and special-folder mapping
│   ├── fonts.rs            # font detection, fallback and settings
│   ├── i18n.rs             # localization resources and message formatting
│   ├── mail/               # MIME parsing, HTML sanitizing and document model, attachment safety
│   ├── main.rs             # application entry point
│   ├── organize.rs         # organize actions, offline queue, conflict handling
│   ├── outbox/             # SQLite storage, drafts, outbox and SMTP submission
│   ├── platform.rs         # Windows integration: single instance, tray, notifications, proxy, autostart, uninstall
│   ├── pop.rs              # POP3
│   ├── reminders.rs        # per-message reminders
│   ├── settings.rs         # window and interface settings
│   ├── storage.rs          # space statistics, cache cleanup, export, account removal
│   ├── sync.rs             # IMAP sync, folder-name encoding, new-mail accounting
│   └── zh.rs               # localized helper strings for subjects, attachments and folders
├── vendor/cpui/            # local cpui patches (active-row highlight)
├── vendor/cpui-render/     # local cpui-render patches (monospace isolation and font scanning)
├── AGENTS.md               # development commands, code style, commit conventions (Chinese)
├── Cargo.toml
├── LICENSE                 # MIT
└── THIRD-PARTY-NOTICES.md  # third-party licenses, copyright notices and license texts
```

## Contributing

Issues and pull requests are welcome at [github.com/ke4nec/posta](https://github.com/ke4nec/posta/issues).

**Conventions**

- Commit messages follow Conventional Commits with a lowercase type, an optional scope and a Chinese summary, for example `feat(compose): 支持密送`. Keep the subject within 72 characters and do not end it with a period.
- Keep each pull request focused on one change. Describe the affected behavior and list the verification commands you ran and their results. Attach screenshots for UI changes.
- Name tests after the behavior they verify, for example `rejects_empty_input`. When fixing a bug, reproduce it first and add a regression test that would catch it.
- Unit tests live next to the code they cover; other tests go in `tests/` at the repository root.
- When user-visible behavior changes, update [docs/requirements.md](docs/requirements.md) and the matching acceptance record.
- UI strings are Fluent resources in `locales/zh-CN.ftl` and `locales/en.ftl`, loaded through `src/i18n.rs`.

**Local checks**

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked                                                       # quick regression
cargo test --locked --release -- --include-ignored --nocapture --test-threads=1   # full regression
```

The full regression includes two 60-second scrolling tests and 30-sample performance measurements. It renders UI screenshots under `target\` and writes a synthetic Windows credential that is valid for the session only and deleted when the tests finish.

## License

Posta is released under the [MIT License](LICENSE). Licenses and copyright notices for third-party components are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Acknowledgements

- [CPUI](https://github.com/DEEIX-AI/cpui/): the immediate-mode GUI framework.
- [Winc](https://github.com/DEEIX-AI/Winc): a reference for the split-pane layout, keyboard navigation and large-list scrolling.
- The Rust ecosystem: [mail-parser](https://crates.io/crates/mail-parser), [lettre](https://crates.io/crates/lettre), [imap](https://crates.io/crates/imap), [imap-proto](https://crates.io/crates/imap-proto), [rusqlite](https://crates.io/crates/rusqlite), [scraper](https://crates.io/crates/scraper), [native-tls](https://crates.io/crates/native-tls) and more.
