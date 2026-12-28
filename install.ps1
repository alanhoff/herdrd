& {
    $ErrorActionPreference = 'Stop'
    if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { throw 'Use 64-bit PowerShell on Windows x64.' }
    $base = 'https://github.com/alanhoff/herdrd/releases/latest/download'
    $asset = 'herdrd-windows-x64.zip'
    $existing = Get-Command herdrd.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $bin = if ($existing) { Split-Path $existing.Source } else { Join-Path $env:LOCALAPPDATA 'Programs\herdrd' }
    $exe = Join-Path $bin 'herdrd.exe'
    if (Test-Path -LiteralPath $exe) {
        if ((& $exe --version) -notmatch '^herdrd ') { throw "Not a herdrd installation: $exe" }
        if (& $exe --help | Select-String '^\s+update\s') {
            & $exe update
            if ($LASTEXITCODE) { throw 'Update failed.' }
            return
        }
    }
    New-Item -ItemType Directory -Force -Path $bin | Out-Null
    $tmp = New-Item -ItemType Directory -Path (Join-Path $bin ([guid]::NewGuid().ToString()))
    try {
        $zip = Join-Path $tmp.FullName $asset
        Invoke-WebRequest -UseBasicParsing "$base/$asset" -OutFile $zip
        $sums = (Invoke-WebRequest -UseBasicParsing "$base/SHA256SUMS").Content
        if ($sums -is [byte[]]) { $sums = [Text.Encoding]::UTF8.GetString($sums) }
        if ($sums -notmatch '(?m)^([0-9a-f]{64})  herdrd-windows-x64\.zip\r?$') { throw 'Missing release checksum.' }
        if ((Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash -ne $Matches[1]) { throw 'SHA-256 mismatch.' }
        Expand-Archive -LiteralPath $zip -DestinationPath $tmp.FullName
        $staged = Join-Path $tmp.FullName 'herdrd.exe'
        & $staged --version
        if ($LASTEXITCODE) { throw 'Cannot start the downloaded build.' }
        if (Test-Path -LiteralPath $exe) {
            $dir = New-Item -ItemType Directory -Force -Path (Join-Path $bin '.herdrd-update')
            $old = Join-Path $dir.FullName 'retired.exe'
            [IO.File]::Move($exe, $old)
            try { [IO.File]::Move($staged, $exe) }
            catch { [IO.File]::Move($old, $exe); throw }
            Write-Output 'Restart the previous herdrd process to use the new build.'
        } else { [IO.File]::Move($staged, $exe) }
    } finally {
        Remove-Item -LiteralPath $tmp.FullName -Recurse -Force
    }
    $old = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($old -split ';' -notcontains $bin) {
        [Environment]::SetEnvironmentVariable('Path', "$old;$bin".TrimStart(';'), 'User')
    }
    & $exe update
    if ($LASTEXITCODE) { throw 'Installed herdrd but could not update both executables.' }
    foreach ($dir in [Environment]::GetEnvironmentVariable('Path','User') -split ';') {
        if ($dir -and $env:Path -split ';' -notcontains $dir) { $env:Path += ";$dir" }
    }
    Write-Output "Installed $exe"
}
