param(
    [ValidateSet('setup','start','register','check')]
    [string]$Action = 'start',
    [ValidateSet('codex','claude','opencode','deepseek-harness')]
    [string]$Client,
    [string]$Config
)
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    $python = Join-Path $PSScriptRoot '.venv\Scripts\python.exe'
    $binary = Join-Path $PSScriptRoot 'target\release\ticket-mcp.exe'
    function Invoke-Checked {
        param([string]$Program, [string[]]$Arguments)
        & $Program @Arguments
        if ($LASTEXITCODE -ne 0) { throw "$Program failed ($LASTEXITCODE)" }
    }
    if ($Action -eq 'register' -and -not $Client) { throw 'Specify -Client' }
    if ($Client -and $Action -ne 'register') { throw 'Use register with -Client' }
    if ($Config -and $Client -ne 'deepseek-harness') { throw 'Unexpected -Config' }
    if ($Action -in 'setup','start') {
        Invoke-Checked 'cargo.exe' @('build','--release','--locked','--target-dir','target')
    }
    if ($Action -eq 'setup' -or ($Action -ne 'start' -and -not (Test-Path -LiteralPath $python))) {
        if (-not (Test-Path -LiteralPath $python)) {
            if (Test-Path '.venv') { throw 'Use a clean checkout without a foreign virtual environment.' }
            if (Get-Command py.exe -ErrorAction SilentlyContinue) {
                Invoke-Checked 'py.exe' @('-3.12','-m','venv','.venv')
            } else {
                Invoke-Checked 'python.exe' @('-m','venv','.venv')
            }
        }
        Invoke-Checked $python @('-m','pip','install','-r','requirements.txt')
    }
    switch ($Action) {
        'start' {
            $connection = Join-Path $env:LOCALAPPDATA 'ticket-mcp\connection.json'
            if (-not (Test-Path -LiteralPath $connection)) {
                Invoke-Checked $binary @('init')
            }
            Invoke-Checked $binary @('serve')
        }
        'check' { Invoke-Checked $python @('-X','utf8','-B','scripts/check.py') }
        'register' {
            $params = @('-X','utf8','-B','register.py',$Client)
            if ($Config) { $params += @('--config',$Config) }
            Invoke-Checked $python $params
        }
    }
} finally {
    Pop-Location
}
