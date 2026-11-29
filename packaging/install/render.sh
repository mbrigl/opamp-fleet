#!/usr/bin/env bash
#
# Renders packaging/install/install.sh, a template that is itself valid sh, into the install
# script of one release (CLT-install-script-and-winget §1): the version, the release's download
# URL, and the SHA-256 of its four Linux packages, read from checksum lines in the `sha256sum`
# format.
#
# Usage:
#     packaging/install/render.sh <version> <base-url> <checksums-file> > install.sh
# Exit code 0 on success, 1 when a package's checksum is missing, 2 on a wrong argument.
set -euo pipefail

if [ $# -ne 3 ]; then
	echo "usage: $0 <version> <base-url> <checksums-file>" >&2
	exit 2
fi
version=$1
base=$2
sums=$3
here=$(cd "$(dirname "$0")" && pwd)

# The checksum of supervisor_<version>_linux_<arch>.<format>, from the checksums file.
sum_of() {
	local name="supervisor_${version}_linux_$1.$2" sum
	sum=$(awk -v name="$name" '$2 == name || $2 == "*" name { print $1 }' "$sums")
	if ! [[ $sum =~ ^[0-9a-f]{64}$ ]]; then
		echo "render.sh: no SHA-256 for $name in $sums" >&2
		exit 1
	fi
	printf '%s' "$sum"
}

amd64_deb=$(sum_of amd64 deb)
arm64_deb=$(sum_of arm64 deb)
amd64_rpm=$(sum_of amd64 rpm)
arm64_rpm=$(sum_of arm64 rpm)

sed -e "s|@VERSION@|$version|g" \
	-e "s|@BASE_URL@|$base|g" \
	-e "s|@SHA256_AMD64_DEB@|$amd64_deb|g" \
	-e "s|@SHA256_ARM64_DEB@|$arm64_deb|g" \
	-e "s|@SHA256_AMD64_RPM@|$amd64_rpm|g" \
	-e "s|@SHA256_ARM64_RPM@|$arm64_rpm|g" \
	"$here/install.sh"
