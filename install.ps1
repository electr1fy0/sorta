# Installs Sorta, the app and the sorta command, on Windows. Run it again to update.
#
#   irm https://raw.githubusercontent.com/electr1fy0/sorta/main/install.ps1 | iex
#
# It only writes to your user folder and doesn't need an administrator.

function Install-Sorta {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # Downloads are much slower with it.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $machine = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $arch = switch ($machine) {
        'ARM64' { 'aarch64' }
        'AMD64' { 'x86_64' }
        default { throw "Sorta has no version for $machine processors." }
    }

    $release = Invoke-RestMethod -UseBasicParsing 'https://api.github.com/repos/electr1fy0/sorta/releases/latest'
    $version = $release.tag_name.TrimStart('v')
    $from = "https://github.com/electr1fy0/sorta/releases/download/v$version"
    $file = "sorta-app-windows-$arch-setup.exe"
    $temp = Join-Path ([IO.Path]::GetTempPath()) "sorta-$([Guid]::NewGuid())"
    New-Item -ItemType Directory $temp | Out-Null
    try {
        Write-Host "Downloading Sorta $version..."
        $setup = Join-Path $temp $file
        $sums = Join-Path $temp 'sums.txt'
        Invoke-WebRequest -UseBasicParsing "$from/$file" -OutFile $setup
        Invoke-WebRequest -UseBasicParsing "$from/sorta_${version}_checksums.txt" -OutFile $sums
        $line = Get-Content $sums | Where-Object { $_.EndsWith("  $file") }
        if (-not $line -or $line.Split(' ')[0] -ne (Get-FileHash $setup -Algorithm SHA256).Hash) {
            throw "Sorta wasn't installed: the download is damaged."
        }

        # This closes Sorta if it is running.
        $result = Start-Process $setup -ArgumentList '--quiet', '--no-launch' -Wait -PassThru
        if ($result.ExitCode -ne 0) { throw "Sorta wasn't installed: the setup program failed." }

        # Windows puts this folder on every user's PATH.
        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.electr1fy0.sorta'
        $root = (Get-ItemProperty $key).InstallLocation
        $bin = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps'
        New-Item -ItemType Directory -Force $bin | Out-Null
        Copy-Item -Force (Join-Path $root 'bin\sorta.exe') $bin
    } finally {
        Remove-Item -Recurse -Force $temp -ErrorAction SilentlyContinue
    }

    Write-Host "Sorta $version is installed."
    Write-Host 'Open Sorta from the Start menu.'
    Write-Host 'To use the command, run: sorta --help'
}

Install-Sorta
