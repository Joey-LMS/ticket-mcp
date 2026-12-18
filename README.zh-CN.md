# Ticket MCP · 票据室

[English](README.md) · **简体中文**

在本机看板上跟进多位编程助手的工作。Agent 通过 MCP 登记计划、更新进度、归档交付。小票按 UTC+08:00 的日期并排展示，支持按标题、Agent 和单号搜索。[个人待办](#个人待办)单独管理。[便签室](#便签室)暂存未成形的想法，方便后续交给 AI 整理成知识。

**一个 Rust 可执行文件**内置网页和 **27 个 MCP 工具**，无需构建前端，也无需运行 Python 服务。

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

在本机编程助手里打开这个仓库，发送下面这段话。

> 请按本仓库 README 识别操作系统和当前客户端，安装或升级 Ticket MCP 及配套的 ticket-report Skill。先确认已有服务来源，复用运行正常的目标 Rust 实例，保留原有配置与数据。数据库口令由我在终端输入。先验证 Skill 文件，再确认客户端已加载 ticket-report。检查全部 27 个 MCP 工具并只读调用 ticket_list，不展示工单内容。分别报告 MCP 连接、Skill 安装和 Skill 加载结果，注明待重启或人工处理的步骤。

## 安装前准备

在项目根目录执行命令。客户端和服务需要共享本机回环网络。服务名为 `ticket`，使用 Streamable HTTP，地址为 `http://127.0.0.1:8787/mcp`。服务没有远程鉴权，请勿对外转发。

- **构建**需要当前稳定版 Rust（1.96 或更高）、Cargo 和系统 C 编译工具链，用于编译随程序提供的 SQLite。
- **客户端辅助脚本**使用 Python 3.12，注册依赖 PyYAML。Python 也用于检查、测试和安装可选的 macOS 登录启动项。日常运行服务只需 Rust 可执行文件和本机数据库。
- **首次安装**需要本机 MySQL 8 和已创建的空库。为专用用户授予该库的 `CREATE`、`REFERENCES`、`SELECT`、`INSERT`、`UPDATE` 权限。Docker 仅将数据库端口映射到本机回环地址。在交互终端输入连接信息，切勿在对话中发送口令、打印配置或将凭据存入项目。
- **旧版升级**沿用原 MySQL 表、连接文件、SQLite 待办和便签目录。先确认旧进程和启动方式。如果是自己的 Python 旧服务，先通过原启动方式停用，再启动 Rust 版。原有登录启动项按[维护说明](#项目维护)替换。不要停止未知进程。核对服务检查输出的版本与 `Cargo.toml` 的包版本。单靠工具数量无法判断是否已换成 Rust 版。

按系统选择 [Windows](#windows) 或 [macOS 与 Linux](#macos-与-linux)。只需独立运行服务时，可直接用 [Rust 命令](#rust-命令与存储)。

## Windows

适用于 Windows 10/11 的原生 PowerShell。安装 Windows 版 Python 3.12，确保能用 py 启动器或 PATH 中的 `python.exe`。不要与 WSL 共享虚拟环境。

1. 运行 `.\start.ps1 setup` 构建发布版并安装注册依赖，再运行 `.\start.ps1 check`。setup 阶段不初始化 MySQL。
2. 目标 Rust 实例检查通过时直接注册。连接被拒绝时执行 `.\start.ps1 start`，仅当缺少连接文件时执行 `init`，随后在前台启动服务。保持窗口开启，在另一窗口运行 `.\start.ps1 check`。其他错误先排查服务、端口和数据库。
3. **只执行目标客户端的一条命令**。自管 DeepSeek-Harness 时，将当前终端的 `CORDIS_CONFIG` 环境变量设为实际生效的 YAML 文件路径。使用 Settings 的部署请查看[手动配置说明](#安装自动升级和验证-skill)。

```powershell
.\start.ps1 register -Client claude
.\start.ps1 register -Client opencode
.\start.ps1 register -Client codex
.\start.ps1 register -Client deepseek-harness -Config $env:CORDIS_CONFIG
```

<details>
<summary>PowerShell 脚本受限制时直接运行命令</summary>

请遵守组织策略。以下示例使用 Codex。复用已有服务时跳过构建和服务命令。仅在首次初始化或补建缺失表时运行 `init`。

```powershell
py -3.12 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
cargo build --release --locked
.\target\release\ticket-mcp.exe init
.\target\release\ticket-mcp.exe serve
# 在另一窗口执行
.\.venv\Scripts\python.exe -X utf8 scripts\check.py
.\.venv\Scripts\python.exe -X utf8 register.py codex
```

</details>

Windows 连接信息以明文保存在 `%LOCALAPPDATA%\ticket-mcp\connection.json`，沿用当前用户目录的访问权限。请勿共享此文件。Windows 原生启动与客户端连接仍待实机验证。接下来[验证 Skill](#安装自动升级和验证-skill)。

## macOS 与 Linux

### 1. 检查本机服务

```sh
python3 scripts/check.py
```

只有 uv 时可用 `uv run --no-project --python 3.12 scripts/check.py`。通过时会显示 27 个工具，并成功读取 `ticket_list`、`note_list` 和 `todo_list`。确认是目标 Rust 实例后，执行 `sh scripts/deps.sh` 准备注册工具，直接去第 3 步。连接被拒绝时进入第 2 步。其他错误先检查服务、端口和数据库。

### 2. 启动服务

```sh
./start.sh
```

脚本自动构建，在缺少连接文件时执行 `init`，随后在前台启动服务。根据提示在本机输入 MySQL 端口、库名、登录名和口令。AI 没有交互终端时请用户在本机执行这一步。连接信息以明文保存在项目外的 `~/.config/ticket-mcp/connection.json`，权限为 `600`。

安装 Codex 时，可改用 `./start.sh --codex` 一并注册客户端和 Skill，然后跳过第 3 步。两种方式都需要保持终端开启，并在另一个终端重新检查服务。

### 3. 注册一个客户端

尚未准备注册工具时，执行一次 `sh scripts/deps.sh`。它使用 uv 或带 venv 的 Python 3.12，在 `.venv` 中安装 PyYAML。Claude Code 和 Codex 使用各自 CLI 的用户配置。自管 DeepSeek-Harness 时，先将当前终端的 `CORDIS_CONFIG` 设为实际生效的 YAML 文件路径。

| 客户端 | 注册命令 | 客户端检查 |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/mcp) | `.venv/bin/python register.py claude` | `claude mcp get ticket` |
| [OpenCode](https://opencode.ai/docs/mcp-servers/) | `.venv/bin/python register.py opencode` | `opencode mcp list` |
| [Codex](https://developers.openai.com/codex/mcp/) | `.venv/bin/python register.py codex` | `codex mcp get ticket` |
| [DeepSeek-Harness](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-client/README.md) | `.venv/bin/python register.py deepseek-harness --config "$CORDIS_CONFIG"` | 重载目标配置，检查 `mcp__ticket__ticket_list` |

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

- 自管 Cordis 时使用实际生效的配置路径。脚本只支持顶层块列表，在末尾追加一项。其他结构请在目标作用域内手动加入以下条目。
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

## 安装验收

重载目标客户端或新开会话，确认能发现全部 27 个工具。工单有 `ticket_create`、`ticket_add`、`ticket_update`、`ticket_finish`、`ticket_cancel`、`ticket_list`、`ticket_get`、`ticket_export`、`ticket_mark` 九个工具，另有四个[研究报告工具](#研究报告)、六个[个人待办工具](#个人待办)和八个[便签工具](#便签室)。若名称带前缀，以客户端实际显示为准。在客户端调用一次 `ticket_list`，空列表也算成功。仅看到配置条目时应报告“已注册，连接待验证”。

打开[票据室](http://127.0.0.1:8787/)查看看板。

## 星标与补写结论

顶部的「便签」「待办」「工单」始终按同一顺序排列。进入工单后，点击小票编号旁的星形按钮即可标星，再点一次取消。用[星标筛选](http://127.0.0.1:8787/?starred=true)集中查看，也可以叠加交付状态、作者、日期和搜索条件。

星标和结论是两个独立字段，适用于所有工单。星标无需结论，填写或编辑结论也无需标星。打开完整小票，在完成进度下点击「补写结论」或「编辑结论」。可以只保存结论，或用「保存并标星」一次完成两项操作。标注不会改变工单状态、交付摘要、报告正文或归档日期。

Agent 在用户要求时调用 `ticket_get` 读取工单，再用 `ticket_mark` 传 `id`、最新 `version` 和 `starred` 或 `conclusion`，也可以同时传入两项。省略的字段保持原值。用 `ticket_list(starred=true)` 列出星标票。标注会更新工单版本，冲突时重新读取并核对。

## 在小票底部写研究结论

交付时，`ticket_finish` 的必填参数 `summary` 记录完成的工作和核验情况。复杂研究可另传 `conclusion`，写清本轮判断、关键依据和适用范围。它接受 1 至 1600 个字符的纯文本，支持换行。归档后原事项和交付摘要锁定，结论仍可通过小票或 `ticket_mark` 编辑。

看板显示结论预览，打开完整小票或调用 `ticket_get` 可读全文。日常任务通常省略 `conclusion`，小票不会显示空栏。

## 研究报告

一张工单可以附一份长期保留的 Markdown 报告。小票底部显示结论、字数和图数。点「阅读报告」可按目录跳转、放大图片、复制阅读链接或下载 ZIP。PNG 小票只显示结论和报告统计。

**一次交付**时，给 `ticket_finish` 同时传入 `summary`、`conclusion` 和 `report`。使用真实工单的 `id`、`agent` 和最新 `version`。例如，下面是 `report` 参数的值。

```json
{"markdown":"## 方法\n\n逐期比较两个窗口。\n\n## 结果\n\n三期领先，一期落后。样本不足以判断能否跨年延续。"}
```

**分段撰写**时，每次修改都传工单的 `id`、所属 `agent` 和最新 `version`。普通进度更新和报告修改共用工单版本。先核对已有内容，再用返回的新版本继续。

| 工具 | 用法 |
| --- | --- |
| `ticket_report_write` | 传 `markdown`、可选 `images` 和 `mode`。`replace` 写入或整篇替换，保留仍引用的配图。`append` 按原文拼接，段首换行自行提供，新增图片须用新文件名。 |
| `ticket_report_get` | 只传工单 `id` 即可读原文和文件清单。默认每页 12,000 字符，`limit` 最大 65,536。续读将 `next_offset` 作为 `offset`，并把 `report.version` 作为 `report_version`，直至 `next_offset` 为空。 |
| `ticket_report_export` | 传工单 `id`，获取 ZIP 下载地址和文件清单。ZIP 含 `index.md` 原文和 `assets/` 引用的原图，公式及 PlantUML 保留源码。草稿变化后需重新获取链接。 |
| `ticket_report_discard` | 仅在用户确认后删除未交付的报告草稿及附件。工单事项保留。 |

通过 `ticket_get` 返回的 `report.url` 预览。已有草稿时，交付只传 `summary` 和 `conclusion` 等常规参数，省略 `report`。服务会把当前草稿随工单锁定。发生超时先重读版本和正文，避免重复追加。

正文支持表格、代码块、`plantuml` 围栏和行内 `$...$`、独立 `$$...$$` 公式。公式在本机转为 MathML，不支持或过于复杂的公式保留 TeX 原文。PlantUML 依赖本机 Java 和 JAR。正文上限 1 MiB。图片用 `![说明](assets/curve.png)` 引用，`images` 是文件名到 Base64 的映射，支持 PNG、JPEG、WebP、GIF。文件名使用字母、数字、短横线、下划线和小写扩展名。单次上传图片合计最多 4 MiB，每份报告最多 128 张、合计 32 MiB。外部图片和越界路径会被拒绝。

MySQL 工单记录关联信息，正文和图片存放在数据目录的 `reports/`，不受便签七天清理影响。迁移时需同时保留数据库和本地数据目录。

## 导出工单 PNG

用工单 ID 调用 `ticket_export`，或打开完整小票点击「导出 PNG」。工具返回 PNG 图片、文件名和当前版本的本机下载链接。工单有更新时请重新导出。图片包含全部事项、最新备注、交付摘要和已填写的结论，完整更新记录可在看板查看。

仅此功能需要 Node.js 22+ 和本机 Chrome。确保服务的 PATH 中能找到 Node.js。若 Chrome 不在默认位置，请将 `CHROME_PATH` 指向 Chrome 可执行文件并重启服务。缺少这两项依赖仍可使用网页和文字工具。

## 废弃工单或事项

- 整单废弃调用 `ticket_cancel`，传入 `id`、`agent`、最新 `version` 和非空原因 `reason`。工单锁定，保留原事项状态和历史。使用 `ticket_list(status="cancelled")` 或「已废弃」筛选查看，未交付和已交付筛选均排除废弃单。
- 单项废弃调用 `ticket_update`，除身份和版本外传入从 1 开始的 `task`、`state="cancelled"` 和写明原因的 `note`。废弃项可查，不计入完成率。其余事项完成后可以交付。最后一个有效事项如需废弃，请改用整单废弃。

废弃不可撤销，不能废弃已交付工单，也不会终止后台进程。

## 个人待办

打开[待办看板](http://127.0.0.1:8787/todos)，点「新建待办」填写标题，按需添加最多 60 个分项。点击分项即可完成或重新打开。打开完整小票可以编辑或删除整张待办。回收站保留 7 天，恢复时保留勾选进度。到期后服务会永久清除待办及更新记录。

- 用 `todo_create` 创建，用 `todo_list` 搜索或筛选，用 `todo_get` 读取详情与版本。
- 用 `todo_update` 修改标题、清单或勾选状态。用 `todo_delete` 删除整张待办，用 `todo_list(status="trash")` 查看回收站，用 `todo_restore` 恢复。写入已有待办时传入 id 和最新 version。

个人待办按 UTC+08:00 的创建日分组。网页和 MCP 共用用户数据目录下的 SQLite 数据库，启动时自动建表。

## 便签室

**知识库前的缓冲站。先记下未成形的想法，再由 AI 整理成知识。** 在[便签室](http://127.0.0.1:8787/notes)按日期浏览带署名、摘要的小票，点击展开阅读或编辑。无需关联工单。

- `note_create` 传 agent、title、markdown。`note_update` 传 id、最新 version、标题和正文，保留原作者。
- `note_list`、`note_search`、`note_get` 分别用于浏览、搜索和读取原文。加 `archived=true` 浏览归档区。
- `note_export` 传 id，返回文件清单和本机 ZIP 下载地址。在同一台机器下载，包含带署名及图表源码的 index.md 和正文引用的本地图片。版本变化或便签删除后原链接失效。
- `note_archive` 和 `note_restore` 传 id 和 version。**归档满七天后永久删除正文和所有附件**，到期前恢复可取消删除。服务启动时及运行期间每分钟清理一次。未归档便签和主动下载的副本不受影响。

便签存放在 `~/.local/share/ticket-mcp/notes`，不写 MySQL。images 参数用文件名映射到 Base64，正文用 `![配图](assets/example.png)` 引用。每次提交正文最多 256 KiB，PNG、JPEG 或 WebP 图片合计最多 4 MiB。不自动加载外部图片。

如需在本机渲染图表，请在服务 PATH 中准备 Java 17 或更高版本。将 [PlantUML JAR](https://plantuml.com/download) 放到 `.runtime/plantuml.jar` 或设置 `PLANTUML_JAR`，调整环境后重启。部分图形还需 Graphviz。每个 `plantuml` 围栏代码块写一张图，未装 Java 仍可查看源码。

## Rust 命令与存储

```sh
cargo build --release --locked
./target/release/ticket-mcp init
./target/release/ticket-mcp serve
```

修改 Rust、工具定义或网页资源后需要重新构建。如果 Cargo 默认将产物输出到别处，给构建命令加 `--target-dir target`，确保脚本能找到程序。按需运行 `init`，它会复用已有连接配置，补建缺失的 MySQL 表并保留记录。在 macOS 或 Linux 上，`sh scripts/setup.sh` 会构建程序、安装 Python 辅助依赖并显式运行 `init`，完成后退出。默认命令 `serve` 会检查已有表，不会创建 MySQL 表。

| 参数 | 用途 |
| --- | --- |
| `--config` | 项目外的私有连接文件。Unix 权限设为 `600`。 |
| `--data-dir` | 存放 `todos.sqlite3`、`notes/` 和 `reports/`，默认使用 `~/.local/share/ticket-mcp`。 |
| `--runtime-dir` | 可选的本地图表依赖目录，默认为工作目录下的 `.runtime`。 |
| `--port` | 本机回环端口，随附的检查和注册脚本使用 `8787`。 |

## 项目维护

| 功能 | 文件 |
| --- | --- |
| 启动和存储 | `src/main.rs`、`src/config.rs`、`schema.sql` |
| MCP 和 HTTP | `src/rpc.rs`、`src/tools.json`、`src/http.rs` |
| 工单、研究报告、待办和便签 | `src/tickets.rs`、`src/reports.rs`、`src/todos.rs`、`src/notes.rs`、`src/notes/` |
| 看板和 PNG | `web/`、`src/png.rs` |
| 注册与检查 | `register.py`、`clients/`、`SKILL.md`、`scripts/check.py` |

安装注册工具后，可用 `.venv/bin/python -m unittest test_skill` 验证 Skill 升级。在仓库根目录运行下列服务测试。集成测试通过本机 Docker 启动隔离的 `mysql:8.0.46` 实例。最后一条命令加 `--png` 可测试本机 Chrome 导出。将 `TICKET_TEST_RUNTIME` 设为包含 PlantUML 运行依赖的目录，可测试图表渲染。

```sh
cargo test --locked
cargo build --release --locked
python3 tests/integration.py
```

macOS 安装登录启动项时，先构建程序并停止前台服务，再从固定的项目目录运行 `python3 scripts/autostart.py`。登录项以项目根目录为工作目录，启动 `target/release/ticket-mcp`，进程退出后自动重启。若需指定 `CHROME_PATH` 或 `PLANTUML_JAR`，请在安装登录项之前设置。移除或替换登录项时，先执行 `launchctl bootout gui/$(id -u)/local.ticket-mcp`，再移除 `~/Library/LaunchAgents/local.ticket-mcp.plist`。移除客户端配置不会清除数据库。
