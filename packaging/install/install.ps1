# Installs the OpAMP Fleet Client @VERSION@ on a Windows host from this release's .msi
# (CLT-install-script-holds-its-msi). The release run wrote the version and the SHA-256 of the .msi
# into this copy; nothing is installed that does not match it.
#
#   Invoke-WebRequest -UseBasicParsing -OutFile install.ps1 `
#       https://github.com/<repository>/releases/latest/download/install.ps1
#   powershell -ExecutionPolicy Bypass -File .\install.ps1 `
#       [-Endpoint wss://<server>:4320/v1/opamp] [-NoSelfUpdate] `
#       [-FleetFiles C:\fleet] [-BootstrapPasswordFile C:\fleet\bootstrap.pass]
#
# Run it from an elevated PowerShell. It runs `msiexec /i <file> /qn /norestart`, waits, and exits
# with msiexec's exit code. -Endpoint passes ENDPOINT=<URL> and -NoSelfUpdate passes SELFUPDATE=0;
# it passes no other property, so an -Endpoint with a character no URL holds, such as a quote or a
# space, is refused. The .msi registers the service and leaves it stopped.
#
# -FleetFiles <dir> passes FLEETFILES=<dir> and -BootstrapPasswordFile <file> passes
# BOOTSTRAPPASSWORDFILE=<file> (CLT-msi-enrols-in-one-step). Each needs -Endpoint, and each must
# name an absolute path that exists: a directory, and a file. -BootstrapPasswordFile needs
# -FleetFiles too. With a bootstrap identity in the
# directory, the .msi starts the service, which enrols the host in the background. The password
# never stands on a command line: only the file's path is passed.
#
# OPAMP_FLEET_DOWNLOAD_BASE replaces the release's URL, for a mirror; the checksum still decides.
#
# The whole script is one function, called on its last line: a download cut short runs nothing.
param(
    [string]$Endpoint = '',
    [switch]$NoSelfUpdate,
    [string]$FleetFiles = '',
    [string]$BootstrapPasswordFile = ''
)

$Version = '@VERSION@'
$BaseUrl = '@BASE_URL@'
$Sha256Msi = '@SHA256_MSI@'

function Install-OpampFleet {
    param(
        [string]$Endpoint,
        [switch]$NoSelfUpdate,
        [string]$FleetFiles,
        [string]$BootstrapPasswordFile
    )
    Set-StrictMode -Version 2.0
    $ErrorActionPreference = 'Stop'
    # Invoke-WebRequest draws a progress bar that slows the download on Windows PowerShell.
    $ProgressPreference = 'SilentlyContinue'

    # The characters of a URL and nothing else: a quote would end ENDPOINT="..." and let the rest
    # pass as further properties, and a space or a control character has no place in a URL. `\z`
    # ends the match at the end of the text: .NET's `$` also matches before a final line break.
    if ($Endpoint -and $Endpoint -cnotmatch '^[A-Za-z0-9._~:/?#@!$&''()*+,;=%\[\]-]+\z') {
        [Console]::Error.WriteLine('install.ps1: -Endpoint holds a character no URL holds')
        exit 1
    }
    # The fleet's files and the password file: each needs the Server to enrol with, and each is an
    # absolute path that exists. A quote would end FLEETFILES="..." and let the rest pass as
    # further properties, and a control character or a line break has no place in a path.
    $paths = @(
        @{ Name = '-FleetFiles'; Value = $FleetFiles; Type = 'Container'; Kind = 'directory' },
        @{ Name = '-BootstrapPasswordFile'; Value = $BootstrapPasswordFile; Type = 'Leaf'; Kind = 'file' }
    )
    foreach ($path in $paths) {
        $value = $path.Value
        if (-not $value) {
            continue
        }
        $name = $path.Name
        if (-not $Endpoint) {
            [Console]::Error.WriteLine("install.ps1: $name needs -Endpoint")
            exit 1
        }
        if ($value -match '["\p{Cc}]') {
            [Console]::Error.WriteLine("install.ps1: $name holds a quote or a control character")
            exit 1
        }
        # A drive and its root, or a UNC share: a path that names the same place whatever the
        # directory msiexec's custom action runs in.
        if ($value -notmatch '^([A-Za-z]:\\|\\\\)') {
            [Console]::Error.WriteLine("install.ps1: $name must name an absolute path")
            exit 1
        }
        if (-not (Test-Path -LiteralPath $value -PathType $path.Type)) {
            [Console]::Error.WriteLine("install.ps1: $name names no $($path.Kind): $value")
            exit 1
        }
    }
    # The password opens a bootstrap.p12 among the fleet's files, and the .msi refuses it without
    # them; refused here, before the download.
    if ($BootstrapPasswordFile -and -not $FleetFiles) {
        [Console]::Error.WriteLine('install.ps1: -BootstrapPasswordFile needs -FleetFiles')
        exit 1
    }

    $arch = $env:PROCESSOR_ARCHITEW6432
    if (-not $arch) {
        $arch = $env:PROCESSOR_ARCHITECTURE
    }
    if ($arch -ne 'AMD64') {
        $archives = "supervisor_${Version}_<os>_<arch>.tar.gz of $BaseUrl"
        [Console]::Error.WriteLine("install.ps1: no .msi for $arch; take $archives")
        exit 1
    }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        [Console]::Error.WriteLine('install.ps1: run it as an administrator, elevated')
        exit 1
    }

    $base = $BaseUrl
    if ($env:OPAMP_FLEET_DOWNLOAD_BASE) {
        $base = $env:OPAMP_FLEET_DOWNLOAD_BASE
    }
    $name = "supervisor_${Version}_windows_amd64.msi"
    $url = "$base/$name"
    if (([Uri]$url).Scheme -ne 'https') {
        [Console]::Error.WriteLine("install.ps1: $url is not HTTPS; nothing was downloaded")
        exit 1
    }

    $dir = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
    New-Item -ItemType Directory -Path $dir | Out-Null
    $file = Join-Path $dir $name
    # Windows PowerShell 5.1 may offer only older TLS versions unless told otherwise.
    $protocols = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    [Net.ServicePointManager]::SecurityProtocol = $protocols
    [Console]::Error.WriteLine("install.ps1: downloading $name")
    try {
        Invoke-WebRequest -Uri $url -OutFile $file -UseBasicParsing
    } catch {
        Remove-Item -LiteralPath $dir -Recurse -Force
        [Console]::Error.WriteLine("install.ps1: downloading $url failed: $_")
        exit 1
    }
    # Held open from the hash until msiexec returns, sharing reads only: nothing can write, swap
    # or delete the file between the check and the install, and msiexec still reads it.
    # The mode, the access and the share: open, read, and reads only beside it.
    $held = [IO.File]::Open($file, 'Open', 'Read', 'Read')
    $sha256 = [Security.Cryptography.SHA256]::Create()
    $digest = [BitConverter]::ToString($sha256.ComputeHash($held))
    $sha256.Dispose()
    $actual = ($digest -replace '-', '').ToLowerInvariant()
    if ($actual -ne $Sha256Msi) {
        $held.Dispose()
        Remove-Item -LiteralPath $dir -Recurse -Force
        $why = "expected $Sha256Msi, got $actual; nothing was installed"
        [Console]::Error.WriteLine("install.ps1: $name does not match its checksum ($why)")
        exit 1
    }

    $arguments = @('/i', "`"$file`"", '/qn', '/norestart')
    if ($Endpoint) {
        $arguments += "ENDPOINT=`"$Endpoint`""
    }
    if ($NoSelfUpdate) {
        $arguments += 'SELFUPDATE=0'
    }
    if ($FleetFiles) {
        $arguments += "FLEETFILES=`"$FleetFiles`""
    }
    if ($BootstrapPasswordFile) {
        $arguments += "BOOTSTRAPPASSWORDFILE=`"$BootstrapPasswordFile`""
    }
    try {
        $msiexec = Start-Process -FilePath 'msiexec.exe' -ArgumentList $arguments -Wait -PassThru
    } finally {
        $held.Dispose()
    }
    Remove-Item -LiteralPath $dir -Recurse -Force
    exit $msiexec.ExitCode
}

Install-OpampFleet -Endpoint $Endpoint -NoSelfUpdate:$NoSelfUpdate -FleetFiles $FleetFiles -BootstrapPasswordFile $BootstrapPasswordFile
