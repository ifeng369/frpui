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

客户端启动时会自动检查更新，也可在「关于应用」中手动点击「检查更新」。frpc 版本列表与下载、FrpUI 客户端更新都使用「下载加速」配置：可选择「前缀加速」或「代理加速」；前缀留空时使用 GitHub 直连。

## 飞牛 NAS

飞牛 NAS 版本使用 `src-server` 无头服务和 `nas/fpk` 原生 FPK，管理页面只通过飞牛统一网关访问，不开放普通端口入口。推送 `v*` 标签时 `release.yml` 会同时构建 FPK 并附加到同版本 GitHub Release。

NAS 页面内支持检测新版本并下载安装 FPK；安装由 `appcenter-cli install-fpk` 执行，需要飞牛管理员权限，FPK 服务以 root 运行。

## 数据目录

配置、frpc 版本、日志与下载缓存统一保存在：

```text
%LOCALAPPDATA%\FrpUI
```

其中 `frpc\<version>\frpc.exe` 为已安装的 frpc 核心，`logs\frpc.log` 为运行日志。
