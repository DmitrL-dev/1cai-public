# Run only after the positive installed kit and editor checks in the same Windows job.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Work)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$accepted = Get-Content -Raw "$Work/evidence/acceptance.json" | ConvertFrom-Json
if (!$accepted.accepted -or $accepted.source_commit -ne $env:GITHUB_SHA) { throw 'Wrong input build' }
$launch = Get-Content -Raw "$Work/launch.json" | ConvertFrom-Json
$python = "$Work/python/python.exe"
$scanner = (Get-Content -Raw "$Work/profile/scenario.json" | ConvertFrom-Json).scanner
if ((Get-FileHash -LiteralPath $scanner).Hash -ne $accepted.artifact_bindings.scanner_sha256) { throw 'Scanner changed' }
$java = @(Get-ChildItem "$Work/java" -Directory)
$wasm = "$Work/verified-module/workbench.wasm"
if ($java.Count -ne 1 -or (Get-FileHash $wasm).Hash -ne $accepted.artifact_bindings.workbench_wasm_sha256) { throw 'Unexpected runtime' }

# Published Eclipse updater manifest for this exact version. Extract the NSIS
# payload without executing an installer, updating the registry or installing globally.
$installer = "$Work/downloads/theia.exe"
$url = 'https://download.eclipse.org/theia/ide/1.78.100/windows/TheiaIDESetup-1.78.100.exe'
curl.exe -fsSL --proto '=https' --proto-redir '=https' --retry 2 --max-time 180 $url -o $installer
$sha = [Convert]::ToBase64String([Convert]::FromHexString((Get-FileHash $installer -Algorithm SHA512).Hash))
if ((Get-Item $installer).Length -ne 352040032 -or $sha -cne 'DbSbD0Wco3nNQ/4q1/PPENS5GypwPypY02mMkXOfXHR5uw0/cHwM03bvGSGkNVZVcqTtwskAo3Vbe8wsaqqEgQ==') {
    throw 'Eclipse distribution differs from 1.78.100'
}
7z x -y "-o$Work/nsis" $installer '-ir!app-64.7z' | Out-Null
$payloads = @(Get-ChildItem "$Work/nsis" -Recurse -Filter app-64.7z -File)
if ($payloads.Count -ne 1) { throw 'Expected one x64 payload' }
7z x -y "-o$Work/theia/application" $payloads[0].FullName | Out-Null
$apps = @(Get-ChildItem "$Work/theia/application" -File -Filter '*Theia*.exe')
if ($apps.Count -ne 1) { throw 'Expected one Theia IDE' }
foreach ($trial in @('codium','theia','theia-delayed','codium-durable','theia-durable')) {
    $delayed = $trial -eq 'theia-delayed'
    $durable = $trial.EndsWith('-durable')
    $shell = $trial.Split('-')[0]
    $base = "$Work/$trial"
    $project = "$base/profile"
    New-Item -ItemType Directory -Path $project,"$base/evidence","$base/config" | Out-Null
    $options = @()
    if ($durable) { $options += '--durable-navigation' }
    else { $options += '--with-attachment' }
    & $python -I -B "$PSScriptRoot/fixture.py" --root $project --scanner $scanner --wasm $wasm --java-home $java[0].FullName --jar "$Work/downloads/bsl.jar" @options | Out-Null
    $settings = Get-Content -Raw "$Work/editor-user/User/settings.json" | ConvertFrom-Json
    $settings | ConvertTo-Json | Set-Content "$base/config/settings.json" -Encoding utf8NoBOM
    $exe = $apps[0].FullName
    if ($shell -eq 'codium') {
        $exe = "$base/editor/VSCodium.exe"
        Copy-Item -LiteralPath "$Work/editor" -Destination "$base/editor" -Recurse
        New-Item -ItemType Directory -Path "$base/trial-user/User" | Out-Null
        $settings | ConvertTo-Json | Set-Content "$base/trial-user/User/settings.json" -Encoding utf8NoBOM
    } else {
        if ($delayed -or $durable) {
            # A different workspace, Core, user-data and plugin store. Keep the
            # immediate restart result even if the delayed restart succeeds.
            Copy-Item -LiteralPath "$Work/theia/application" -Destination "$base/application" -Recurse
            $exe = Join-Path "$base/application" $apps[0].Name
            if ((Get-FileHash $exe).Hash -ne (Get-FileHash $apps[0].FullName).Hash) { throw 'Different Theia executable' }
        }
        New-Item -ItemType Directory -Path "$base/plugins/probe" | Out-Null
        Copy-Item -LiteralPath $launch.extension_path -Destination "$base/plugins/companion" -Recurse
        foreach ($file in @('package.json','activation.cjs','host.cjs','compare.cjs','phase.cjs','publication.cjs')) {
            Copy-Item -LiteralPath "$PSScriptRoot/$file" -Destination "$base/plugins/probe"
        }
    }
    $spec = @{editor=$exe; editor_exe_sha256=(Get-FileHash $exe).Hash.ToLowerInvariant(); shell=$shell;
              extensions="$Work/extensions"; harness=$PSScriptRoot; version=$launch.companion_version; delayed=$delayed; durable=$durable}
    $spec | ConvertTo-Json | Set-Content "$project/trial.json" -Encoding utf8NoBOM
    $spec | ConvertTo-Json | Set-Content "$base/launch.json" -Encoding utf8NoBOM
    foreach ($phase in @('start','resume')) {
        Write-Host "Comparing $trial $phase"
        & $python -I -B "$PSScriptRoot/supervisor.py" --launch "$base/launch.json" --mode $phase
        $receipt = Get-Content -Raw "$project/result-$phase.json" | ConvertFrom-Json
        $owner = Get-Content -Raw "$base/evidence/supervisor-$phase.json" | ConvertFrom-Json
        if (!$owner.cleanup_complete -or !$owner.accepted -or !$owner.peak_job_bytes) { throw 'Incomplete job ownership' }
        $receipt | Add-Member peak_job_bytes $owner.peak_job_bytes
        $receipt | Add-Member normal_exit ($owner.exit_code -eq 0)
        $receipt | ConvertTo-Json -Depth 5 -Compress | Write-Host
        if ($durable -and (!$receipt.passed -or $receipt.navigation_storage -ne 'durable-v1' -or
            ($phase -eq 'resume' -and (!$receipt.draft_verified -or !$receipt.selection_restored)))) {
            throw "Immediate durable navigation trial failed in $shell during $phase"
        }
        if (!$receipt.passed) {
            if ($shell -eq 'codium') { throw 'Reference scenario failed' }
            Write-Host 'Theia did not complete this scenario. This is a negative comparison, not acceptance.'
            if ($phase -ne 'start' -or !(Test-Path -LiteralPath "$project/expected.json")) { break }
        }
    }
    if ($durable) {
        $peer = if ($shell -eq 'codium') { "$base/trial-peer/User" } else { "$base/peer-config" }
        New-Item -ItemType Directory -Path $peer | Out-Null
        $settings | ConvertTo-Json | Set-Content "$peer/settings.json" -Encoding utf8NoBOM
    }
}

# The observer stays in the CI supervisor, outside every editor and kit.
if ($env:RENTGEN_LONG_RELOAD -eq '1') {
    $target = Join-Path $env:RUNNER_TEMP 'rentgen-job-memory'
    $manifest = Join-Path $PSScriptRoot 'job_memory/Cargo.toml'
    cargo +1.92.0 test --locked --manifest-path $manifest --target-dir $target
    cargo +1.92.0 build --locked --release --manifest-path $manifest --target-dir $target
    $env:RENTGEN_JOB_MEMORY = Join-Path $target 'release/rentgen_job_memory.dll'
    $env:RENTGEN_JOB_MEMORY_SHA256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $env:RENTGEN_JOB_MEMORY).Hash.ToLowerInvariant()
}

# Finish both original restart experiments before starting two windows.
foreach ($shell in @('codium','theia')) {
    Write-Host "Testing two $shell windows and a fresh process"
    cargo +1.92.0 run --locked --manifest-path rust/workbench-runtime/Cargo.toml --example window_trial -- $Work $shell "$PSScriptRoot/supervisor.py" $env:GITHUB_SHA
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
