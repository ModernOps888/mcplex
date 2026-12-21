<#
.SYNOPSIS
    One-command installer for MCPlex on Windows (x86_64).
.DESCRIPTION
    Downloads the prebuilt MCPlex release binary from GitHub Releases,
    verifies its SHA-256 checksum against checksums.txt, installs it to
    %LOCALAPPDATA%\mcplex\bin\mcplex.exe, and adds that directory to the
    current user's PATH.

    Usage:
      irm https://github.com/ModernOps888/mcplex/releases/latest/download/install.ps1 -OutFile install.ps1; .\install.ps1

    Optional environment overrides:
      $env:MCPLEX_VERSION     = "v0.8.2"
      $env:MCPLEX_INSTALL_DIR = "$env:LOCALAPPDATA\mcplex\bin"
#>
$ErrorActionPreference = 'Stop'

$Repo = 'ModernOps888/mcplex'
$Artifact = 'mcplex-windows-x86_64.exe'
$InstallDir = if ($env:MCPLEX_INSTALL_DIR) { $env:MCPLEX_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'mcplex\bin' }
$Version = if ($env:MCPLEX_VERSION) { $env:MCPLEX_VERSION.Trim() } else { '' }

if ($Version) {
    if (-not $Version.StartsWith('v')) { $Version = "v$Version" }
    $BaseUrl = "https://github.com/$Repo/releases/download/$Version"
    $Label = $Version
} else {
    $BaseUrl = "https://github.com/$Repo/releases/latest/download"
    $Label = 'latest'
}

$BinaryUrl = "$BaseUrl/$Artifact"
$ChecksumsUrl = "$BaseUrl/checksums.txt"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("mcplex-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $TmpBin = Join-Path $TmpDir $Artifact
    $TmpChecksums = Join-Path $TmpDir 'checksums.txt'

    Write-Host "Downloading MCPlex ($Label) for Windows x86_64..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $BinaryUrl -OutFile $TmpBin -UseBasicParsing

    $ChecksumsAvailable = $false
    try {
        Invoke-WebRequest -Uri $ChecksumsUrl -OutFile $TmpChecksums -UseBasicParsing
        $ChecksumsAvailable = $true
    } catch {
        Write-Warning "checksums.txt not found for release $Label; skipping SHA-256 verification."
    }

    if ($ChecksumsAvailable) {
        $ExpectedLine = Get-Content -Path $TmpChecksums | Where-Object { $_ -match ("\s+" + [regex]::Escape($Artifact) + "$") } | Select-Object -First 1
        if (-not $ExpectedLine) {
            throw "Entry for $Artifact was not found in checksums.txt."
        }
        $ExpectedHash = ($ExpectedLine.Trim() -split '\s+')[0].ToLowerInvariant()
        $ActualHash = (Get-FileHash -Path $TmpBin -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($ActualHash -ne $ExpectedHash) {
            throw "SHA-256 checksum mismatch for $Artifact. Expected $ExpectedHash, got $ActualHash."
        }
        Write-Host "Verified SHA-256 checksum: $ActualHash" -ForegroundColor Green
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $TargetExe = Join-Path $InstallDir 'mcplex.exe'
    Copy-Item -Path $TmpBin -Destination $TargetExe -Force

    # Download starter config if none exists next to bin/
    $ConfigRoot = Split-Path -Path $InstallDir -Parent
    $StarterConfig = Join-Path $ConfigRoot 'mcplex.toml'
    if (-not (Test-Path $StarterConfig)) {
        try {
            $ConfigRef = if ($Version) { $Version } else { 'master' }
            Invoke-WebRequest -Uri "https://raw.githubusercontent.com/$Repo/$ConfigRef/mcplex.toml" -OutFile $StarterConfig -UseBasicParsing
        } catch {
            Write-Warning "Could not download starter mcplex.toml; you can fetch it from https://github.com/$Repo/blob/master/mcplex.toml"
        }
    }

    # Add InstallDir to user PATH if not already present
    $UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $UserPath) { $UserPath = '' }
    $PathEntries = $UserPath -split ';' | Where-Object { $_ -and $_.Trim() -ne '' }
    $AlreadyInPath = $PathEntries | Where-Object { $_.TrimEnd('\') -ieq $InstallDir.TrimEnd('\') }
    if (-not $AlreadyInPath) {
        $NewUserPath = if ($UserPath.TrimEnd(';')) { "$($UserPath.TrimEnd(';'));$InstallDir" } else { $InstallDir }
        [Environment]::SetEnvironmentVariable('Path', $NewUserPath, 'User')
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "Added $InstallDir to your user PATH." -ForegroundColor Yellow
    }

    Write-Host ""
    Write-Host "MCPlex installed successfully: $TargetExe" -ForegroundColor Green
    if (Test-Path $StarterConfig) {
        Write-Host "Starter config: $StarterConfig"
    }
    Write-Host "Verify with: mcplex --version"
    Write-Host "Run with:    mcplex --config `"$StarterConfig`""
} finally {
    if (Test-Path $TmpDir) {
        Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
