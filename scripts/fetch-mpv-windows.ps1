#Requires -Version 7.0
param(
    [string]$LockFile = (Join-Path $PSScriptRoot '..\mpv.lock.json'),
    [string]$OutputDir = '',
    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Assert-Sha256 {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Expected,
        [Parameter(Mandatory)][string]$Label
    )
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
    $want = $Expected.ToLowerInvariant()
    if ($actual -ne $want) {
        throw "SHA-256 mismatch for ${Label}: expected $want, got $actual"
    }
}

function Find-SevenZip {
    $cmd = Get-Command 7z -ErrorAction SilentlyContinue
    if ($null -ne $cmd) {
        return $cmd.Source
    }
    $fallback = 'C:\Program Files\7-Zip\7z.exe'
    if (Test-Path -LiteralPath $fallback) {
        return $fallback
    }
    throw '7z executable not found. Install 7-Zip or add 7z to PATH.'
}

function Find-MsvcTool {
    param([Parameter(Mandatory)][string]$Name)
    $cmd = Get-Command $Name -ErrorAction SilentlyContinue
    if ($null -ne $cmd) {
        return $cmd.Source
    }
    throw "MSVC tool '$Name' not found on PATH. Run this script from an x64 Developer PowerShell or after ilammy/msvc-dev-cmd."
}

$lockPath = (Resolve-Path -LiteralPath $LockFile).Path
$repoRoot = Split-Path -Parent $lockPath
$lock = Get-Content -LiteralPath $lockPath -Raw | ConvertFrom-Json

$artifact = $lock.artifacts.'windows-x86_64-dynamic'
if ($null -eq $artifact) {
    throw "mpv.lock.json is missing artifacts.'windows-x86_64-dynamic'"
}

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $repoRoot ($artifact.directory -replace '/', '\')
} elseif (-not [System.IO.Path]::IsPathRooted($OutputDir)) {
    $OutputDir = [System.IO.Path]::GetFullPath((Join-Path (Get-Location).ProviderPath $OutputDir))
}

$binDir = Join-Path $OutputDir 'bin'
$libDir = Join-Path $OutputDir 'lib'
$includeDir = Join-Path $OutputDir 'include\mpv'
$licenseDir = Join-Path $OutputDir 'licenses'
$dllPath = Join-Path $binDir 'libmpv-2.dll'
$defPath = Join-Path $libDir 'mpv.def'
$libPath = Join-Path $libDir 'mpv.lib'
$stampPath = Join-Path $OutputDir '.stamp'

$expectedStamp = "revision=$($lock.mpv.revision)`narchive=$($lock.distribution.sha256)`nrender_d3d11=$($lock.headers.'render_d3d11.h'.sha256)`n"

if (-not $Force -and (Test-Path -LiteralPath $stampPath) -and (Test-Path -LiteralPath $dllPath) -and (Test-Path -LiteralPath $libPath)) {
    $existingStamp = Get-Content -LiteralPath $stampPath -Raw
    $allHeadersPresent = $true
    foreach ($headerProp in $lock.headers.PSObject.Properties) {
        $headerPath = Join-Path $OutputDir ($headerProp.Value.file -replace '/', '\')
        if (-not (Test-Path -LiteralPath $headerPath)) {
            $allHeadersPresent = $false
            break
        }
    }
    if ($allHeadersPresent -and $existingStamp -eq $expectedStamp) {
        Write-Host "libmpv Windows SDK already provisioned at $OutputDir"
        exit 0
    }
}

# The stamp is only valid for a fully verified install. Remove it before any
# reprovisioning can replace files so a failed run cannot bless a partial SDK.
if (Test-Path -LiteralPath $stampPath) {
    Remove-Item -LiteralPath $stampPath -Force
}

$tempBase = if (-not [string]::IsNullOrWhiteSpace($env:RUNNER_TEMP)) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
$workDir = Join-Path $tempBase ("stremio-mpv-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $workDir | Out-Null

try {
    $archivePath = Join-Path $workDir $lock.distribution.asset
    Write-Host "Downloading $($lock.distribution.url)..."
    Invoke-WebRequest -Uri $lock.distribution.url -OutFile $archivePath
    Assert-Sha256 -Path $archivePath -Expected $lock.distribution.sha256 -Label $lock.distribution.asset

    $extractDir = Join-Path $workDir 'extract'
    New-Item -ItemType Directory -Force -Path $extractDir | Out-Null
    $sevenZip = Find-SevenZip
    Write-Host "Extracting $($lock.distribution.asset)..."
    & $sevenZip x -y "-o$extractDir" $archivePath | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "7z extraction failed with exit code $LASTEXITCODE"
    }

    $foundDll = Get-ChildItem -Path $extractDir -Recurse -Filter 'libmpv-2.dll' -File | Select-Object -First 1
    if ($null -eq $foundDll) {
        throw "Extracted archive does not contain libmpv-2.dll"
    }
    $foundClientHeader = Get-ChildItem -Path $extractDir -Recurse -Filter 'client.h' -File |
        Where-Object { $_.Directory.Name -eq 'mpv' } |
        Select-Object -First 1
    if ($null -eq $foundClientHeader) {
        throw "Extracted archive does not contain include/mpv/client.h"
    }
    $srcIncludeDir = $foundClientHeader.Directory.FullName

    New-Item -ItemType Directory -Force -Path $binDir, $libDir, $includeDir, $licenseDir | Out-Null
    Copy-Item -LiteralPath $foundDll.FullName -Destination $dllPath -Force
    Get-ChildItem -LiteralPath $srcIncludeDir -Filter '*.h' -File | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $includeDir $_.Name) -Force
    }

    # shinchiro/mpv-winbuild-cmake does not package render_d3d11.h in mpv-dev yet;
    # fetch any missing or stale header that carries a pinned URL and verify every SHA-256.
    foreach ($headerProp in $lock.headers.PSObject.Properties) {
        $name = $headerProp.Name
        $entry = $headerProp.Value
        $destPath = Join-Path $OutputDir ($entry.file -replace '/', '\')
        $needsFetch = $Force -or -not (Test-Path -LiteralPath $destPath)
        if (-not $needsFetch) {
            $actualHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $destPath).Hash.ToLowerInvariant()
            $needsFetch = $actualHash -ne $entry.sha256.ToLowerInvariant()
        }
        if ($needsFetch) {
            if ($entry.PSObject.Properties.Name -contains 'url' -and -not [string]::IsNullOrWhiteSpace($entry.url)) {
                Write-Host "Fetching pinned header $name from $($entry.url)..."
                Invoke-WebRequest -Uri $entry.url -OutFile $destPath
            } elseif (-not (Test-Path -LiteralPath $destPath)) {
                throw "Required header $($entry.file) is missing from the extracted archive and has no pinned URL"
            }
        }
        Assert-Sha256 -Path $destPath -Expected $entry.sha256 -Label $entry.file
    }

    foreach ($licProp in $lock.licenses.PSObject.Properties) {
        $licName = $licProp.Name
        $licEntry = $licProp.Value
        $licDest = Join-Path $licenseDir $licName
        $needsFetch = $Force -or -not (Test-Path -LiteralPath $licDest)
        if (-not $needsFetch) {
            $actualHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $licDest).Hash.ToLowerInvariant()
            $needsFetch = $actualHash -ne $licEntry.sha256.ToLowerInvariant()
        }
        if ($needsFetch) {
            Invoke-WebRequest -Uri $licEntry.url -OutFile $licDest
        }
        Assert-Sha256 -Path $licDest -Expected $licEntry.sha256 -Label $licName
    }

    $foundDef = Get-ChildItem -Path $extractDir -Recurse -Filter 'mpv.def' -File | Select-Object -First 1
    if ($null -ne $foundDef) {
        Copy-Item -LiteralPath $foundDef.FullName -Destination $defPath -Force
    } else {
        $dumpbin = Find-MsvcTool -Name 'dumpbin.exe'
        Write-Host "Generating mpv.def from libmpv-2.dll via dumpbin..."
        $exportOutput = & $dumpbin /nologo /exports $dllPath
        if ($LASTEXITCODE -ne 0) {
            throw "dumpbin /exports failed with exit code $LASTEXITCODE"
        }

        $symbols = [System.Collections.Generic.SortedSet[string]]::new([System.StringComparer]::Ordinal)
        $inTable = $false
        foreach ($line in $exportOutput) {
            if (-not $inTable) {
                if ($line -match '^\s*ordinal\s+hint\s+RVA\s+name\b') {
                    $inTable = $true
                }
                continue
            }
            if ($line -match '^\s*Summary\b') {
                break
            }
            if ($line -match '^\s*\d+\s+[0-9A-Fa-f]+\s+[0-9A-Fa-f]+\s+([^\s=]+)') {
                $sym = $Matches[1]
                if ($sym -ne '[NONAME]') {
                    [void]$symbols.Add($sym)
                }
            }
        }

        foreach ($required in @('mpv_client_api_version', 'mpv_create', 'mpv_render_context_create', 'mpv_render_context_render')) {
            if (-not $symbols.Contains($required)) {
                throw "Expected export '$required' was not found in libmpv-2.dll"
            }
        }

        $defLines = [System.Collections.Generic.List[string]]::new()
        $defLines.Add('LIBRARY libmpv-2.dll')
        $defLines.Add('EXPORTS')
        foreach ($sym in $symbols) {
            $defLines.Add("    $sym")
        }
        [System.IO.File]::WriteAllLines($defPath, $defLines, [System.Text.UTF8Encoding]::new($false))
    }

    $libExe = Find-MsvcTool -Name 'lib.exe'
    Write-Host "Generating MSVC import library lib/mpv.lib..."
    & $libExe /nologo "/def:$defPath" "/out:$libPath" /machine:x64
    if ($LASTEXITCODE -ne 0) {
        throw "lib.exe failed with exit code $LASTEXITCODE"
    }

    [System.IO.File]::WriteAllText($stampPath, $expectedStamp, [System.Text.UTF8Encoding]::new($false))
    Write-Host "libmpv Windows SDK ready at $OutputDir"
} finally {
    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
exit 0
