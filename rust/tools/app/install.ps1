# 以管理员身份运行：把编译好的程序装到 Program Files，更新时重复运行即可。
# 用法：powershell -ExecutionPolicy Bypass -File install.ps1 -Source <asus-laptop-control.exe>
param([Parameter(Mandatory)][string]$Source)
$ErrorActionPreference = 'Stop'
$folder = Join-Path $env:ProgramFiles 'ASUS Laptop Control'
$target = Join-Path $folder 'asus-laptop-control.exe'
$previous = Join-Path $folder 'previous.exe'
$login = 'ASUS Laptop Control'

New-Item -ItemType Directory -Force $folder | Out-Null
# 先复制到旁边，核对无误才停下正在运行的程序。
$new = Join-Path $folder 'new.exe'
Copy-Item $Source $new -Force
if ((Get-FileHash $new).Hash -ne (Get-FileHash $Source).Hash) { throw 'The copied file differs from the source.' }

Get-Process asus-laptop-control -ErrorAction SilentlyContinue | ForEach-Object {
    Stop-Process -Id $_.Id -Force
    $_.WaitForExit(10000) | Out-Null
}
if (Test-Path $target) { Move-Item $target $previous -Force }
Move-Item $new $target -Force

$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'ASUS Laptop Control.lnk'))
$link.TargetPath = $target
$link.WorkingDirectory = $folder
$link.Save()

# 开机任务由应用创建；已有时只改程序位置，其余设置不变。
foreach ($name in $login, 'ASUS Laptop Control Boot') {
    $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    if ($task) {
        $task.Actions[0].Execute = $target
        $task | Set-ScheduledTask | Out-Null
    }
}
if (Get-ScheduledTask -TaskName $login -ErrorAction SilentlyContinue) { Start-ScheduledTask -TaskName $login }
"Installed $((Get-Item $target).VersionInfo.ProductVersion) $((Get-FileHash $target).Hash)"
