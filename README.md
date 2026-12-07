# FrpUI

基于 **Tauri 2 + Vue 3 + TDesign** 的 frp 可视化客户端。

远程仓库：<https://github.com/ifeng369/frpui>

## 结构

- `web/` — Vue 3 + Vite + TDesign 前端
- `src-tauri/` — Rust / Tauri 后端（配置、frpc 进程、版本下载与日志）
- `dist/FrpUI.exe` — 构建产物（使用系统 WebView2 运行时）
- `build.ps1` — 一键构建脚本

## 构建

需要：

- Node.js 20+
- Rust stable（MSVC 工具链）
- WebView2 Runtime（Windows 10/11 通常已自带）

```powershell
.\build.ps1
```

构建完成后可执行文件位于 `dist/FrpUI.exe`。

## 发布与自动更新

推送 `v*` 标签（例如 `v1.0.0`）后，GitHub Actions 会自动把标签版本写入 `tauri.conf.json` 和 `Cargo.toml`，然后：

1. 构建 Windows 单文件 `FrpUI.exe`；
2. 生成 `latest.json`（版本、更新说明、下载地址、SHA-256）；
3. 创建 GitHub Release 并上传 `FrpUI.exe`、`latest.json`、`SHA256SUMS.txt`。

```bash
git tag v1.0.1
git push origin v1.0.1
```

标签必须是 `v主版本.次版本.修订号` 格式；工作流只在标签推送时触发编译和发布。

客户端启动时会自动检查更新，也可在「关于应用」中手动点击「检查更新」。frpc 版本列表与下载、FrpUI 客户端更新都使用 `downloadProxy` 配置的加速前缀；留空时默认使用 `https://gh.ifeng369.top/`，失败后回退 GitHub 直连。

## 飞牛 NAS / FnDepot

飞牛 NAS 版本使用 `src-server` 无头服务和 `nas/fpk` 原生 FPK，管理页面只通过飞牛统一网关访问，不开放普通端口入口。

FnDepot 源配置在仓库根目录 `fnpack.json`。添加源时可直接使用 JSON 直链：

```text
https://raw.githubusercontent.com/ifeng369/frpui/main/fnpack.json
```

只有在对应 GitHub Release 已上传 `FrpUI-nas-<version>-amd64.fpk` 后，源中的应用才能安装。推送 `v*` 标签时 `NAS FPK` 工作流会构建 FPK 并附加到同版本 Release。

发布完成后，`release.yml` 会自动把当前版本、FPK 下载地址、大小和 SHA-256 写入仓库根目录的 `fnpack.json` 并提交回 `main`，无需手动改版本。

## 数据目录

配置、frpc 版本、日志与下载缓存统一保存在：

```text
%LOCALAPPDATA%\FrpUI
```

其中 `frpc\<version>\frpc.exe` 为已安装的 frpc 核心，`logs\frpc.log` 为运行日志。
