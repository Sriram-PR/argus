# Installs argus for your account: irm https://raw.githubusercontent.com/Sriram-PR/argus/main/install.ps1 | iex
# Downloads the latest release's argus.exe, refuses it unless its SHA-256 matches the release's argus.exe.sha256,
# puts it in %LOCALAPPDATA%\Programs\argus and starts it. Needs no admin. Read it first if you like: it's this file.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $repo = 'Sriram-PR/argus'
    $headers = @{ 'User-Agent' = 'argus-install' }
    $dir = if ($env:ARGUS_INSTALL_DIR) { $env:ARGUS_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\argus' }
    $exe = Join-Path $dir 'argus.exe'

    $running = @(Get-Process -Name argus -ErrorAction SilentlyContinue)
    if ($running) {
        $where = ($running | ForEach-Object { $_.Path } | Where-Object { $_ } | Select-Object -Unique) -join ', '
        throw "argus is already running ($where). It updates itself from Settings > Updates; to reinstall, quit it from its tray icon first."
    }

    Write-Host 'Looking up the latest argus release...'
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers $headers
    $exeAsset = $release.assets | Where-Object { $_.name -eq 'argus.exe' } | Select-Object -First 1
    $sumAsset = $release.assets | Where-Object { $_.name -eq 'argus.exe.sha256' } | Select-Object -First 1
    if (-not $exeAsset -or -not $sumAsset) { throw "The latest release ($($release.tag_name)) doesn't have argus.exe and argus.exe.sha256." }

    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $download = Join-Path $dir 'argus.exe.download'
    $sumFile = Join-Path $dir 'argus.exe.sha256'
    try {
        Write-Host "Downloading argus $($release.tag_name)..."
        Invoke-WebRequest -UseBasicParsing -Headers $headers -Uri $exeAsset.browser_download_url -OutFile $download
        Invoke-WebRequest -UseBasicParsing -Headers $headers -Uri $sumAsset.browser_download_url -OutFile $sumFile
        $want = ((Get-Content -LiteralPath $sumFile -Raw) -split '\s+')[0].Trim().ToLower()
        $got = (Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash.ToLower()
        if ($want -notmatch '^[0-9a-f]{64}$' -or $got -ne $want) { throw "The download's SHA-256 ($got) doesn't match the release's ($want), so it wasn't installed." }
        Move-Item -LiteralPath $download -Destination $exe -Force
    } finally {
        Remove-Item -LiteralPath $download, $sumFile -Force -ErrorAction SilentlyContinue
    }

    Write-Host "Installed argus $($release.tag_name) to $exe (SHA-256 checked)."
    if (-not $env:ARGUS_NO_START) {
        Start-Process -FilePath $exe
        Write-Host 'argus is starting; its window opens with a welcome the first time.'
    }
}
