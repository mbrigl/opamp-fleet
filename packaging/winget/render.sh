#!/usr/bin/env bash
#
# Renders the three winget manifest files of one release into <out-dir>
# (CLT-install-uninstall-scripts §16, §17): the version, the .msi's URL and SHA-256, and the .msi's
# Manufacturer, Name and UpgradeCode, read from packaging/windows/supervisor.wxs so the manifest
# cannot disagree with the installer it describes.
#
# Usage:
#     packaging/winget/render.sh <version> <msi-url> <msi-sha256> <out-dir>
# Exit code 0 on success, 1 when the .msi's identity cannot be read, 2 on a wrong argument.
set -euo pipefail

if [ $# -ne 4 ]; then
	echo "usage: $0 <version> <msi-url> <msi-sha256> <out-dir>" >&2
	exit 2
fi
version=$1
url=$2
sha=$3
out=$4
here=$(cd "$(dirname "$0")" && pwd)
wxs="$here/../windows/supervisor.wxs"

if ! [[ $sha =~ ^[0-9a-fA-F]{64}$ ]]; then
	echo "render.sh: not a SHA-256: $sha" >&2
	exit 2
fi

# The value of the attribute <name> on the <Package> element of the .wxs.
package_attribute() {
	local value
	value=$(awk -v name="$1" '
		/<Package[[:space:]]/ { inside = 1 }
		inside {
			if (match($0, name "=\"[^\"]*\"")) {
				v = substr($0, RSTART + length(name) + 2, RLENGTH - length(name) - 3)
				print v
				exit
			}
			if ($0 ~ />/) { inside = 0 }
		}' "$wxs")
	if [ -z "$value" ]; then
		echo "render.sh: no $1 on the Package of $wxs" >&2
		exit 1
	fi
	printf '%s' "$value"
}

publisher=$(package_attribute Manufacturer)
name=$(package_attribute Name)
upgrade=$(package_attribute UpgradeCode)
sha_upper=$(printf '%s' "$sha" | tr '[:lower:]' '[:upper:]')

mkdir -p "$out"
for file in OpAMPFleet.Agent.yaml OpAMPFleet.Agent.installer.yaml OpAMPFleet.Agent.locale.en-US.yaml; do
	sed -e "s|@VERSION@|$version|g" \
		-e "s|@MSI_URL@|$url|g" \
		-e "s|@MSI_SHA256@|$sha_upper|g" \
		-e "s|@UPGRADE_CODE@|$upgrade|g" \
		-e "s|@PUBLISHER@|$publisher|g" \
		-e "s|@PACKAGE_NAME@|$name|g" \
		"$here/$file" >"$out/$file"
done
