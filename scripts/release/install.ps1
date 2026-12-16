# Install the verified OwlSpace CLI into the current user's standalone location.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

function Show-Usage {
    Write-Host 'Usage: install.ps1 [--version X.Y.Z] [--no-daemon] [--source auto|cdn|github]'
    Write-Host '                   [--base-url URL] [--force]'
    Write-Host '  --force  Install a standalone copy alongside a package-manager install.'
}

function Stop-ExistingInstall {
    $command = "& '" + $executable.Replace("'", "''") + "' upgrade --source $source"
    if ($baseUrl) { $command += " --base-url '" + $baseUrl.Replace("'", "''") + "'" }
    $message = "Kept the existing path at $executable. Run owlspace upgrade to replace the executable safely:`n$command"
    if ($version) {
        $message += "`nTo install an older release with --version, first drain and uninstall the existing standalone install."
    }
    throw $message
}

function Assert-LocalPath($Path, [switch] $Directory) {
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if ($item -and (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        ($item.PSIsContainer -ne $Directory.IsPresent))) {
        if (-not $Directory) { Stop-ExistingInstall }
        throw "Refusing to traverse a non-regular install directory: $Path"
    }
}

function Get-ReleaseFile([string] $Name, [long] $Limit) {
    $uri = [Uri]::new($base, $Name)
    for ($hop = 0; $hop -le 5; $hop++) {
        try {
            $response = $client.GetAsync($uri).GetAwaiter().GetResult()
        } catch {
            # Never treat TLS validation failure as mirror unavailability.
            for ($cause = $_.Exception; $cause; $cause = $cause.InnerException) {
                if ($cause -is [Net.Sockets.SocketException] -or $cause -is [OperationCanceledException]) {
                    return $false
                }
            }
            throw
        }
        try {
            $code = [int] $response.StatusCode
            if ($code -eq 200) {
                if ($response.Content.Headers.ContentLength -gt $Limit) { throw "$Name exceeds the size limit" }
                $stream = $response.Content.ReadAsStreamAsync().GetAwaiter().GetResult()
                $file = [IO.File]::Create((Join-Path $work $Name))
                try {
                    $stream.CopyTo($file)
                    if ($file.Length -gt $Limit) { throw "$Name exceeds the size limit" }
                } finally {
                    $file.Dispose()
                }
                return $true
            }
            if ($code -in 404, 502, 503, 504) { return $false }
            if ($installedSource -eq 'github' -and ($code -in 301, 302, 303, 307, 308) -and $response.Headers.Location) {
                $next = [Uri]::new($uri, $response.Headers.Location)
                if ($next.Scheme -eq 'https' -and $next.IsDefaultPort -and -not $next.UserInfo -and
                    ($next.Host -in 'release-assets.githubusercontent.com', 'objects.githubusercontent.com' -or
                        ($next.Host -eq 'github.com' -and $next.AbsolutePath.StartsWith('/owlfoundry/owlspace/releases/download/')))) {
                    $uri = $next
                    continue
                }
            }
            throw "Could not download $Name from $base (HTTP $code)"
        } finally {
            $response.Dispose()
        }
    }
    throw 'Too many GitHub Releases redirects'
}

function Get-ReleaseAssets {
    if (-not (Get-ReleaseFile 'SHA256SUMS' 131072)) { return $null }
    $suffix = [Regex]::Escape("-$target.zip")
    $match = $null
    foreach ($line in [IO.File]::ReadLines((Join-Path $work 'SHA256SUMS'))) {
        $candidate = [Regex]::Match($line, "^(?<sha>\S+)\s+\*?(?<archive>owlspace-(?<version>$versionPattern)$suffix)$")
        if (-not $candidate.Success -or ($version -and $candidate.Groups['version'].Value -cne $version)) { continue }
        if ($match -or $candidate.Groups['sha'].Value -notmatch '\A[0-9a-fA-F]{64}\z') {
            throw 'Invalid or ambiguous SHA256SUMS entry'
        }
        $match = $candidate
    }
    if (-not $match -or -not (Get-ReleaseFile $match.Groups['archive'].Value 134217728)) { return $null }
    return $match
}

$version = ''
$source = 'auto'
$baseUrl = ''
$noDaemon = $false
$force = $false
$work = $null
$stage = $null
$client = $null
$versionPattern = '(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-rc\.[1-9][0-9]*)?'

try {
    for ($i = 0; $i -lt $args.Count; $i++) {
        $option = $args[$i]
        switch -Regex ($option) {
            '^--?version$' {
                if (++$i -ge $args.Count) { throw "$option requires a value" }
                $version = [string] $args[$i] -creplace '^v', ''
                if ($version -cnotmatch "\A$versionPattern\z") { throw 'Invalid release version' }
            }
            '^--?source$' {
                if (++$i -ge $args.Count) { throw "$option requires a value" }
                $source = [string] $args[$i]
                if ($source -cnotin 'auto', 'cdn', 'github') { throw 'Source must be auto, cdn, or github' }
            }
            '^--?base-?url$' {
                if (++$i -ge $args.Count -or -not $args[$i]) { throw "$option requires a value" }
                $baseUrl = [string] $args[$i]
            }
            '^--?no-?daemon$' { $noDaemon = $true }
            '^--?force$' { $force = $true }
            '^(-h|--?help)$' { Show-Usage; return }
            default { throw "Unknown option: $option" }
        }
    }
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
        throw 'Use install.ps1 on Windows and install.sh on Linux or macOS'
    }
    $arch = if ('System.Runtime.InteropServices.RuntimeInformation' -as [type]) {
        [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    } elseif ($env:PROCESSOR_ARCHITEW6432) {
        $env:PROCESSOR_ARCHITEW6432
    } else {
        $env:PROCESSOR_ARCHITECTURE
    }
    $target = switch ($arch) {
        { $_ -in 'X64', 'AMD64' } { 'x86_64-pc-windows-msvc' }
        'ARM64' { 'aarch64-pc-windows-msvc' }
        default { throw 'OwlSpace does not publish a CLI for this CPU architecture' }
    }

    if (-not $env:LOCALAPPDATA -or -not [IO.Path]::IsPathRooted($env:LOCALAPPDATA)) {
        throw 'LOCALAPPDATA must be an absolute directory'
    }
    $programs = Join-Path $env:LOCALAPPDATA 'Programs'
    $binDir = Join-Path $programs 'OwlSpace'
    $executable = Join-Path $binDir 'owlspace.exe'
    $current = Get-Command owlspace -ErrorAction SilentlyContinue
    if ($current.Path -match '[\\/](scoop|winget|windowsapps|chocolatey)[\\/]|[\\/]\.cargo[\\/]bin[\\/]' -and -not $force) {
        throw "Package-managed OwlSpace found at $($current.Path). Use its package manager or pass --force to install a separate standalone copy."
    }
    Assert-LocalPath $programs -Directory
    Assert-LocalPath $binDir -Directory
    Assert-LocalPath $executable

    $github = 'https://github.com/owlfoundry/owlspace/releases/'
    if ($version) { $github += "download/v$version/" } else { $github += 'latest/download/' }
    $installedSource = ''
    if ($baseUrl) {
        $base = [Uri]::new($baseUrl.TrimEnd('/') + '/', [UriKind]::Absolute)
        if ($base.UserInfo -or $base.Query -or $base.Fragment -or -not $base.Host -or
            ($base.Scheme -ne 'https' -and -not ($base.Scheme -eq 'http' -and $base.IsLoopback))) {
            throw 'Release mirrors must use HTTPS or explicit loopback HTTP, without credentials, query, or fragment'
        }
    } elseif ($source -eq 'github') {
        $base = [Uri] $github
        $installedSource = 'github'
    } else {
        $base = [Uri] 'https://dl.owlspace.app/cli/'
        $installedSource = 'cdn'
    }

    Add-Type -AssemblyName System.Net.Http
    $handler = [Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = $false
    $handler.UseCookies = $false
    if ($base.IsLoopback) { $handler.UseProxy = $false }
    $client = [Net.Http.HttpClient]::new($handler)
    $client.Timeout = [TimeSpan]::FromMinutes(5)
    $client.MaxResponseContentBufferSize = 134217728
    $work = Join-Path ([IO.Path]::GetTempPath()) "owlspace-install-$([Guid]::NewGuid())"
    [void] [IO.Directory]::CreateDirectory($work)
    $asset = Get-ReleaseAssets
    if (-not $asset -and $source -eq 'auto' -and -not $baseUrl) {
        Write-Warning 'CDN release unavailable; trying GitHub Releases.'
        $base = [Uri] $github
        $installedSource = 'github'
        $asset = Get-ReleaseAssets
    }
    if (-not $asset) { throw "Release unavailable for $target at $base" }

    $archive = $asset.Groups['archive'].Value
    $archivePath = Join-Path $work $archive
    if ((Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash -ine $asset.Groups['sha'].Value) {
        throw "SHA-256 mismatch for $archive; the existing installation was kept"
    }
    $resolvedVersion = $asset.Groups['version'].Value
    [void] [IO.Directory]::CreateDirectory($binDir)
    $stage = Join-Path $binDir ".owlspace-install-$([Guid]::NewGuid())"
    [void] [IO.Directory]::CreateDirectory($stage)
    $candidatePath = Join-Path $stage 'owlspace.exe'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($archivePath)
    try {
        # Extract one verified member to a fixed path, never arbitrary archive paths.
        $member = $archive.Substring(0, $archive.Length - 4) + '/owlspace.exe'
        $entries = @($zip.Entries | Where-Object { $_.FullName -ceq $member })
        if ($entries.Count -ne 1 -or $entries[0].Length -le 0 -or $entries[0].Length -gt 134217728) {
            throw 'Expected one CLI executable in the release archive'
        }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entries[0], $candidatePath)
    } finally {
        $zip.Dispose()
    }
    $actualVersion = & $candidatePath --version
    if ($LASTEXITCODE -ne 0 -or ($actualVersion -join "`n") -cne "owlspace $resolvedVersion") {
        throw 'The verified CLI executable did not report the requested version'
    }
    Assert-LocalPath $programs -Directory
    Assert-LocalPath $binDir -Directory
    Assert-LocalPath $executable
    if ([IO.File]::Exists($executable)) {
        if ((Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash -ine
            (Get-FileHash -LiteralPath $candidatePath -Algorithm SHA256).Hash) {
            Stop-ExistingInstall
        }
        Write-Host "Verified existing $actualVersion at $executable"
    } else {
        # File.Move without overwrite cannot replace a concurrent install.
        [IO.File]::Move($candidatePath, $executable)
        Write-Host "Installed $actualVersion at $executable"
    }
    if ($installedSource) {
        & $executable upgrade --record-installed-source $installedSource | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw 'The binary is ready, but its release source was not recorded. Run the installer again to retry.'
        }
    }

    $current = Get-Command owlspace -ErrorAction SilentlyContinue
    if (-not $current) {
        Write-Warning "PATH resolves owlspace to nothing. Add $binDir to PATH or use $executable."
    } elseif ($current.Path -ine $executable) {
        $resolution = if ($current.Path) { $current.Path } else { "$($current.CommandType) $($current.Name)" }
        Write-Warning "PATH resolves owlspace to $resolution, shadowing $executable. Put $binDir first on PATH or use the installed path."
    } else {
        Write-Host "PATH resolves owlspace to $($current.Path)."
    }
    if ($noDaemon) {
        Write-Host 'User daemon registration skipped (--no-daemon).'
    } else {
        $started = $false
        try {
            & $executable daemon install
            $started = $LASTEXITCODE -eq 0
        } catch {
            Write-Warning $_.Exception.Message
        }
        if ($started) {
            Write-Host 'User daemon registered and started.'
        } else {
            Write-Warning 'The installed binary is ready; the user daemon did not start.'
            Write-Host "Retry: & '$executable' daemon install`nForeground: & '$executable' daemon"
        }
    }
} catch {
    [Console]::Error.WriteLine("error: $($_.Exception.Message)")
    exit 1
} finally {
    if ($client) { $client.Dispose() }
    if ($stage) { Remove-Item -LiteralPath $stage -Force -Recurse -ErrorAction SilentlyContinue }
    if ($work) { Remove-Item -LiteralPath $work -Force -Recurse -ErrorAction SilentlyContinue }
}
