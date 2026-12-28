# HandyPort

<img src="assets/icon.png" width="96" alt="HandyPort icon">

简体中文 | [English](README.en.md)

**HandyPort** 是一个快捷方便、简单易用的 Windows / macOS 桌面端 **COM 串口 / USB HID / 网络** 调试助手，使用 Rust 与 [cpui](https://github.com/DEEIX-AI/cpui) 0.4.3（CPU 渲染的即时模式 GUI）编写。功能与界面参考纸飞机（ComAssistant）、SuperCom 与 Winc，内置自定义协议解析、Modbus 主从站、数据可视化、Lua 脚本、日志导出与一键上传等能力。

## 功能特性

### 连接

- **COM 串口**：波特率预设与自定义、数据位、校验位、停止位、流控、DTR/RTS 实时控制、CTS/DSR/CD/RI 信号线状态。
- **USB HID**：设备枚举与 VID/PID 过滤、显示全部 HID、描述符解析（输入/输出/Feature 报告长度）、报告 ID（默认 `1`）、输出长度填充/截断、接收报告 ID 裁剪、Feature 报告读写。
- **网络串口**：TCP 客户端、TCP 服务端、UDP。
- 自动重连、设备热插拔刷新、多会话管理（重命名 / 复制 / 关闭）、窗口置顶。

### 数据收发

- 显示：ASCII / HEX / HEX+ASCII、UTF-8 / GBK、时间戳（格式可配置并即时重排已有日志）。
- 发送：文本 / HEX、行尾符、多行批量发送（行间延时）、循环发送（独立开关，可与多行批量同时使用）。
- 全局发送历史持久化并跨会话共享（最多 200 条，支持搜索 / 使用 / 删除 / 清空）。
- 发送本地文件、快捷命令（支持分组与排序）、发送工具：HEX↔文本、插入时间戳、JSON 格式化、合并行、CRC16 / CRC32 / 累加和。
- 自动应答规则（关键字或 `re:` 正则，支持文本 / HEX、延迟与冷却）。

### 自定义解析与协议

- **拆帧**：分隔符（支持 `\n`、`\xNN` 等转义）、帧头帧尾、长度字段（1/2/4 字节、大小端、调整值）、固定长度。
- **帧校验**：CRC16 / CRC32 / Sum8，可选大小端；失败可丢弃或保留高亮。
- **字段提取**：正则字段（仅对负载部分生效），字段名用于曲线通道与数值显示。
- **过滤与高亮**：关键字过滤/高亮、彩色高亮规则弹窗、关键字提示（提示音 + 任务栏闪烁）。
- **Lua 脚本钩子**：`_after_receive` 可替换接收数据，并调用 `log(...)` / `send(...)`；`_before_send` 可改写待发送数据。

### Modbus RTU

- 主站组帧：01 / 02 / 03 / 04 / 05 / 06 / 08 / 0F / 10 / 11，响应帧解析、CRC 校验与异常码说明，支持周期轮询。
- 从站模拟：内存线圈与寄存器，自动响应上述功能码，支持广播写与异常码。
- 批量轮询表：每行 `从机 功能码 起始 数量`（如 `1 3 0 10`），定时轮询并展示结果。

### 数据可视化

以主区 Tab 切换并独占整个内容区域：

- **曲线绘图器**：多通道曲线、滚轮缩放、拖动平移、悬停读数、重置视图，支持导出 CSV / SVG。
- **数值显示**：最新值、最小值、最大值、样本数与各通道即时数值。
- **频谱图**：采样率、窗函数（汉宁 / 海明等）、对数幅度、峰值标记，支持导出 CSV / SVG。
- **图像调试**：Gray8 / RGB565（小端/大端）/ RGB888 / BGR888 / PNG / JPEG 自动解码，多帧计数与统计，缩放 / 平移 / 双击重置，支持导出 BMP / PNG 及保存压缩原图。

### 日志

- 自绘日志内容区（参考 Winc）：固定行高、仅绘制可见行、自管滚动条与命中测试。
- 跨行字符级选择、双击选词、`Shift+点击` 扩展选区、右键菜单（复制 / 全选 / 清空）、`PageUp` / `PageDown` / `Home` / `End` 翻页。
- 搜索高亮、仅显示匹配、暂停采集、自动滚动、清空、复制选区。
- 导出文本 / HTML / CSV，按时间段导出，导入日志离线回放，自动保存与历史日志文件浏览。
- 一键上传：优先 POST 到设置中配置的 HTTP 接口（`multipart/form-data`，字段名 `file`）；未配置时生成局域网内嵌 HTTP 分享链接。

### 模板

- **配置模板**：保存 / 应用会话的连接参数、显示设置、自定义解析、Lua 脚本与快捷命令。
- **发送模板**：由多条“命令 / Lua 脚本”发送行组成，每行可设置启用、延时（毫秒）与重复次数；支持队列发送并在发送栏显示剩余与停止。
  - 文本变量：`{{date}}` `{{time}}` `{{datetime}}` `{{timestamp}}` `{{ms}}` `{{count}}`
  - Lua 全局变量：`count` `date` `time` `datetime` `timestamp` `ms`；可多次调用 `send(...)`，或 `return` 字符串 / 数字 / 字符串表。

### 界面

- 深色 / 浅色 / 跟随系统主题，7 种强调色预设与自定义取色。
- 自绘无边框标题栏，左侧会话栏，单行连接栏（高级参数收进 popover），协议设置并入视图标签行，单行日志工具栏与紧凑发送区。
- 中英文界面切换（部分日志、状态与错误消息仍为中文）。
- `Ctrl+K` 命令面板、可自定义快捷键、设置弹窗（外观 / 上传 / 数据 / 快捷键）、配置 JSON 导入导出、数据目录快捷打开。

## 快速开始

### 环境要求

- Windows 10 / 11（x64）或 macOS 11+
- Rust 1.89 或更高（`edition = "2024"`，cpui 最低要求）
- Windows：MSVC 构建工具（Visual Studio Build Tools）；不需要 CMake / C 编译器（`hidapi` 启用纯 Rust 的 `windows-native` 后端）
- macOS：Xcode Command Line Tools（用于编译 `hidapi` 与 Lua 的 C 代码）

### 构建与运行

```bash
# 调试运行
cargo run

# 构建发布版（启用体积优化）
cargo build --release

# 运行单元测试
cargo test
```

发布版产物位于 `target/release/handyport.exe`（macOS 为 `target/release/handyport`）。`Cargo.toml` 中的 release 配置启用了 `opt-level = "z"`、LTO、`codegen-units = 1`、`panic = "abort"` 与 `strip = true` 以减小体积。

推送 `v*` 标签后，GitHub Actions 会自动测试、构建并发布：Windows x64 便携 zip 与 macOS universal（arm64 + x64）`.app` zip，附带 SHA256 校验文件。

### 基本使用

1. 在连接栏选择 **COM 串口 / USB HID / 网络**，按需填写参数；不确定的高级参数在「高级」中调整。
2. 点击 **打开** 建立连接，日志区会显示接收数据与发送回显。
3. 在底部输入框输入内容并回车或点击 **发送**；通过「模板」与「快捷」命令快速发送常用内容。
4. 在协议下拉框选择 **自定义解析** 或 **Modbus RTU**，点击右侧「设置」配置拆帧、校验、字段规则等。
5. 在日志工具栏或发送栏的「工具」中使用解析、校验、自动应答、脚本、自动保存、上传等功能。

> **HID 提示**：输出报告默认在原数据前添加报告 ID（默认 `1`），并按描述符输出长度补零或截断；接收时默认剥离首字节报告 ID。若设备协议不同，可在「高级」中调整报告 ID、输出长度与裁剪选项。

## 快捷键

| 快捷键 | 功能 |
| --- | --- |
| `Ctrl+Q` | 打开 / 关闭连接 |
| `Ctrl+K` | 命令面板 |
| `Ctrl+T` | 收起 / 展开发送栏 |
| `Alt+Q` | 切换全屏 |
| `Alt+T` | 窗口置顶 |
| `Alt+W` | 自动滚动 |
| `Alt+E` | HEX ↔ 文本 |
| `Alt+D` | 时间戳 ↔ 时间 |
| `F2` | 格式化 JSON |
| `F3` | 合并为一行 |
| `Ctrl+A` / `Ctrl+C` | 全选日志 / 复制日志选区（固定，不可改） |

日志区聚焦（鼠标位于其上）时，`PageUp` / `PageDown` 翻页、`Home` 回到顶部、`End` 回到底部并恢复自动滚动。除固定项外，其余快捷键可在 **设置 → 快捷键** 中重新捕获绑定，保存在 `shortcuts.json`。

## 自定义解析说明

| 拆帧方式 | 说明 |
| --- | --- |
| 分隔符 | 按分隔符文本拆帧，支持 `\n` `\r` `\t` `\0` `\\` `\xNN` 转义；留空表示每次接收为一段 |
| 帧头帧尾 | 帧头与帧尾为 HEX 文本（如 `AA 55`），提取二者之间的负载 |
| 长度字段 | 按偏移读取 1/2/4 字节长度值（可选大小端与调整值），总帧长 = 长度值 + 调整值 |
| 固定长度 | 每帧固定字节数 |

校验字节位于整帧末尾（CRC16 / CRC32 为 2 / 4 字节，Sum8 为 1 字节）；字段正则只作用于帧负载部分。被选为「波形字段」的字段会送入曲线、数值与频谱视图，未指定时取第一个可解析为数字的字段。

### 会话脚本示例

在发送栏 **工具 → 脚本** 中编辑并启用：

```lua
-- 收到数据时调用：返回字符串替换接收内容，返回 nil 保持原样
function _after_receive(data)
    -- log("收到 " .. #data .. " 字节")
    return data
end

-- 发送前调用：返回字符串替换待发送内容，返回 nil 保持原样
function _before_send(data)
    return data
end
```

### 发送模板 Lua 示例

```lua
-- 可用全局变量：count date time datetime timestamp ms
send("AT+PING")
return "count=" .. count
```

## 数据目录与文件

所有持久化数据保存在用户数据目录：

- Windows：`%APPDATA%\handyport\`
- macOS：`~/Library/Application Support/handyport/`

| 文件 / 目录 | 内容 |
| --- | --- |
| `config.txt` | 外观、语言、时间戳格式、强调色、置顶、上传接口等全局设置 |
| `state.json` | 全部会话配置（连接参数、显示、解析、脚本、自动应答、可视化等） |
| `history.txt` | 全局发送历史（最多 200 条） |
| `commands.txt` | 快捷命令，格式 `分组<TAB>名称<TAB>内容`（兼容旧两列格式） |
| `config_templates.json` | 配置模板 |
| `send_templates.json` | 发送模板 |
| `shortcuts.json` | 自定义快捷键绑定 |
| `logs/` | 自动保存的历史日志文件 |

设置弹窗的 **数据** 页可导出 / 导入包含全局设置、全部会话与快捷命令的 JSON 配置备份，也可直接打开数据目录。

## 项目结构

```text
src/
├── main.rs             程序入口与窗口选项
├── app.rs              App 状态、布局、标题栏、侧栏、快捷键与各弹窗调度
├── session.rs          会话状态与配置状态机
├── session/            日志、收发、可视化数据与导入导出、发送与模板队列
├── session_types.rs    会话/协议/解析/可视化/模板等核心数据类型
├── transport.rs        COM / HID / 网络设备枚举、后台 worker 与 HID 报告处理
├── storage.rs          config.txt / state.json / 历史 / 命令 / 模板持久化
├── text_utils.rs       时间戳、HEX、校验、CSV/HTML 转义、模板变量展开等
├── modbus.rs           Modbus RTU 组帧、解析、CRC 与从站存储
├── script.rs           会话 Lua 钩子引擎
├── template_script.rs  发送模板 Lua 执行
├── waveform.rs         波形采样缓冲
├── spectrum.rs         频谱计算
├── upload.rs           HTTP multipart 文件上传
├── share.rs            局域网日志分享 HTTP 服务
├── shortcuts.rs        快捷键动作、绑定与持久化
├── notify.rs           Windows 提示音与任务栏闪烁
├── i18n.rs             中英文文案切换
└── ui/                 cpui 界面：连接栏、日志画布、发送区、可视化、
                        模板/设置/历史/Modbus/命令面板等弹窗
```

## 测试

`cargo test` 覆盖协议层与存储层的主要逻辑，包括 HEX 编解码、HID 报告封装与描述符解析、Modbus 组帧/解析/从站、自定义拆帧与校验、模板与脚本、网络 TCP/UDP 往返、配置持久化以及部分无头 UI 渲染测试。

## 已知限制与路线图

- 支持 Windows 10 / 11 与 macOS 11+；Linux 未提供预编译包。
- macOS 包为 ad-hoc 签名、未做 Apple 公证，首次打开可能需要在访达中右键 → 打开。
- macOS 下关键字提示仅播放提示音，不闪烁 Dock 图标。
- 日志为单行显示，超长行在右侧裁剪，不自动折行。
- 界面文案支持中英文，但部分日志、状态及错误消息仍为中文。
- 尚未实现：系统托盘、在线更新、插件系统；二进制协议模板暂缓。
- Windows 安装包制作与代码签名暂不在计划内（CI 提供便携包）。

## 致谢

界面与交互设计参考了 **纸飞机（ComAssistant）**、**SuperCom** 与 **Winc**；底层依赖以下开源项目：

- [cpui](https://github.com/DEEIX-AI/cpui) — 即时模式 GUI 框架
- [serialport](https://crates.io/crates/serialport) / [hidapi](https://crates.io/crates/hidapi) — 串口与 HID 访问
- [mlua](https://crates.io/crates/mlua) — Lua 脚本支持
- [encoding_rs](https://crates.io/crates/encoding_rs)、[chrono](https://crates.io/crates/chrono)、[regex](https://crates.io/crates/regex)、[serde](https://crates.io/crates/serde)、[ureq](https://crates.io/crates/ureq)、[image](https://crates.io/crates/image)

## 许可证

本项目基于 [MIT License](LICENSE) 开源。
