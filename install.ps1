# Installs Sorta, the app and the sorta command, on Windows. Run it again to update.
#
#   irm https://get.trysorta.app | iex
#
# It only writes to your user folder and doesn't need an administrator.
# Keep this file in plain ASCII: older PowerShells misread anything else.

function Install-Sorta {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # Downloads are much slower with it.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    # How it looks

    $pretty = $Host.UI.SupportsVirtualTerminal -and -not [Console]::IsOutputRedirected -and -not $env:NO_COLOR
    $esc = [char]27
    $plain = "$esc[0m"
    $bold = "$esc[1m"
    $dim = "$esc[38;5;245m"
    # The blues of the icon, from top to bottom.
    $blues = '83;160;252', '69;142;246', '56;125;240', '42;107;233', '28;89;227'

    function Show-Welcome {
        if (-not $pretty) { Write-Host "Installing Sorta $version"; return }
        $half = [string][char]0x2584
        $bars = ($half * 5), "$($half * 2)   ", ($half * 5), "   $($half * 2)", ($half * 5)
        $text = '', "${bold}Sorta$plain $dim$version$plain", 'Tidy folders, without the surprises.', '', ''
        Write-Host ''
        for ($i = 0; $i -lt 5; $i++) {
            Write-Host "  $esc[48;2;$($blues[$i])m$esc[38;5;231m   $($bars[$i])   $plain   $($text[$i])"
        }
        Write-Host "  $esc[38;2;$($blues[4])m$([string][char]0x2580 * 11)$plain"
        Write-Host ''
    }

    # A finished step, such as "App  C:\Users\me\...".
    function Show-Step($name, $detail) {
        $detail = $detail.Replace($HOME, '~')
        if ($pretty) {
            Write-Host "  $esc[38;5;41m$([char]0x221A)$plain $($name.PadRight(12))$dim$detail$plain"
        } else {
            Write-Host "${name}: $detail"
        }
    }

    function Show-Hint($command, $what) {
        if ($pretty) {
            Write-Host "    $esc[38;5;75m$($command.PadRight(28))$plain$dim$what$plain"
        } else {
            Write-Host "    $($command.PadRight(28))$what"
        }
    }

    # Draws how much has arrived, over the line that is there.
    function Show-Bar($now, $total) {
        $lit = [Math]::Floor(30 * $now / $total)
        $line = ''
        for ($i = 0; $i -lt 30; $i++) {
            if ($i -eq $lit) { $line += "$esc[38;5;238m" }
            elseif ($i -lt $lit -and $i % 6 -eq 0) { $line += "$esc[38;2;$($blues[$i / 6])m" }
            $line += [char]0x2501
        }
        $percent = ([string][Math]::Floor(100 * $now / $total)).PadLeft(3)
        $size = "$([Math]::Floor($now / 1e6)) of $([Math]::Floor($total / 1e6)) MB"
        Write-Host -NoNewline "`r  $line$plain  $percent%  $dim$size$plain"
    }

    # Installing

    function Get-Big($url, $path) {
        if (-not $pretty) { Invoke-WebRequest -UseBasicParsing $url -OutFile $path; return }
        $response = [Net.WebRequest]::Create($url).GetResponse()
        $from = $to = $null
        try {
            $total = $response.ContentLength
            $from = $response.GetResponseStream()
            $to = [IO.File]::Create($path)
            $buffer = New-Object byte[] 262144
            $now = 0
            $shown = -1
            Write-Host -NoNewline "$esc[?25l"
            while (($count = $from.Read($buffer, 0, $buffer.Length)) -gt 0) {
                $to.Write($buffer, 0, $count)
                $now += $count
                $percent = if ($total -gt 0) { [Math]::Floor(100 * $now / $total) } else { $shown }
                if ($percent -ne $shown) { Show-Bar $now $total; $shown = $percent }
            }
        } finally {
            if ($to) { $to.Dispose() }
            if ($from) { $from.Dispose() }
            $response.Dispose()
            Write-Host -NoNewline "`r$esc[K$esc[?25h"
        }
    }

    # Where to download the app from. The counter counts the install and answers with the address on
    # GitHub. Without an answer, or in a test, it is GitHub right away.
    function Get-Source($file) {
        $github = "https://github.com/electr1fy0/sorta/releases/download/"
        if (-not $env:CI) {
            try {
                $request = [Net.WebRequest]::Create("https://get.trysorta.app/$version/$file")
                $request.AllowAutoRedirect = $false
                $request.Timeout = 5000
                $response = $request.GetResponse()
                $from = $response.Headers['Location']
                $response.Dispose()
                if ($from -and $from.StartsWith($github)) { return $from }
            } catch {}
        }
        "${github}v$version/$file"
    }

    $machine = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $arch = switch ($machine) {
        'ARM64' { 'aarch64' }
        'AMD64' { 'x86_64' }
        default { throw "Sorta has no version for $machine processors." }
    }

    $release = Invoke-RestMethod -UseBasicParsing 'https://api.github.com/repos/electr1fy0/sorta/releases/latest'
    $version = $release.tag_name.TrimStart('v')
    $source = "https://github.com/electr1fy0/sorta/releases/download/v$version"
    $file = "sorta-app-windows-$arch-setup.exe"
    Show-Welcome

    $temp = Join-Path ([IO.Path]::GetTempPath()) "sorta-$([Guid]::NewGuid())"
    New-Item -ItemType Directory $temp | Out-Null
    try {
        $setup = Join-Path $temp $file
        $sums = Join-Path $temp 'sums.txt'
        Get-Big (Get-Source $file) $setup
        Invoke-WebRequest -UseBasicParsing "$source/sorta_${version}_checksums.txt" -OutFile $sums
        $line = Get-Content $sums | Where-Object { $_.EndsWith("  $file") }
        if (-not $line -or $line.Split(' ')[0] -ne (Get-FileHash $setup -Algorithm SHA256).Hash) {
            throw "Sorta wasn't installed: the download is damaged."
        }
        Show-Step 'Downloaded' "$([Math]::Floor((Get-Item $setup).Length / 1e6)) MB, and checked"

        # This closes Sorta if it is running.
        $result = Start-Process $setup -ArgumentList '--quiet', '--no-launch' -Wait -PassThru
        if ($result.ExitCode -ne 0) { throw "Sorta wasn't installed: the setup program failed." }
        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.electr1fy0.sorta'
        $root = (Get-ItemProperty $key).InstallLocation
        Show-Step 'App' $root

        # Windows puts this folder on every user's PATH.
        $bin = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps'
        New-Item -ItemType Directory -Force $bin | Out-Null
        Copy-Item -Force (Join-Path $root 'bin\sorta.exe') $bin
        Show-Step 'Command' (Join-Path $bin 'sorta.exe')
    } finally {
        Remove-Item -Recurse -Force $temp -ErrorAction SilentlyContinue
    }

    Write-Host ''
    Write-Host $(if ($pretty) { "  ${bold}Sorta is ready.$plain Open it from the Start menu, or sort from here:" } else { '  Sorta is ready. Open it from the Start menu, or sort from here:' })
    Write-Host ''
    Show-Hint 'sorta sort $HOME\Downloads' 'It asks before moving anything'
    Write-Host ''
}

Install-Sorta
