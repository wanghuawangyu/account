# release.ps1 - release 编译并把产物部署到 C:\develop\family-account（进程由 oxmgr 托管）
#
# 用法（任意目录执行均可）:
#   powershell -ExecutionPolicy Bypass -File F:\project\account\.build\release.ps1
#
# 流程:
#   1) release 编译（CARGO_TARGET_DIR 缺省 D:\cargo_target；编译前把 mingw64 放进 PATH，
#      否则 libsqlite3-sys 编 sqlite3.c 时 cc1.exe 会以 STATUS_ENTRYPOINT_NOT_FOUND 崩溃）
#   2) oxmgr stop account 停掉托管实例，等 7575 端口释放（先停进程再动文件）
#   3) 替换部署目录里的 family-account.exe：旧 exe 先改名成 .bak，再拷入新产物，
#      并用 SHA256 校验两端一致
#   4) oxmgr restart account 拉起新版本（不自行 Start-Process，避免与托管实例抢 7575 端口）
#   5) 轮询 http://127.0.0.1:7575/api/health，确认新进程就绪
#
# 注意:
#   - 库在部署目录的 data\family_account.db（路径相对 CWD），本脚本只换 exe，不动 data\
#   - 静态资源由 rust-embed 内嵌在 exe 里，没有单独的 ui 目录需要同步
#   - 编译失败时不停进程、不换文件，线上继续跑旧版
#   - 部署或健康检查失败会自动回滚 .bak 并重启旧版；排查看 oxmgr logs account --lines 100

$ErrorActionPreference = 'Stop'

$Root    = Split-Path -Parent $PSScriptRoot   # 项目根（.build 的上一级）
$Deploy  = 'C:\develop\family-account'
$ExeName = 'family-account.exe'
$Service = 'account'                          # oxmgr 里的托管进程名
$Port    = 7575
$Health  = "http://127.0.0.1:$Port/api/health"

# ---- 编译前置：mingw 的 cc1.exe 必须在 PATH 里，CARGO_TARGET_DIR 默认 D:\cargo_target ----
$mingw = 'C:\develop\MSYS64\mingw64\bin'
if ((Test-Path -LiteralPath $mingw) -and ($env:PATH -notlike "*$mingw*")) {
    $env:PATH = "$mingw;$env:PATH"
}
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = 'D:\cargo_target' }

# ---- 1) release 编译 ----
Push-Location $Root
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release 失败（exit=$LASTEXITCODE）" }
}
finally {
    Pop-Location
}
$SrcExe = Join-Path $env:CARGO_TARGET_DIR "release\$ExeName"
if (-not (Test-Path -LiteralPath $SrcExe)) { throw "未找到编译产物：$SrcExe" }
$srcInfo = Get-Item -LiteralPath $SrcExe
Write-Host ("编译完成：{0}（{1:yyyy-MM-dd HH:mm:ss}，{2:N0} 字节）" -f $SrcExe, $srcInfo.LastWriteTime, $srcInfo.Length)

# oxmgr 命令行：PATH 里没有时按安装位置兜底
$Oxmgr = (Get-Command oxmgr -ErrorAction SilentlyContinue).Source
if (-not $Oxmgr) { $Oxmgr = 'C:\develop\jcode\oxmgr.exe' }
if (-not (Test-Path -LiteralPath $Oxmgr)) { throw "找不到 oxmgr（PATH 与 C:\develop\jcode\oxmgr.exe 都没有）" }

# ---- 2) 停 oxmgr 服务 ----
& $Oxmgr stop $Service
if ($LASTEXITCODE -ne 0) { throw "oxmgr stop $Service 失败（exit=$LASTEXITCODE）" }
# 等 7575 端口释放，避免旧进程未退净时占用 exe 文件
for ($i = 0; $i -lt 20; $i++) {
    $owner = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue |
             Select-Object -First 1 -ExpandProperty OwningProcess
    if (-not $owner -or -not (Get-Process -Id $owner -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Milliseconds 250
}

# ---- 3) 换 exe ----
New-Item -ItemType Directory -Force -Path $Deploy | Out-Null
$DstExe = Join-Path $Deploy $ExeName
$BakExe = "$DstExe.bak"

function Restore-OldExe {
    # 回滚：停托管进程 -> 旧版改名回来 -> 重新拉起；没有备份可回就不要多动作
    if (-not (Test-Path -LiteralPath $BakExe)) { return }
    & $Oxmgr stop $Service | Out-Null
    for ($i = 0; $i -lt 20; $i++) {
        $owner = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue |
                 Select-Object -First 1 -ExpandProperty OwningProcess
        if (-not $owner -or -not (Get-Process -Id $owner -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Milliseconds 250
    }
    if (Test-Path -LiteralPath $DstExe) { Remove-Item -Force -LiteralPath $DstExe }
    Move-Item -Force -LiteralPath $BakExe -Destination $DstExe
    & $Oxmgr restart $Service | Out-Null
    Write-Host "已回滚到旧版本：$DstExe" -ForegroundColor Yellow
}

$srcHash = (Get-FileHash -LiteralPath $SrcExe -Algorithm SHA256).Hash
if (Test-Path -LiteralPath $DstExe) {
    $dstHashBefore = (Get-FileHash -LiteralPath $DstExe -Algorithm SHA256).Hash
    if ($dstHashBefore -eq $srcHash) {
        Write-Host "待发布产物与当前部署 exe 哈希相同（同一构建重发），跳过 .bak 轮换，保留上一业务版本回滚源"
    }
    else {
        if (Test-Path -LiteralPath $BakExe) { Remove-Item -Force -LiteralPath $BakExe }
        try {
            Move-Item -LiteralPath $DstExe -Destination $BakExe -Force
        }
        catch {
            throw "旧 exe 改名备份失败（可能被杀软占用）：$($_.Exception.Message)"
        }
    }
}
try {
    Copy-Item -Force -LiteralPath $SrcExe -Destination $DstExe
}
catch {
    Restore-OldExe
    throw "部署 exe 失败，已回滚：$($_.Exception.Message)"
}
$dstHash = (Get-FileHash -LiteralPath $DstExe -Algorithm SHA256).Hash
if ($srcHash -ne $dstHash) {
    Restore-OldExe
    throw "部署校验失败：部署目录 exe 与编译产物 SHA256 不一致"
}

# ---- 4) 由 oxmgr 拉起新版本 ----
& $Oxmgr restart $Service
if ($LASTEXITCODE -ne 0) {
    Restore-OldExe
    throw "oxmgr restart $Service 失败（exit=$LASTEXITCODE），已回滚"
}

# ---- 5) 健康检查 ----
$deadline = (Get-Date).AddSeconds(20)
$ready = $false
while ((Get-Date) -lt $deadline) {
    try {
        $h = Invoke-RestMethod $Health -TimeoutSec 2
        if ($h.status -eq 'ok') { $ready = $true; break }
    }
    catch {
        Start-Sleep -Milliseconds 500
    }
}
if (-not $ready) {
    Restore-OldExe
    Write-Host "新版本 20 秒内未通过健康检查，已回滚；日志：oxmgr logs account --lines 100" -ForegroundColor Red
    exit 1
}

$proc = Get-CimInstance Win32_Process -Filter "name='$ExeName'" |
        Where-Object { $_.ExecutablePath -ieq $DstExe } | Select-Object -First 1
$procText = if ($proc) { $proc.ProcessId } else { '未知' }
Write-Host ("部署完成：http://127.0.0.1:{0}  PID={1}  产物时间={2:yyyy-MM-dd HH:mm:ss}" -f $Port, $procText, $srcInfo.LastWriteTime)
exit 0