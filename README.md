# Ticket MCP

**English** · [简体中文](README.zh-CN.md)

Track work across AI coding agents on one local dashboard. Agents use seven ticket tools to create tickets, add tasks, report progress and mark work as delivered. Search receipts by title, agent or ticket number and browse them by date in UTC+08:00 (the date changes at 16:00 UTC).

[Quick Notes](#quick-notes) gives unfinished ideas a place to wait until you ask AI to turn them into knowledge. Export Markdown and images together before archiving.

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

Open this repository in your local coding assistant and paste the following request.

> Install or upgrade Ticket MCP and its companion ticket-report Skill for my current client. Follow this README for my OS. Reuse the intended healthy service and preserve unrelated settings. Let me enter database credentials in my terminal. Verify the installed Skill file, then confirm the client has loaded ticket-report. Check all 21 MCP tools and call ticket_list without showing ticket contents. Report MCP connectivity, Skill installation and Skill loading separately. Flag any manual steps or checks that still require a restart.

## Before you start

Run commands from the repository root. The client and server must share the same loopback network. The server name is `ticket` and its Streamable HTTP endpoint is `http://127.0.0.1:8787/mcp`. Keep it local. The service has no remote authentication.

For a new instance, prepare an empty MySQL 8 database and a dedicated user with CREATE, REFERENCES, SELECT, INSERT and UPDATE privileges on that database. If using Docker, publish the database port on loopback only.

Enter the port, database name, username and password in an interactive terminal. If the agent has no terminal, the user should run the interactive setup step. Never send passwords in chat, print the configuration or store credentials in this repository. Setup preserves existing records.

Choose [Windows](#windows) or [macOS and Linux](#macos-and-linux). If a check fails for any reason other than connection refused, investigate the port, service and database before continuing. Do not stop an unknown process.

## Windows

Use native PowerShell on Windows 10 or 11 with Python 3.12 and the Python launcher or `python.exe` on PATH. Keep WSL and Windows virtual environments separate.

1. Run `.\start.ps1 setup` to install dependencies, then `.\start.ps1 check`. Rerun setup if dependency installation was interrupted.
2. If the intended instance passes, skip to registration. If the connection is refused, run `.\start.ps1 start` and enter your database settings. Keep that window open and run `.\start.ps1 check` in a second window.
3. Run **one** command below. For self-managed DeepSeek-Harness, substitute the active configuration path. For Settings-managed deployments, use the [client notes](#client-notes) instead.

```powershell
.\start.ps1 register -Client claude
.\start.ps1 register -Client opencode
.\start.ps1 register -Client codex
.\start.ps1 register -Client deepseek-harness -Config 'C:\path to host\cordis.yml'
```

<details>
<summary>Run Python directly if PowerShell scripts are restricted</summary>

Follow your organization's policies. This example targets Codex. Skip init.py and server.py if the intended server is running.

```powershell
py -3.12 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
.\.venv\Scripts\python.exe -X utf8 init.py
.\.venv\Scripts\python.exe -X utf8 server.py
# Run in a second window
.\.venv\Scripts\python.exe -X utf8 scripts\check.py
.\.venv\Scripts\python.exe -X utf8 register.py codex
```

</details>

Windows stores credentials in plain text at `%LOCALAPPDATA%\ticket-mcp\connection.json` under your user profile permissions. Keep this file private. Restart with `.\start.ps1 start`. Native Windows startup and client connections still need testing on Windows.

Continue to [verification](#verify-the-installation).

## macOS and Linux

Use uv or Python 3.12 with venv.

### 1. Check for a running server

```sh
python3 scripts/check.py
```

With uv alone, run `uv run --no-project --python 3.12 scripts/check.py`. If the result is `OK · ticket · 21 tools · ticket_list + note_list + todo_list`, confirm this is the intended instance, run `sh scripts/deps.sh` and skip to step 3. If the connection is refused, continue to step 2.

### 2. Start a new instance

```sh
sh scripts/setup.sh
.venv/bin/python -B server.py
```

The first command prompts for database settings. Credentials are stored in plain text outside the project at `~/.config/ticket-mcp/connection.json` with mode 600.

Leave the server running in the foreground. In another terminal, run `.venv/bin/python scripts/check.py` before registering a client. Use `./start.sh` for subsequent starts. For a new Codex installation, `./start.sh --codex` combines setup, registration and startup. Skip step 3 in that case.

### 3. Register one client

| Client | Command | Client check |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/mcp) | `.venv/bin/python register.py claude` | `claude mcp get ticket` |
| [OpenCode](https://opencode.ai/docs/mcp-servers/) | `.venv/bin/python register.py opencode` | `opencode mcp list` |
| [Codex](https://developers.openai.com/codex/mcp/) | `.venv/bin/python register.py codex` | `codex mcp get ticket` |
| [DeepSeek-Harness](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-client/README.md) | `.venv/bin/python register.py deepseek-harness --config /path/to/cordis.yml` | Reload the configuration and check `mcp__ticket__ticket_list` |

## Client notes

Claude Code and Codex use their CLI's user configuration.

## Install, upgrade and verify the Skill

Run the registration command above for **one** client, even when reusing a running service. Claude Code, Codex and OpenCode registration installs [ticket-report](SKILL.md), automatically replaces an older copy and checks the installed file. After updating this checkout, rerun registration to upgrade. There is no background updater. For a Git checkout, use `git pull --ff-only` when the branch allows it. If history has diverged, stop and inspect it before replacing local work.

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

Reload the client or open a new session. Confirm that it discovers `ticket_create`, `ticket_add`, `ticket_update`, `ticket_finish`, `ticket_cancel`, `ticket_list` and `ticket_get` plus the six to-do tools and eight note tools below. Use the names shown by your client, including any prefix. Call `ticket_list` once. An empty list is a valid result. If you can only see the configuration entry, report the connection as unverified.

Open the [local dashboard](http://127.0.0.1:8787/) to view receipts.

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
- Use `note_list`, `note_search` and `note_get` to browse, search and read. Use archived=true to browse archived notes.
- Call `note_export` with id. Download the returned local ZIP link on the same machine. It contains index.md with author and diagram source plus referenced local images. Links expire on version changes or deletion.
- Use `note_archive` and `note_restore` with id and version. **Seven days after archiving, the service permanently deletes the note and all its attachments.** Restore before expiration to cancel deletion. Cleanup runs on startup and every minute. Active notes and downloaded copies remain.

Notes live under `~/.local/share/ticket-mcp/notes` outside MySQL. For images, pass a filename-to-Base64 map in images and use `![Caption](assets/example.png)`. Each request accepts 256 KiB of Markdown and 4 MiB of PNG, JPEG or WebP images. Remote images do not load.

For optional local diagram rendering, put Java 17+ on the service PATH and the [PlantUML JAR](https://plantuml.com/download) at `.runtime/plantuml.jar` or set `PLANTUML_JAR`. Restart after environment changes. Some diagrams require Graphviz. Use a fenced plantuml block. The source stays readable without Java.

## Maintenance

| Component | Files |
| --- | --- |
| Setup and storage | scripts/deps.sh, start.ps1, init.py, schema.sql, connection.py |
| Ticket operations and MCP | tickets.py, todos.py, protocol.py |
| HTTP and dashboard | server.py, web/ |
| Client registration | register.py, clients/ |
| Read-only check and transaction tests | scripts/check.py, test_tickets.py |

Run `.venv/bin/python -m unittest` against a dedicated test database. Transactions roll back but auto-increment values may advance. Removing a client configuration leaves the database intact.

On macOS, stop the foreground server and run `.venv/bin/python scripts/autostart.py` from a permanent checkout to start at login. To remove the login item, run `launchctl bootout gui/$(id -u)/local.ticket-mcp` before removing `~/Library/LaunchAgents/local.ticket-mcp.plist`.
