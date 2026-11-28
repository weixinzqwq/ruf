<#
.SYNOPSIS
    直接构建可双击运行的持久化完整版 AolaRuffle.exe（无需 .cmd 启动脚本，自动加载官方登录页，本地持久化账号、Cookie、游戏内 SharedObject 设置与资源缓存）。

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\src\tools\build-release.ps1 -PatchSource
#>
param(
    [string]$OutputDirectory = '',
    [switch]$PatchSource,
    [int]$DiskCacheBudgetMb = 4096
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$buildScript = Join-Path $repoRoot 'src\tools\build.ps1'
$aolaHostRs = Join-Path $repoRoot 'src\optimization\engine\desktop\src\aola_host.rs'
$mainRs = Join-Path $repoRoot 'src\optimization\engine\desktop\src\main.rs'

if (-not (Test-Path $buildScript)) {
    throw "未找到构建脚本：$buildScript"
}

if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = Join-Path $repoRoot 'dist\AolaRuffle'
}
$OutputDirectory = [System.IO.Path]::GetFullPath($OutputDirectory)
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

# 1. 修补 aola_host.rs：关闭登录 WebView2 默认无痕模式，持久化登录账号与 Cookie
if (Test-Path $aolaHostRs) {
    $hostContent = [System.IO.File]::ReadAllText($aolaHostRs, $utf8NoBom)
    if ($hostContent.Contains('.with_incognito(true)')) {
        if ($PatchSource) {
            Write-Host '[1/4] 正在修补 aola_host.rs：默认持久化登录会话...' -ForegroundColor Cyan
            $updated = $hostContent.Replace(
                '.with_incognito(true)',
                '.with_incognito(std::env::var("AOLA_WEBVIEW_INCOGNITO").as_deref() == Ok("1"))'
            )
            [System.IO.File]::WriteAllText($aolaHostRs, $updated, $utf8NoBom)
        } else {
            Write-Warning 'aola_host.rs 仍为 .with_incognito(true)，请加 -PatchSource 运行。'
        }
    }
}

# 2. 修补 main.rs（幂等）：
#    a) 让 AolaRuffle.exe 自动开启 opt.aola_host = true（自动加载奥拉星登录页）
#    b) 将 StorageBackend::Memory 改为 StorageBackend::Disk（持久化游戏内 SharedObject 设置）
#    c) 注入 AolaRuffle.exe 默认扩展环境变量
if (Test-Path $mainRs) {
    $mainContent = [System.IO.File]::ReadAllText($mainRs, $utf8NoBom)
    $changed = $false

    # 2a. 自动识别 AolaRuffle.exe 开启 aola_host
    $oldExeCheck = 'name.eq_ignore_ascii_case("aola-native-test.exe")'
    $newExeCheck = '(name.eq_ignore_ascii_case("aola-native-test.exe") || name.eq_ignore_ascii_case("AolaRuffle.exe"))'
    if ($mainContent.Contains($oldExeCheck) -and -not $mainContent.Contains('name.eq_ignore_ascii_case("AolaRuffle.exe")')) {
        if ($PatchSource) {
            Write-Host '[2/4] 正在修补 main.rs：为 AolaRuffle.exe 开启自动登录宿主 (opt.aola_host = true)...' -ForegroundColor Cyan
            $mainContent = $mainContent.Replace($oldExeCheck, $newExeCheck)
            $changed = $true
        } else {
            Write-Warning 'main.rs 尚未把 AolaRuffle.exe 加入 opt.aola_host 自动开启列表，请加 -PatchSource 运行。'
        }
    }

    # 2b. 将游戏内 SharedObject 从 Memory 改为 Disk 持久化
    $oldStorage = 'opt.storage=Some(crate::preferences::storage::StorageBackend::Memory);'
    $newStorage = 'opt.storage=Some(crate::preferences::storage::StorageBackend::Disk);'
    if ($mainContent.Contains($oldStorage)) {
        if ($PatchSource) {
            Write-Host '[2/4] 正在修补 main.rs：将 SharedObject 存储从 Memory 改为 Disk（持久化游戏内设置）...' -ForegroundColor Cyan
            $mainContent = $mainContent.Replace($oldStorage, $newStorage)
            $changed = $true
        } else {
            Write-Warning 'main.rs 当前使用 StorageBackend::Memory，关闭后会丢失游戏内设置，请加 -PatchSource 运行。'
        }
    }

    # 2c. 注入独立 EXE 默认环境变量
    $marker = 'apply_aola_standalone_defaults'
    if (-not $mainContent.Contains($marker)) {
        if ($PatchSource) {
            Write-Host '[2/4] 正在修补 main.rs：注入 AolaRuffle.exe 默认环境变量...' -ForegroundColor Cyan
            $helper = @"
fn $marker() {
    let is_standalone = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .is_some_and(|n| n.eq_ignore_ascii_case("AolaRuffle.exe"));
    if !is_standalone {
        return;
    }
    let set_default = |k: &str, v: &str| {
        if std::env::var_os(k).is_none() {
            unsafe { std::env::set_var(k, v); }
        }
    };
    set_default("AOQI_STAGE3_MODE", "sleep");
    set_default("AOLA_SWF_LIFECYCLE_MODE", "official");
    set_default("AOLA_SUBTREE_SCRIPT_SLEEP", "0");
    set_default("AOLA_GOTO_LEAF_FAST_PATH", "1");
    set_default("AOLA_DETAIL_PROFILE", "summary");
    set_default("AOLA_GOTO_PROFILE", "0");
    set_default("AOLA_ORPHAN_CENSUS", "0");
    set_default("AOLA_SWF_OPERATIONS", "1");
    set_default("AOLA_DISK_CACHE_BUDGET_MB", "$DiskCacheBudgetMb");
    set_default("AOLA_WEBVIEW_INCOGNITO", "0");
    set_default("AOLA_BACKGROUND_ZWS", "1");
    set_default("AOLA_BACKGROUND_CWS", "1");
    set_default("AOLA_DIRECT_BITMAP_GROUPS", "1");
    set_default("AOLA_HIDE_TRANSFORM_PORTRAIT", "1");
    set_default("AOLA_SKIP_BATTLE_BACKDROP", "0");
    set_default("AOLA_OPTIMIZE_BACKPACK", "1");
    set_default("AOLA_LONG_RUN_MAINTENANCE", "1");
    set_default("AOLA_BATTLE_CLEANUP", "1");
    set_default("AOLA_CLOSE_PHASES", "1");
    set_default("AOLA_GOTO_ORPHAN_IDLE", "1");
    set_default("AOLA_BATTLE_TEXTURE_POOL", "1");
    set_default("AOLA_PET_SWITCH_TIMING", "1");
    set_default("AOLA_BATTLE_GLOW_REUSE", "1");
    set_default("AOLA_WX_TOOLS", "1");
}

"@
            $anchor = 'fn main()'
            if (-not $mainContent.Contains($anchor)) {
                throw "未在 main.rs 中找到 fn main() 锚点"
            }
            $mainContent = $mainContent.Replace($anchor, $helper + $anchor)
            $mainContent = $mainContent.Replace("fn main() -> Result<(), Error> {", "fn main() -> Result<(), Error> {`n    $marker();")
            $changed = $true
        }
    }

    if ($changed) {
        [System.IO.File]::WriteAllText($mainRs, $mainContent, $utf8NoBom)
    }
}

# 3. 执行构建并输出至暂存目录
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$stagingDir = Join-Path $repoRoot "build\release-staging-$stamp"
Write-Host "[3/4] 正在编译 EXE 与全套补丁..." -ForegroundColor Cyan

& $buildScript -Component optimization -Action wx-build -WxTools -OutputDirectory $stagingDir
if ($LASTEXITCODE -ne 0) {
    throw "wx-build 构建失败，退出码：$LASTEXITCODE"
}

# 4. 同步产物并生成 AolaRuffle.exe（保留已有 aola-data，不保留 .cmd）
Write-Host "[4/4] 正在生成独立完整版 AolaRuffle.exe 到：$OutputDirectory" -ForegroundColor Cyan
New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null

Get-ChildItem -Path $stagingDir -Force | ForEach-Object {
    if ($_.Name -ieq 'aola-data' -or $_.Extension -ieq '.cmd') {
        return
    }
    $dest = Join-Path $OutputDirectory $_.Name
    if ($_.PSIsContainer) {
        if (Test-Path $dest) { Remove-Item -Path $dest -Recurse -Force }
        Copy-Item -Path $_.FullName -Destination $dest -Recurse -Force
    } elseif ($_.Extension -ieq '.exe') {
        Copy-Item -Path $_.FullName -Destination (Join-Path $OutputDirectory 'AolaRuffle.exe') -Force
    } else {
        Copy-Item -Path $_.FullName -Destination $dest -Force
    }
}

Remove-Item -Path $stagingDir -Recurse -Force -ErrorAction SilentlyContinue

Write-Host ''
Write-Host "独立完整版构建完成，直接双击运行：$(Join-Path $OutputDirectory 'AolaRuffle.exe')" -ForegroundColor Green
Write-Host "账号、游戏内设置与缓存自动持久化到：$(Join-Path $OutputDirectory 'aola-data')" -ForegroundColor Green
