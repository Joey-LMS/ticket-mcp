# Ticket MCP · 票据室

[English](README.md) · **简体中文**

一个本机运行的 Python 工单服务。Agent 通过 MCP 登记计划、更新进度、归档交付。浏览器按 UTC+08:00 的日期（每日 16:00 UTC 切换）并排显示窄幅小票，可以搜索并查看进度记录。前端无需构建。

[便签室](#便签室)是知识库前的缓冲站。先记下未成形的想法，再由 AI 整理成知识。归档前可将 Markdown 和图片一起导出。

![按日期并排展示已交付、进行中和受阻的三张小票](docs/board.jpg)

<details>
<summary>展开查看完整小票和更新记录</summary>

点选看板上的「查看完整小票」，再展开票尾的「更新记录」，就能看到每次变更的时间和说明。

<p align="center">
  <img src="docs/detail.jpg" width="380" alt="全文搜索工单的事项清单、完成进度和交付记录">
</p>

</details>

两图均使用虚构示例，首次初始化的票据室为空。

## 让 AI 安装

把项目交给本机编程助手，发送下面这段话。默认只配置当前客户端。

> 请按本仓库 README 识别操作系统和当前客户端，安装或升级 Ticket MCP 及配套的 ticket-report Skill。复用确认可用的目标服务，保留无关配置。数据库口令由我在终端输入。先验证 Skill 文件，再确认客户端已加载 ticket-report。检查全部 21 个 MCP 工具并只读调用 ticket_list，不展示工单内容。分别报告 MCP 连接、Skill 安装和 Skill 加载结果，注明待重启或人工处理的步骤。

## Windows 原生安装

适用于 Windows 10/11 的 PowerShell，使用 Windows 版 Python 3.12（含 py 启动器或 PATH 中的 python.exe）和原生客户端。无需 WSL、Bash 或激活虚拟环境。请在本项目根目录操作。不要与 WSL 共享虚拟环境。

**AI 请按顺序执行以下步骤，完成后跳到第 4 步验收，跳过 macOS 和 Linux 安装命令。**

1. 执行 ` .\start.ps1 setup ` 安装依赖，再执行 ` .\start.ps1 check ` 检查服务。已通过检查的目标服务可直接复用，跳到下方注册步骤。若依赖安装中断，请重跑 setup。
2. 若连接被拒绝，按下文第 2 步准备 MySQL 8 空库与专用用户。在交互式 PowerShell 中执行 ` .\start.ps1 start `，由本人输入登录信息。保持窗口开启，在另一个 PowerShell 窗口运行 ` .\start.ps1 check `。其他连接错误先排查端口和服务来源。
3. **只执行目标客户端的一条命令**。DeepSeek-Harness 自管部署需替换为实际配置路径，使用 Settings 的部署参见下方说明。

```powershell
.\start.ps1 register -Client claude
.\start.ps1 register -Client opencode
.\start.ps1 register -Client codex
.\start.ps1 register -Client deepseek-harness -Config 'C:\path to host\cordis.yml'
```

若本机策略禁止运行脚本，请遵守组织策略。可在 PowerShell 直接运行 Python，以下示例选用 Codex。已有服务时跳过 init.py 和 server.py。

```powershell
py -3.12 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
.\.venv\Scripts\python.exe -X utf8 init.py
.\.venv\Scripts\python.exe -X utf8 server.py
# 在另一个窗口执行
.\.venv\Scripts\python.exe -X utf8 scripts\check.py
.\.venv\Scripts\python.exe -X utf8 register.py codex
```

Windows 连接信息以明文保存在 `%LOCALAPPDATA%\ticket-mcp\connection.json`，沿用当前用户目录的访问权限。请勿共享此文件。关闭前台进程后可再次执行 `.\start.ps1 start`。Windows 原生启动与四端连接仍待实机验证。

## macOS 与 Linux 安装流程

在项目根目录执行。适用 macOS 和 Linux，推荐 uv 或带 venv 的 Python 3.12。客户端与服务应运行在同一主机和网络空间。服务名为 `ticket`，使用 Streamable HTTP，地址为 `http://127.0.0.1:8787/mcp`。

### 1 · 检查本机服务

```sh
python3 scripts/check.py
```

- 输出 `OK · ticket · 21 tools · ticket_list + note_list + todo_list` 时，确认是目标实例，执行 `sh scripts/deps.sh` 准备注册工具，然后直接去第 3 步。
- 连接被拒绝时进入第 2 步。其他错误先检查端口、服务及数据库。不要停止未知进程或替换已有配置。
- 仅有 uv 时可以用 `uv run --no-project --python 3.12 scripts/check.py`。

### 2 · 首次启动

需要本机 MySQL 8 和已创建的空库。专用用户只需该库的 CREATE、REFERENCES、SELECT、INSERT、UPDATE 权限。Docker 请将数据库端口映射到本机回环地址。

```sh
sh scripts/setup.sh
.venv/bin/python -B server.py
```

首次初始化需要真人在交互终端输入端口、库名、登录名和口令。AI 没有交互终端时请用户在本机执行第一条命令，随后继续。不要索取聊天中的口令、打印配置或把登录信息写进项目。登录信息以明文保存到项目外的 `~/.config/ticket-mcp/connection.json`，权限为 600。重复建表保留已有记录。

服务在前台运行。保持该终端开启，在另一终端运行 `.venv/bin/python scripts/check.py`，通过后继续。日后可用 `./start.sh` 启动。macOS 可选择先退出前台服务，再从固定目录运行 `.venv/bin/python scripts/autostart.py` 安装登录启动项。

### 3 · 只执行目标客户端对应的一行

| 客户端 | 注册命令 | 客户端检查 |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/mcp) | `.venv/bin/python register.py claude` | `claude mcp get ticket` |
| [OpenCode](https://opencode.ai/docs/mcp-servers/) | `.venv/bin/python register.py opencode` | `opencode mcp list` |
| [Codex](https://developers.openai.com/codex/mcp/) | `.venv/bin/python register.py codex` | `codex mcp get ticket` |
| [DeepSeek-Harness](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-client/README.md) | `.venv/bin/python register.py deepseek-harness --config /path/to/cordis.yml` | 重载目标配置，检查 `mcp__ticket__ticket_list` |

Claude 指 Claude Code CLI。Claude Code 和 Codex 使用各自 CLI 的用户配置。首次仅安装 Codex 也可在第 2 步运行 `./start.sh --codex` 一并注册。

## 安装、自动升级和验证 Skill

即使复用了已运行的服务，也要为目标客户端执行上方对应的注册命令。Claude Code、Codex 和 OpenCode 注册时会安装 [ticket-report](SKILL.md)，自动更新旧版并回读校验。更新仓库后重新运行注册命令即可升级，无需常驻更新进程。Git 允许快进时可用 `git pull --ff-only`，若历史分叉，先检查本地改动，避免覆盖。

安装器会替换同名且格式有效的 Skill，包括其中的本地修改。仅在内容变化时将上一版保存在安装目录的 `.previous`。个人偏好请写在客户端指令中。MCP 配置冲突、其他同名目录下的不同技能或符号链接需人工核对。

1. **验证文件。** 执行 `.venv/bin/python register.py codex --verify-skill`。Windows PowerShell 使用 `.\.venv\Scripts\python.exe -X utf8 register.py codex --verify-skill`。按需将 codex 换成 claude 或 opencode。此命令只读检查，文件缺失或与仓库版本不一致时返回失败。
2. **验证加载。** 重载客户端或开启新会话，在可用技能列表中找到 ticket-report，让 AI 使用它说明工单流程，无需实际建单。无法确认时明确报告“文件已安装，加载待验证”。
3. **验证 MCP。** 按下文检查服务与客户端工具。仅凭工具调用成功无法确认 Skill 已加载。

DeepSeek-Harness 需按下文手动配置工作流，并核对当前 Agent 生效的指令。安装器不自动管理 Harness 原生技能。


<details>
<summary>OpenCode 自定义配置或 JSONC</summary>

默认合并用户配置目录下的 `opencode/opencode.json`。如果使用自定义配置、注释或其他格式，请保留已有服务器，将下面的 ticket 条目合并到实际使用的 mcp 对象中。手动安装时将 SKILL.md 放到 OpenCode 配置目录的 skills/ticket-report/ 下。

```json
{
  "mcp": {
    "ticket": {"type": "remote", "url": "http://127.0.0.1:8787/mcp", "enabled": true, "oauth": false}
  }
}
```
</details>

<details>
<summary>DeepSeek-Harness 的 Cordis 与桌面版配置</summary>

选择一种方式，避免重复注册。先确认目标 Host 可加载 @deepseek-ai/dsh-mcp-client，已在 Settings 登记的服务无需重复添加。

- 自管 Cordis 时将示例路径替换为实际生效的配置路径。脚本只支持顶层块列表，在末尾追加一项。其他结构请在目标作用域内手动加入以下条目。
- 使用 [Web 或 Desktop 管理器](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-manager/README.md) 时在 Settings 的 MCP 管理界面添加同名服务，按下方 config 填写传输方式和地址。不要同时运行注册脚本。

```yaml
- id: mcp-ticket
  name: '@deepseek-ai/dsh-mcp-client'
  config:
    serverName: ticket
    transport: streamable-http
    url: http://127.0.0.1:8787/mcp
```

根据 [SKILL.md](SKILL.md) 设置目标 Agent 的工单规则。安装器不改写 Harness 的提示词。已验证配置生成与重复执行，尚未在 Harness 实例上联调。
</details>

### 4 · 验收

重载目标客户端或新开会话，确认能发现 ticket_create、ticket_add、ticket_update、ticket_finish、ticket_cancel、ticket_list 和 ticket_get 及下方六个待办工具和八个便签工具。让客户端调用一次 ticket_list，空列表也算成功。若工具带前缀，使用客户端实际显示的名称。仅看到配置条目时应报告“已注册，连接待验证”。

打开 [票据室](http://127.0.0.1:8787/) 查看看板。服务仅供可信本机使用，无远程鉴权，请勿对外转发。

## 废弃工单或事项

- 整单废弃调用 `ticket_cancel`，传入 `id`、`agent`、最新 `version` 和非空原因 `reason`。工单锁定，保留原事项状态和历史。使用 `ticket_list(status="cancelled")` 或「已废弃」筛选查看，未交付和已交付筛选均排除废弃单。
- 单项废弃调用 `ticket_update`，除身份和版本外传入从 1 开始的 `task`、`state="cancelled"` 和写明原因的 `note`。废弃项可查，不计入完成率。其余事项完成后可以交付。最后一个有效事项如需废弃，请改用整单废弃。

废弃不可撤销，不能修改已交付工单，也不会终止后台进程。

## 个人待办

打开[待办看板](http://127.0.0.1:8787/todos)，点「新建待办」填写标题，按需添加最多 60 个分项。点击分项即可完成或重新打开。打开完整小票可以编辑或删除整张待办。回收站保留 7 天，恢复时保留勾选进度。到期后服务会永久清除待办及更新记录。

- 用 `todo_create` 创建，用 `todo_list` 搜索或筛选，用 `todo_get` 读取详情与版本。
- 用 `todo_update` 修改标题、清单或勾选状态。用 `todo_delete` 删除整张待办，用 `todo_list(status="trash")` 查看回收站，用 `todo_restore` 恢复。写入已有待办时传入 id 和最新 version。

个人待办按 UTC+08:00 的创建日分组。网页和 MCP 共用用户数据目录下的 SQLite 数据库，启动时自动建表。

## 便签室

**知识库前的缓冲站。先记下未成形的想法，再由 AI 整理成知识。** 在[便签室](http://127.0.0.1:8787/notes)按日期浏览带署名、摘要的小票，点击展开阅读或编辑。无需关联工单。

- `note_create` 传 agent、title、markdown。`note_update` 传 id、最新 version、标题和正文，保留原作者。
- `note_list`、`note_search`、`note_get` 分别用于浏览、搜索和读取原文。加 archived=true 浏览归档区。
- `note_export` 传 id，返回文件清单和本机 ZIP 下载地址。在同一台机器下载，包含带署名及图表源码的 index.md 和正文引用的本地图片。版本变化或便签删除后原链接失效。
- `note_archive` 和 `note_restore` 传 id 和 version。**归档满七天后永久删除正文和所有附件**，到期前恢复可取消删除。服务启动时及运行期间每分钟清理一次。未归档便签和主动下载的副本不受影响。

便签存放在 `~/.local/share/ticket-mcp/notes`，不写 MySQL。images 参数用文件名映射到 Base64，正文用 `![配图](assets/example.png)` 引用。每次提交正文最多 256 KiB，PNG、JPEG 或 WebP 图片合计最多 4 MiB。不自动加载外部图片。

如需本机渲染 PlantUML，请在服务 PATH 中准备 Java 17 或以上版本。将 [PlantUML JAR](https://plantuml.com/download) 放到 `.runtime/plantuml.jar` 或设置 `PLANTUML_JAR`，调整环境后重启。部分图形还需 Graphviz。正文使用 plantuml 围栏代码块，未装 Java 仍可查看源码。

## 项目结构与维护

| 功能 | 文件 |
| --- | --- |
| 环境、建表、连接 | scripts/deps.sh、init.py、schema.sql、connection.py |
| 业务与协议 | tickets.py 管理票据，todos.py 管理个人待办，protocol.py 分发 MCP 请求 |
| HTTP 与界面 | server.py、web/ |
| 客户端 | register.py 选择 clients/ 下的适配器 |
| 验收 | scripts/check.py 只读检查，test_tickets.py 测试事务 |

在独立测试库执行 `.venv/bin/python -m unittest`。测试事务会回滚，自增编号可能产生间隔。移除 macOS 启动项时先执行 `launchctl bootout gui/$(id -u)/local.ticket-mcp`，再移除 `~/Library/LaunchAgents/local.ticket-mcp.plist`。移除客户端配置不会清除数据库。
