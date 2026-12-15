<img src="public/logo.svg" alt="" width="96">

# SECS Simulator

[![License](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

Desktop **SECS/HSMS-SS & SECS-I (TCP/IP)** dual-role simulator (Host / Equipment).

桌面端 **SECS（HSMS-SS / SECS-I on TCP/IP）双角色模拟器**（Host / Equipment），基于 **Tauri 2 + Vue 3 + TypeScript**，协议栈通过 **独立打包** 引用 [`secs4rs`](src-tauri/vendor/secs4rs)（类似 C# 引用 NuGet/DLL，而非源码工程强绑定）。

图文操作说明见 [使用手册](docs/使用手册.md)。

## 协议栈依赖（secs4rs）

| 项 | 说明 |
|---|---|
| 引用方式 | 项目内 vendored crate（`src-tauri/vendor/secs4rs`） |
| 包版本 | `0.1.0`（见 `src-tauri/Cargo.toml`） |
| 包归档 | `src-tauri/vendor/secs4rs-0.1.0.crate`（`cargo package` 产物） |

升级协议栈（从 secs4rs 源码重新打包并替换 vendor）：

```bash
./scripts/vendor-secs4rs.sh /path/to/secs4rs
cd src-tauri && cargo check
```

## 核心模型：预制消息库

行为完全由 **消息目录（Message Catalog）** 驱动（无独立 Rules/GEM 面板）：

1. 新建会话默认导入仓库内 [`default.SMD`](default.SMD)；也可 **导入 SMD** 替换为其它 GWGEM 风格字典，或 **导出 SMD** 回写标准 `.SMD` 文件
2. 左侧 **按 Pair/SxFy 分组树**（蓝/黄箭头表示 H→E / H←E，绿点 = AutoReply）
3. **右键菜单**：Edit Property / Edit Body / Send / Copy / Delete / Toggle AR / New（勾选「不记录日志」后该消息收发不写入日志）
4. **双击** 消息节点 → 属性弹窗；双击 body 行 → Body 弹窗
5. 收到带 AR 的入站 primary 时，按 `PairName` 自动回配对 secondary（支持设置回复延迟 ms 与 `{{变量名}}` 模板插值）

## 日志与排错

- **事务配对与耗时**：按 `SystemBytes` 自动配对 Primary/Secondary 及控制帧，选中行时高亮对端行并展示往返耗时（RTT ms），支持「跳转配对」。
- **日志导出与过滤**：支持隐藏 Linktest 控制帧，支持导出为文本（`.txt`）或 JSON（`.json`）到下载目录。
- **一键复用**：日志详情可直接「编辑重发」（带入 SML 发送弹窗）或「存到消息库」（解析为结构化正文树）。

## 连接与异常测试

- 支持 **HSMS-SS**（T3/T5/T6/T7/T8、Linktest、时钟 A16/A12）与 **SECS-I on TCP/IP**（T1/T2/T3/T4、重试次数、Master/Slave）。
- 连接打开后可通过顶栏「测试」菜单进行异常与边界测试：手动发送 **Linktest** / **Separate**、发送 **S9F1/3/5/7/9/11** 错误报文、实时调整 **自动回复延迟（ms）**。
- 侧边栏支持 **全开 / 全关** 及会话右键 **复制会话**，方便多机台联调。

## SML 发送

消息页右上的「SML 发送」可以发一条消息库里没有的消息：手写或粘贴 SML，以 `.` 结束，带 `W` 表示等待回复。日志里「复制 SML」的内容可以直接贴进来。放不进类型的数值（如 `<U1 300>`）会被拒绝。不支持 J 和双字节字符类型。

## 流程（Flow）

在会话的「流程」页把节点拖到画布上连线，让模拟器按步骤收发消息。可以先用「模板」生成一条再改。

### 节点

| 节点 | 作用 |
|---|---|
| 触发 | 流程起点：手动、链路 Selected、入站消息、周期 |
| 发送 | 发一条消息库里的消息（从左侧目录拖入）；带 W 的会等回复（超时按会话 T3） |
| 延时 | 等待指定毫秒 |
| 等待入站 | 等指定的 SxFy，超时时间可设 |
| 分支 | 按回复、收到消息的字段或会话变量分多路，按顺序匹配，都不满足走 `else` |
| 变量 | 读写或递增/递减会话级 KV 变量（支持从上游消息字段复制） |

流程工具栏支持 **复制流程** 以及打开 **会话变量** 弹窗实时查看和编辑变量；发送节点字段赋值支持固定值、当前时间、会话变量、取自上游消息，并支持在固定文本中使用 `{{变量名}}`。

### 触发

- **入站消息**：从消息库选一条，可加正文字段条件（全部满足 / 任一满足）；不加条件则收到同样的 SxFy 即触发。
- 流程正忙时新到的入站触发会排队（最多 100 条），逐条执行。
- 除「运行」按钮外的自动触发，需要打开顶栏的「自动」。

### 字段赋值

发送节点可以改这一次发出的字段，不改消息库。值的来源：

- 固定值
- 当前时间（格式按会话的时钟设置）
- 取自上游节点收到的消息

取自请求消息并要由流程回复时，请关掉这条请求消息的 **AR**，否则模拟器会先自动回复。取不到来源值时流程中止。

### 超时与失败

发送（带 W）和等待节点右侧的 **T** 是超时出口；不连线时超时会中止流程。出错的节点会在画布上标红，原因显示在顶部横幅和下方日志里。删除节点或连线后可用撤销按钮或 `Cmd/Ctrl+Z` 恢复。

## 场景导入导出与备份

顶栏「场景」菜单：

- **导出**：把全部会话（连接配置、消息库、流程）写成下载目录里的 `secs-<时间>.secs-scenario.json`。
- **导入**：替换现有的全部会话（需先关闭会话）；替换前会自动导出一份当前配置。

应用自身的配置保存在系统应用数据目录的 `app-state.json`，上一次保存的内容留作 `app-state.json.bak`。文件损坏时会另存为 `app-state.damaged-<时间>.json` 并从备份恢复。

## 语言与主题 / Language & Theme

- **语言**：中文 / English（顶栏下拉，`secs-sim-locale`）
- **主题**：浅色 / 深色（顶栏下拉，`secs-sim-theme`；默认跟随系统 `prefers-color-scheme`）

Language and theme are header switchers, persisted in `localStorage`.

## 开发

包管理器只用 **pnpm**（不要用 npm / yarn）。

```bash
pnpm install
pnpm tauri dev
```

```bash
cd src-tauri && cargo test --lib   # 后端
pnpm test                          # 界面与前端逻辑（Playwright，需本机装有 Chrome；后端用模拟数据）
```

排版检查在 `tests/layout.spec.ts`：中英文 × 最小窗口与默认窗口逐个界面检查控件对齐与间距、文字截断与换行、重叠和漏翻（规则见 `tests/audit.ts`）。**新增页面或弹窗时，在这个文件里加一步打开它。**

## 快速联调

1. 侧栏 **Pair** 创建 Equip(Passive) + Host(Active) 于 `:5001`（已带 `default.SMD`）
2. 先 Open **Equip**，再 Open **Host**，状态变为 Selected
3. 在 Host 选中 `S1F13` / `S1F1` 等消息点 **Send**，Equip 按 AR 自动回包
4. 在消息列表勾选/取消 **AR** 即可控制是否自动回复

## 布局

```
Sessions │ Connection bar
         │ Tabs: Messages / Flow
         ├ Messages list │ Message editor (body / AR / Send)
         └ Transaction log
```

## 界面规范

新界面使用 [`src/ui/`](src/ui/README.md) 里的设计变量、通用样式类和组件。

## 开发者 / Developer

**Kairo**

## License

© 2026 Kairo · [Apache License 2.0](LICENSE).
