#requires -Version 7.0
$ErrorActionPreference = 'Stop'

Push-Location $PSScriptRoot
try {
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    if ($env:Path -notlike "*$cargoBin*") {
        $env:Path += ";$cargoBin"
    }

    Write-Host '==> 安装前端依赖' -ForegroundColor Cyan
    Push-Location web
    try {
        if (-not (Test-Path node_modules)) {
            npm install --no-audit --no-fund
        }
    }
    finally {
        Pop-Location
    }

    Write-Host '==> 构建 Tauri 应用 (Release)' -ForegroundColor Cyan
    Get-Process frpui -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    $tauri = Join-Path $PSScriptRoot 'web\node_modules\.bin\tauri.cmd'
    if (-not (Test-Path $tauri)) { throw '未找到 Tauri CLI，请先在 web 目录执行 npm install' }
    & $tauri build
    if ($LASTEXITCODE -ne 0) { throw "Tauri 构建失败，退出码 $LASTEXITCODE" }

    $built = Join-Path $PSScriptRoot 'src-tauri\target\release\frpui.exe'
    if (-not (Test-Path $built)) { throw "构建失败：未生成 $built" }

    $outDir = Join-Path $PSScriptRoot 'dist'
    if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
    New-Item -ItemType Directory -Path $outDir | Out-Null
    $exe = Join-Path $outDir 'FrpUI.exe'
    Copy-Item $built $exe

    $size = [math]::Round((Get-Item $exe).Length / 1MB, 1)
    Write-Host ''
    Write-Host "构建完成: $exe ($size MB)" -ForegroundColor Green
    Write-Host '使用系统 WebView2 运行时，无需安装 .NET。' -ForegroundColor DarkGray
}
finally {
    Pop-Location
}
