#!/usr/bin/env bash
#
# Renders packaging/install/install.ps1, a template that is itself valid PowerShell, into the
# Windows install script of one release (CLT-install-script-holds-its-msi): the version, the
# release's download URL, and the SHA-256 of its .msi, read from checksum lines in the `sha256sum`
# format.
#
# Usage:
#     packaging/install/render-ps1.sh <version> <base-url> <checksums-file> > install.ps1
# Exit code 0 on success, 1 when the .msi's checksum is missing, 2 on a wrong argument.
set -euo pipefail

if [ $# -ne 3 ]; then
	echo "usage: $0 <version> <base-url> <checksums-file>" >&2
	exit 2
fi
version=$1
base=$2
sums=$3
here=$(cd "$(dirname "$0")" && pwd)

name="supervisor_${version}_windows_amd64.msi"
sum=$(awk -v name="$name" '$2 == name || $2 == "*" name { print $1 }' "$sums")
if ! [[ $sum =~ ^[0-9a-f]{64}$ ]]; then
	echo "render-ps1.sh: no SHA-256 for $name in $sums" >&2
	exit 1
fi

sed -e "s|@VERSION@|$version|g" \
	-e "s|@BASE_URL@|$base|g" \
	-e "s|@SHA256_MSI@|$sum|g" \
	"$here/install.ps1"
