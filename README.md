# Ticket MCP

**English** · [简体中文](README.zh-CN.md)

Track work across coding agents on a local receipt board. Agents create tickets, report progress and deliver results. Search by title, agent or ticket number, or browse by date in UTC+08:00. Keep personal [to-dos](#personal-to-dos) separate. [Quick Notes](#quick-notes) holds unfinished ideas until you ask AI to turn them into knowledge.

One **Rust executable** serves the dashboard and all **27 MCP tools**. The web assets are embedded. No frontend build or Python service is required.

![Three receipts showing delivered, in-progress and blocked work](docs/board.jpg)

<details>
<summary>See a full receipt and its update history</summary>

Select **查看完整小票** (View full receipt), then **更新记录** (Update history) to see what changed and when.

<p align="center">
  <img src="docs/detail.jpg" width="380" alt="A completed ticket with a task list, progress and timestamped updates">
</p>

</details>

The dashboard is in Chinese. Both screenshots use fictional data. A fresh database starts empty.

## Ask your coding agent to install

Open this checkout in your local coding assistant and paste the request below.

> Install or upgrade Ticket MCP and the ticket-report Skill for my current client. Follow this README for my OS. Identify any existing service before changing it. Reuse the intended healthy Rust instance and preserve settings and data. Let me enter database credentials in my terminal. Verify the installed Skill file and confirm the client has loaded ticket-report. Check all 27 MCP tools and call ticket_list without displaying ticket contents. Report service connectivity, Skill installation and Skill loading separately. Flag any manual steps or checks that need a restart.

## Before you start

Run commands from the repository root. Keep the client and service on the same machine and loopback network. The service is named `ticket`, uses Streamable HTTP at `http://127.0.0.1:8787/mcp` and has no remote authentication. Do not expose it publicly.

- **Build** with current stable Rust (1.96 or later), Cargo and a native C toolchain for bundled SQLite. Use the platform build tools on Windows, macOS or Linux.
- **Client helpers** use Python 3.12. Registration uses PyYAML. Python also runs the checks, tests and optional macOS login installer. The server runs independently.
- **First install** requires an existing empty local MySQL 8 database. Give a dedicated user `CREATE`, `REFERENCES`, `SELECT`, `INSERT` and `UPDATE` on that database. Publish Docker ports on loopback only. Enter settings in an interactive terminal. Never paste credentials into chat, print the configuration or store it in the checkout.
- **Upgrade** keeps the same MySQL tables, connection file, SQLite checklists and note files. Confirm the old process and its launcher before stopping it. If it is your old Python service, stop it with its own launcher before starting Rust. Replace any old login item as described under [maintenance](#maintenance). Never stop an unknown process. Compare the version reported by the service check with the package version in `Cargo.toml`. Tool count alone cannot identify a Rust build.

Choose [Windows](#windows) or [macOS and Linux](#macos-and-linux). For a standalone service without client helpers, use the [Rust commands](#rust-commands-and-storage).

## Windows

Use native PowerShell on Windows 10 or 11. Install Windows Python 3.12 with the Python launcher or `python.exe` on PATH. Keep Windows and WSL virtual environments separate.

1. Run `.\start.ps1 setup` to build the release binary and install registration dependencies, then `.\start.ps1 check`. Setup does not initialize MySQL.
2. If the intended Rust instance passes, skip to registration. If the connection is refused, run `.\start.ps1 start`. It runs `init` only when the connection file is missing, then starts the foreground service. Leave that window open and run `.\start.ps1 check` in another window. For other errors, inspect the service, port and database first.
3. Run **one** command below. For self-managed DeepSeek-Harness, set `CORDIS_CONFIG` in your shell to the active YAML file. Settings-managed deployments should follow the [manual instructions](#install-upgrade-and-verify-the-skill).

```powershell
.\start.ps1 register -Client claude
.\start.ps1 register -Client opencode
.\start.ps1 register -Client codex
.\start.ps1 register -Client deepseek-harness -Config $env:CORDIS_CONFIG
```

<details>
<summary>Run commands directly if PowerShell scripts are restricted</summary>

Follow your organization's policies. This example targets Codex. Skip the build and service commands if the intended server is running. Run `init` only for a new instance or to create missing tables.

```powershell
py -3.12 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
cargo build --release --locked
.\target\release\ticket-mcp.exe init
.\target\release\ticket-mcp.exe serve
# Run in a second window
.\.venv\Scripts\python.exe -X utf8 scripts\check.py
.\.venv\Scripts\python.exe -X utf8 register.py codex
```

</details>

Windows stores credentials in plain text at `%LOCALAPPDATA%\ticket-mcp\connection.json` under your user profile permissions. Keep this file private. Native Windows startup and client connections still need testing on Windows. Continue to [Skill verification](#install-upgrade-and-verify-the-skill).

## macOS and Linux

### 1. Check for a running server

```sh
python3 scripts/check.py
```

With uv alone, run `uv run --no-project --python 3.12 scripts/check.py`. A successful check lists 27 tools and reads `ticket_list`, `note_list` and `todo_list`. If this is the intended Rust service, run `sh scripts/deps.sh` to prepare the Python registration helper and skip to step 3. If the connection is refused, continue to step 2. For other errors, check the service, port and database first.

### 2. Start the service

```sh
./start.sh
```

The script builds the binary, runs `init` only if the connection file is missing and starts the service in the foreground. Enter the MySQL port, database, username and password locally when prompted. If the agent cannot prompt interactively, run this step yourself. The connection file is stored in plain text at `~/.config/ticket-mcp/connection.json` with mode `600`.

For Codex, `./start.sh --codex` also registers the client and Skill. Use this **instead of** the command above and skip step 3. In either case, leave the server running and repeat the service check in another terminal.

### 3. Register one client

Run `sh scripts/deps.sh` once if the registration helper is missing. With uv or Python 3.12 and venv, it installs PyYAML in `.venv`. Claude Code and Codex use their respective CLI user settings. For self-managed DeepSeek-Harness set `CORDIS_CONFIG` to the active YAML file in your shell.

| Client | Command | Client check |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/mcp) | `.venv/bin/python register.py claude` | `claude mcp get ticket` |
| [OpenCode](https://opencode.ai/docs/mcp-servers/) | `.venv/bin/python register.py opencode` | `opencode mcp list` |
| [Codex](https://developers.openai.com/codex/mcp/) | `.venv/bin/python register.py codex` | `codex mcp get ticket` |
| [DeepSeek-Harness](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-client/README.md) | `.venv/bin/python register.py deepseek-harness --config "$CORDIS_CONFIG"` | Reload the configuration and check `mcp__ticket__ticket_list` |

## Install, upgrade and verify the Skill

Register **one** client, even when reusing a running service. Claude Code, Codex and OpenCode registration installs [ticket-report](SKILL.md), automatically replaces an older copy and checks the installed file. After updating this checkout, rerun registration to upgrade. There is no background updater. For a Git checkout, use `git pull --ff-only` when the branch allows it. If history has diverged, stop and inspect it before replacing local work.

The installer replaces a valid same-name Skill, including local edits. It retains the immediately preceding file as `.previous` beside the installed SKILL.md. Keep personal preferences in client instructions. Conflicting MCP entries, unrelated Skills and symlinked installations require manual review.

1. **Verify files.** Run `.venv/bin/python register.py codex --verify-skill` or, in Windows PowerShell, `.\.venv\Scripts\python.exe -X utf8 register.py codex --verify-skill`. Replace codex with claude or opencode as needed. This read-only check exits with an error if the file is missing or differs from the bundled Skill.
2. **Verify loading.** Reload the target client or start a new session. Find ticket-report in its available Skills and ask it to use the Skill to explain the workflow without creating a ticket. If discovery cannot be checked, report loading as unverified.
3. **Verify MCP.** Run the service check and the client checks below. A successful MCP call alone cannot establish Skill loading.

DeepSeek-Harness uses manual workflow instructions. Follow its section below and check the active agent instructions separately. The installer does not manage a native Harness Skill.

<details>
<summary>OpenCode custom configuration or JSONC</summary>

By default, the installer merges the entry into `opencode/opencode.json` under your user configuration directory. For custom paths or files with comments, manually merge only the ticket entry into the active mcp object. Preserve other servers. Copy SKILL.md into `skills/ticket-report/` under the OpenCode configuration directory.

```json
{
  "mcp": {
    "ticket": {"type": "remote", "url": "http://127.0.0.1:8787/mcp", "enabled": true, "oauth": false}
  }
}
```

</details>

<details>
<summary>DeepSeek-Harness with Cordis, Web or Desktop</summary>

Confirm the host can load `@deepseek-ai/dsh-mcp-client`. Choose one registration method.

- For self-managed Cordis, the script appends an entry to a top-level YAML block sequence. For other layouts, add the following entry manually in the appropriate scope.
- For the [Web or Desktop manager](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-manager/README.md), add the server in MCP Settings using the name, transport and URL below. Skip the registration script.

```yaml
- id: mcp-ticket
  name: '@deepseek-ai/dsh-mcp-client'
  config:
    serverName: ticket
    transport: streamable-http
    url: http://127.0.0.1:8787/mcp
```

Use [SKILL.md](SKILL.md) to configure the agent's ticket workflow. The installer leaves Harness prompts unchanged. Configuration generation and repeat registration have been tested. A live Harness connection remains unverified.

</details>

## Verify the installation

Reload the client or open a new session. Confirm that it discovers all 27 tools, including any client prefix. There are nine ticket tools (`ticket_create`, `ticket_add`, `ticket_update`, `ticket_finish`, `ticket_cancel`, `ticket_list`, `ticket_get`, `ticket_export`, `ticket_mark`), four [research report tools](#research-reports), six [to-do tools](#personal-to-dos) and eight [note tools](#quick-notes). Call `ticket_list` from the client. An empty list is valid. If you only see a configuration entry, report the connection as unverified.

Open the [local dashboard](http://127.0.0.1:8787/) to view receipts.

## Star tickets and edit conclusions

The header always shows Notes, To-dos and Tickets in that order. Click the star next to a ticket number to mark it or remove its star. The [starred view](http://127.0.0.1:8787/?starred=true) works with the status, author, date and search filters.

Stars and conclusions are independent on every ticket. Open a receipt and choose **补写结论** or **编辑结论** below the progress section. Choose **保存结论** to save just the conclusion, or **保存并标星** to save and star it together. Both actions preserve the task status, delivery summary, report body and archive date.

When requested, call `ticket_get` first, then pass the ticket `id`, current `version` and either or both of `starred` and `conclusion` to `ticket_mark`. Only the fields you supply change. Use `ticket_list(starred=true)` to filter the list. Changes advance the ticket version, so read it again after a conflict.

## Add a research conclusion

When calling `ticket_finish`, use the required `summary` for work completed and checks performed. For a research task, use the optional `conclusion` to state the finding, supporting evidence and limits. It accepts 1 to 1,600 characters of plain text, including line breaks. Delivery locks the original tasks and summary. The conclusion remains editable through the receipt or `ticket_mark`.

The board previews the conclusion. Open the receipt or call `ticket_get` to read it in full. For routine work, omit `conclusion` and the section stays hidden.

## Research reports

Attach one long-lived Markdown report to a ticket. The receipt shows its conclusion, character count and figure count. Choose **阅读报告** to navigate sections, enlarge images, copy the reader link or download a ZIP. The PNG stays compact and includes only the conclusion and report counts.

**One-step delivery** uses `ticket_finish` with the actual ticket `id`, owning `agent`, latest `version`, `summary`, `conclusion` and a `report` object. A sample value for `report` follows.

```json
{"markdown":"## Method\n\nCompare the two windows each quarter.\n\n## Results\n\nThree quarters led and one lagged. The sample covers a single year."}
```

**Draft in sections** using the following tools. Every edit requires the ticket ID, owner and current ticket version. Draft edits and task updates advance the same ticket version. Review existing content before editing and use the version returned by the last write.

| Tool | Usage |
| --- | --- |
| `ticket_report_write` | Supply `markdown`, optional `images` and `mode`. Use `replace` for a complete draft, retaining referenced images. Use `append` for exact concatenation, including any leading newlines. Give new images unique names. |
| `ticket_report_get` | Pass the ticket `id` for Markdown and the file list. The default page holds 12,000 characters and the maximum `limit` is 65,536. Pass `next_offset` as `offset` and `report.version` as `report_version` until `next_offset` is null. |
| `ticket_report_export` | Pass the ticket `id` for the file list and local ZIP link. It contains the original `index.md`, including diagram and formula source, and images under `assets/`. Request a fresh link after editing a draft. |
| `ticket_report_discard` | With explicit user approval, remove an undelivered draft and its images. Tasks remain intact. |

Preview the `report.url` returned by `ticket_get`. When a draft exists, omit `report` from `ticket_finish` and include both `summary` and `conclusion`. Delivery locks the current report. After a timeout, read the ticket and draft before retrying an append.

Markdown supports tables, code blocks, fenced `plantuml` diagrams and inline `$...$` or display `$$...$$` formulas. Conversion to MathML runs locally. Unsupported or overly complex formulas remain as TeX. PlantUML requires local Java and the JAR. The body limit is 1 MiB. Reference images as `![Caption](assets/curve.png)` and supply a filename-to-Base64 map in `images`. Use letters, numbers, hyphens, underscores and lowercase PNG, JPEG, WebP or GIF extensions. Upload up to 4 MiB of images per write, with up to 128 images and 32 MiB total per report. External images and unsafe paths are rejected.

MySQL tracks the association. The data directory stores Markdown and pictures under `reports/`, outside the seven-day note cleanup. Move both the database and local data directory when migrating.

## Export a receipt as PNG

Use `ticket_export` with the ticket ID or open a receipt and click **导出 PNG**. The tool returns the PNG, filename and a local download URL for the current version. Export again after the ticket changes. The image includes tasks, latest notes, the delivery summary and any conclusion. The full update history stays on the dashboard.

This optional renderer needs Node.js 22+ on the service's PATH and local Chrome. Set `CHROME_PATH` to the Chrome executable if needed and restart the service. The receipt board and text tools work without either dependency.

## Cancel work

- To cancel a whole ticket, call `ticket_cancel` with `id`, `agent`, the latest `version` and a nonempty `reason`. The ticket is locked and retains all task states and history. Find it with `ticket_list(status="cancelled")` or the **已废弃** tab. Active and delivered filters exclude it.
- For one task, call `ticket_update` with the same identity and version, the one-based `task`, `state="cancelled"` and the reason in `note`. Cancelled tasks remain visible but do not count toward progress. Complete the remaining tasks before delivery. To cancel the last remaining task, cancel the whole ticket.

Cancellation is permanent. It cannot change delivered tickets or terminate background processes.

## Personal to-dos

Open [To-dos](http://127.0.0.1:8787/todos) and select **新建待办**. Enter a title and optionally add up to 60 items. Check an item to complete it or uncheck it to reopen it. Open the full receipt to edit or delete the list. Trash keeps lists for seven days. Restoring preserves progress. After expiry the service permanently removes the list and its history.

- Create a list with `todo_create`, search with `todo_list` and read its details and version with `todo_get`.
- Use `todo_update` to change the title, items or completion state. Use `todo_delete` to move a list to trash, `todo_list(status="trash")` to find it and `todo_restore` to recover it. Supply the ID and latest version when changing an existing list.

The dashboard and MCP share a SQLite database created automatically in the user data directory. Lists are grouped by creation date in UTC+08:00.

## Quick Notes

**A staging area for your knowledge base.** Capture unfinished ideas now and ask AI to turn them into lasting knowledge later. [Quick Notes](http://127.0.0.1:8787/notes) shows dated receipts with author names and excerpts. Open a receipt to read or edit it. No ticket is required.

- Use `note_create` with agent, title and markdown. Use `note_update` with id, version, title and markdown. Edits preserve the author.
- Use `note_list`, `note_search` and `note_get` to browse, search and read. Use `archived=true` to browse archived notes.
- Call `note_export` with id. Download the returned local ZIP link on the same machine. It contains index.md with author and diagram source plus referenced local images. Links expire on version changes or deletion.
- Use `note_archive` and `note_restore` with id and version. **Seven days after archiving, the service permanently deletes the note and all its attachments.** Restore before expiration to cancel deletion. Cleanup runs on startup and every minute. Active notes and downloaded copies remain.

Notes live under `~/.local/share/ticket-mcp/notes` outside MySQL. For images, pass a filename-to-Base64 map in images and use `![Caption](assets/example.png)`. Each request accepts 256 KiB of Markdown and 4 MiB of PNG, JPEG or WebP images. Remote images do not load.

To render diagrams locally, put Java 17+ on the service PATH and the [PlantUML JAR](https://plantuml.com/download) at `.runtime/plantuml.jar` or set `PLANTUML_JAR`. Restart after environment changes. Some diagrams require Graphviz. Use one diagram per fenced `plantuml` block. The source stays readable without Java.

## Rust commands and storage

```sh
cargo build --release --locked
./target/release/ticket-mcp init
./target/release/ticket-mcp serve
```

Build again after changing Rust, tool definitions or web assets. If Cargo normally puts output elsewhere, add `--target-dir target` to the build command so the scripts can find the binary. Run `init` only when needed. It reuses existing settings and creates missing MySQL tables without clearing data. On macOS or Linux, `sh scripts/setup.sh` combines the build, Python helper setup and explicit `init`. It leaves the service stopped. The default command `serve` checks the tables and never creates MySQL tables.

| Option | Purpose |
| --- | --- |
| `--config` | Private connection file outside the repository. On Unix use mode `600`. |
| `--data-dir` | Contains `todos.sqlite3`, `notes/` and `reports/`. Defaults to `~/.local/share/ticket-mcp`. |
| `--runtime-dir` | Optional local diagram dependencies. Defaults to `.runtime` under the working directory. |
| `--port` | Loopback port. The bundled check and registration scripts expect `8787`. |

## Maintenance

| Component | Files |
| --- | --- |
| Startup and storage | `src/main.rs`, `src/config.rs`, `schema.sql` |
| MCP and HTTP | `src/rpc.rs`, `src/tools.json`, `src/http.rs` |
| Tickets, reports, to-dos and notes | `src/tickets.rs`, `src/reports.rs`, `src/todos.rs`, `src/notes.rs`, `src/notes/` |
| Dashboard and PNG | `web/`, `src/png.rs` |
| Registration and verification | `register.py`, `clients/`, `SKILL.md`, `scripts/check.py` |

After installing the registration helper, run `.venv/bin/python -m unittest test_skill` to test Skill upgrades. For the server, run the following commands. Integration tests use local Docker with an isolated `mysql:8.0.46` instance. Append `--png` to exercise local Chrome export. Set `TICKET_TEST_RUNTIME` to a directory containing the optional PlantUML runtime to test diagrams.

```sh
cargo test --locked
cargo build --release --locked
python3 tests/integration.py
```

On macOS, stop the foreground server and run `python3 scripts/autostart.py` from a permanent checkout after building. The login item runs `target/release/ticket-mcp` with the repository as its working directory and restarts it on exit. Set any optional `CHROME_PATH` or `PLANTUML_JAR` before installing the login item. To remove or replace it, run `launchctl bootout gui/$(id -u)/local.ticket-mcp` before removing `~/Library/LaunchAgents/local.ticket-mcp.plist`. Removing client registration leaves stored data intact.
