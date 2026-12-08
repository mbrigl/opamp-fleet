# Installs the OpAMP Fleet Client @VERSION@ on a Windows host from this release's .msi
# (CLT-install-script-holds-its-msi). The release run wrote the version and the SHA-256 of the .msi
# into this copy; nothing is installed that does not match it.
#
#   Invoke-WebRequest -UseBasicParsing -OutFile install.ps1 `
#       https://github.com/<repository>/releases/latest/download/install.ps1
#   powershell -ExecutionPolicy Bypass -File .\install.ps1 `
#       [-Endpoint wss://<server>:4320/v1/opamp] [-NoSelfUpdate] `
#       [-FleetFiles C:\fleet] [-BootstrapPasswordFile C:\fleet\bootstrap.pass] `
#       [-Proxy http://<host>:<port> [-NoProxy <list>] `
#        [-ProxyUsername <name> -ProxyPasswordFile C:\fleet\proxy.pass]]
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
# -Proxy <URL> downloads the .msi through that HTTP proxy, and with -Endpoint passes PROXY=<URL>;
# -NoProxy <list>, -ProxyUsername <name> and -ProxyPasswordFile <file> pass NOPROXY, PROXYUSERNAME
# and PROXYPASSWORDFILE (CLT-proxy-tunnel-in-fleet-transport §10). Each needs -Proxy. Without
# -Endpoint they serve the download alone. A username and a password file send Basic for the
# download, only to a proxy on a loopback IP literal; the password is read from the file into
# this process and never stands on a command line.
#
# OPAMP_FLEET_DOWNLOAD_BASE replaces the release's URL, for a mirror; the checksum still decides.
#
# The whole script is one function, called on its last line: a download cut short runs nothing.
param(
    [string]$Endpoint = '',
    [switch]$NoSelfUpdate,
    [string]$FleetFiles = '',
    [string]$BootstrapPasswordFile = '',
    [string]$Proxy = '',
    [string]$NoProxy = '',
    [string]$ProxyUsername = '',
    [string]$ProxyPasswordFile = ''
)

$Version = '@VERSION@'
$BaseUrl = '@BASE_URL@'
$Sha256Msi = '@SHA256_MSI@'

function Install-OpampFleet {
    param(
        [string]$Endpoint,
        [switch]$NoSelfUpdate,
        [string]$FleetFiles,
        [string]$BootstrapPasswordFile,
        [string]$Proxy,
        [string]$NoProxy,
        [string]$ProxyUsername,
        [string]$ProxyPasswordFile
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
    # The proxy serves the download with or without -Endpoint, and is refused before it where it
    # cannot (CLT-proxy-tunnel-in-fleet-transport §10). A quote would end PROXY="..." and let the
    # rest pass as further properties.
    if (-not $Proxy -and ($NoProxy -or $ProxyUsername -or $ProxyPasswordFile)) {
        [Console]::Error.WriteLine('install.ps1: -NoProxy, -ProxyUsername and -ProxyPasswordFile need -Proxy')
        exit 1
    }
    # Exactly http://<host>:<port> and an optional /, as the Client takes it: the host a name, an
    # IPv4 address of four octets or a bracketed IPv6 address, and the port 1 to 65535. User
    # information, a path, a query, a fragment, and 127.1 or 2130706433, which Windows would read
    # as addresses, are refused.
    $proxyHost = ''
    if ($Proxy) {
        $octet = '(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])'
        $form = $Proxy -cmatch '^http://(?<host>\[[0-9A-Fa-f:.]+\]|[A-Za-z0-9.-]+):(?<port>[1-9][0-9]{0,4})/?\z'
        if ($form) {
            $proxyHost = $Matches['host']
            $port = [int]$Matches['port']
            $address = $null
            if ($port -gt 65535) {
                $form = $false
            } elseif ($proxyHost.StartsWith('[')) {
                $inner = $proxyHost.Trim('[', ']')
                $form = [Net.IPAddress]::TryParse($inner, [ref]$address) -and
                    $address.AddressFamily -eq [Net.Sockets.AddressFamily]::InterNetworkV6
            } elseif ($proxyHost -cmatch '^[0-9.]+\z') {
                $form = $proxyHost -cmatch "^$octet(\.$octet){3}\z"
            } else {
                $form = $proxyHost -cnotmatch '(^[.-]|[.-]\z|\.\.)'
            }
        }
        if (-not $form) {
            [Console]::Error.WriteLine('install.ps1: -Proxy takes http://<host>:<port>, the host a name, an IPv4 address or a bracketed IPv6 address')
            exit 1
        }
    }
    if ($NoProxy -and $NoProxy -cnotmatch '^[A-Za-z0-9.:/, -]+\z') {
        [Console]::Error.WriteLine('install.ps1: -NoProxy holds a character no host or network holds')
        exit 1
    }
    $credential = $null
    if ($ProxyUsername -or $ProxyPasswordFile) {
        if (-not ($ProxyUsername -and $ProxyPasswordFile)) {
            [Console]::Error.WriteLine('install.ps1: -ProxyUsername and -ProxyPasswordFile go together')
            exit 1
        }
        if ($ProxyUsername -match '["\p{Cc}:]') {
            [Console]::Error.WriteLine('install.ps1: -ProxyUsername holds a quote, a colon or a control character')
            exit 1
        }
        if ($ProxyPasswordFile -match '["\p{Cc}]' -or $ProxyPasswordFile -notmatch '^([A-Za-z]:\\|\\\\)') {
            [Console]::Error.WriteLine('install.ps1: -ProxyPasswordFile must name an absolute path without a quote')
            exit 1
        }
        if (-not (Test-Path -LiteralPath $ProxyPasswordFile -PathType Leaf)) {
            [Console]::Error.WriteLine("install.ps1: -ProxyPasswordFile names no file: $ProxyPasswordFile")
            exit 1
        }
        # A credential goes to a proxy on a loopback IP literal alone, as the Client sends one
        # (CLT-proxy-tunnel-in-fleet-transport §7).
        $address = $null
        $loopback = $proxyHost -ceq '[::1]' -or ($proxyHost -cmatch '^127\.' -and
            [Net.IPAddress]::TryParse($proxyHost, [ref]$address) -and [Net.IPAddress]::IsLoopback($address))
        if (-not $loopback) {
            $why = 'a proxy credential is sent only to a proxy on a loopback IP literal (127.0.0.0/8 or [::1]), as the Client sends one'
            [Console]::Error.WriteLine("install.ps1: ${why}; reach $Proxy through a relay on this host, such as Cntlm or Px")
            exit 1
        }
        # UTF-8, a byte order mark no part of the password, as the Client reads the file.
        $line = Get-Content -LiteralPath $ProxyPasswordFile -TotalCount 1 -Encoding UTF8
        if ($line) {
            $line = $line.TrimEnd("`r").TrimStart([char]0xFEFF)
        }
        if (-not $line) {
            [Console]::Error.WriteLine("install.ps1: -ProxyPasswordFile ${ProxyPasswordFile}: its first line is empty")
            exit 1
        }
        $secure = ConvertTo-SecureString -String $line -AsPlainText -Force
        $line = $null
        $credential = New-Object Management.Automation.PSCredential($ProxyUsername, $secure)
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
    $through = @{}
    if ($Proxy) {
        $through['Proxy'] = $Proxy
    }
    if ($credential) {
        $through['ProxyCredential'] = $credential
    }
    try {
        Invoke-WebRequest -Uri $url -OutFile $file -UseBasicParsing @through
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
    if ($Endpoint -and $Proxy) {
        $arguments += "PROXY=`"$Proxy`""
        if ($NoProxy) {
            $arguments += "NOPROXY=`"$NoProxy`""
        }
        if ($ProxyUsername) {
            $arguments += "PROXYUSERNAME=`"$ProxyUsername`""
            $arguments += "PROXYPASSWORDFILE=`"$ProxyPasswordFile`""
        }
    }
    try {
        $msiexec = Start-Process -FilePath 'msiexec.exe' -ArgumentList $arguments -Wait -PassThru
    } finally {
        $held.Dispose()
    }
    Remove-Item -LiteralPath $dir -Recurse -Force
    exit $msiexec.ExitCode
}

Install-OpampFleet -Endpoint $Endpoint -NoSelfUpdate:$NoSelfUpdate -FleetFiles $FleetFiles -BootstrapPasswordFile $BootstrapPasswordFile -Proxy $Proxy -NoProxy $NoProxy -ProxyUsername $ProxyUsername -ProxyPasswordFile $ProxyPasswordFile
