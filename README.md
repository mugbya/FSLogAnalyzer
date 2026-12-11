# FSLogAnalyzer — FS 日志分析工具

基于 FreeSWITCH 日志的坐席/队列呼叫分析桌面工具（Tauri 2 + React）。

## 功能

- **呼叫模式识别**：自动区分呼叫中心模式（进队列、多坐席振铃抢接）与点对点直拨（`bridge user/…`）
- **振铃/接听分析**：每通电话的振铃坐席序列、谁接听、谁未抢到（如"被其他坐席抢先"）、是否被放弃/退出队列、挂机原因
- **主叫设备信息**：主叫设备编号 + 解码后的设备名称/类型/线路/站点（来自 `X-ExtraParam` base64 JSON）
- **查询**：按主叫设备编号、被叫、队列、呼叫模式、时间范围筛选，可导出 CSV
- **动态变化**：队列成员随时间的时间段变化（`+X -Y` 标注）、坐席状态时间线（Available / On Break / Logged Out）

## 使用

### 桌面应用（开发模式）

```bash
cd ui && npm install        # 首次
npm run tauri dev           # 在 ui/ 目录下运行
```

### 桌面应用（打包）

```bash
cd ui && npm run tauri build
# 产物: src-tauri/target/release/bundle/
```

### 无界面验证模式

```bash
cd src-tauri
cargo run --release --bin cli -- --analyze /path/to/freeswitch.log
```

## 结构

```
ui/                 # React 前端（Vite + TypeScript + Tailwind + shadcn/ui）
  src/pages/        # 总览 / 通话记录 / 队列动态 / 坐席动态
  src/lib/          # TS 类型（对应 Rust model.rs）、Tauri invoke 封装
src-tauri/
  src/parser/       # 日志行 → 结构化事件（流式解析，后台线程 + 进度）
  src/analysis/     # 事件 → 通话重建、队列成员/坐席状态时间线
  src/model.rs      # 领域模型（serde 序列化给前端）
  src/store.rs      # 查询过滤、CSV 导出
  src/commands.rs   # Tauri 命令层
  src/bin/cli.rs    # headless 验证模式
```

## 测试

```bash
cd src-tauri && cargo test   # 解析器/分析核心单元测试
```
