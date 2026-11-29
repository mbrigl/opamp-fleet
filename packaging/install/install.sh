#!/bin/sh
# Installs the OpAMP Fleet Client @VERSION@ on a Linux host from this release's .deb or .rpm
# (CLT-install-script-and-winget). The release run wrote the version and the SHA-256 of the four
# Linux packages into this copy; nothing is installed that does not match them.
#
#   curl -fsSL https://github.com/<repository>/releases/latest/download/install.sh | sudo sh
#   curl -fsSL .../install.sh | sudo sh -s -- --endpoint wss://<server>:4320/v1/opamp \
#       --fleet-files /root/fleet [--bootstrap-password-file <file>] [--no-self-update]
#
# Without --endpoint it installs the package and leaves the service registered and stopped, as
# the package does. With --endpoint it then runs `opamp-fleet service install` with the options
# given, which writes the configuration and enrols the host. It starts no service.
#
# OPAMP_FLEET_DOWNLOAD_BASE replaces the release's URL, for a mirror; the checksums still decide.
#
# The whole script is one function, called on its last line: a download cut short runs nothing.
set -eu

VERSION='@VERSION@'
BASE_URL='@BASE_URL@'
SHA256_AMD64_DEB='@SHA256_AMD64_DEB@'
SHA256_ARM64_DEB='@SHA256_ARM64_DEB@'
SHA256_AMD64_RPM='@SHA256_AMD64_RPM@'
SHA256_ARM64_RPM='@SHA256_ARM64_RPM@'

say() {
	printf 'install.sh: %s\n' "$*" >&2
}

die() {
	say "$*"
	exit 1
}

usage() {
	cat <<-USAGE
		Installs the OpAMP Fleet Client $VERSION on this Linux host.

		Options:
		  --endpoint <URL>                   then run 'opamp-fleet service install --endpoint <URL>'
		  --fleet-files <dir>                passed on to it; needs --endpoint
		  --bootstrap-password-file <file>   passed on to it; needs --endpoint
		  --no-self-update                   passed on to it; needs --endpoint
		  -h, --help                         this text
	USAGE
}

# The written checksum of the package for <arch> <format>.
checksum_of() {
	case "$1.$2" in
	amd64.deb) printf '%s' "$SHA256_AMD64_DEB" ;;
	arm64.deb) printf '%s' "$SHA256_ARM64_DEB" ;;
	amd64.rpm) printf '%s' "$SHA256_AMD64_RPM" ;;
	arm64.rpm) printf '%s' "$SHA256_ARM64_RPM" ;;
	esac
}

# The SHA-256 of a file, in lower-case hex.
sha256_of() {
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$1" | cut -d ' ' -f 1
	else
		shasum -a 256 "$1" | cut -d ' ' -f 1
	fi
}

# Downloads <url> to <file>, over HTTPS alone.
fetch() {
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL --proto '=https' -o "$2" "$1"
	elif command -v wget >/dev/null 2>&1; then
		wget -q --https-only -O "$2" "$1"
	else
		die "neither curl nor wget is here to download $1"
	fi
}

main() {
	endpoint=''
	fleet_files=''
	password_file=''
	no_self_update=''
	while [ $# -gt 0 ]; do
		case "$1" in
		--endpoint | --fleet-files | --bootstrap-password-file)
			[ $# -ge 2 ] || die "$1 needs a value"
			case "$1" in
			--endpoint) endpoint=$2 ;;
			--fleet-files) fleet_files=$2 ;;
			--bootstrap-password-file) password_file=$2 ;;
			esac
			shift 2
			;;
		--no-self-update)
			no_self_update=yes
			shift
			;;
		-h | --help)
			usage
			exit 0
			;;
		*) die "unknown option: $1 (see --help)" ;;
		esac
	done
	# Refused before anything is downloaded (CLT-install-script-and-winget §5).
	if [ -z "$endpoint" ] && [ -n "$fleet_files$password_file$no_self_update" ]; then
		die "--fleet-files, --bootstrap-password-file and --no-self-update need --endpoint"
	fi

	[ "$(uname -s)" = Linux ] ||
		die "this script installs on Linux; take supervisor_${VERSION}_<os>_<arch>.tar.gz of $BASE_URL instead"
	machine=$(uname -m)
	case "$machine" in
	x86_64 | amd64) arch=amd64 ;;
	aarch64 | arm64) arch=arm64 ;;
	*) die "no package for $machine; the release's archives are supervisor_${VERSION}_<os>_<arch>.tar.gz of $BASE_URL" ;;
	esac
	[ "$(id -u)" = 0 ] || die "run it as root: curl ... | sudo sh"

	if command -v dpkg >/dev/null 2>&1; then
		format=deb
	elif command -v rpm >/dev/null 2>&1; then
		format=rpm
	else
		die "neither dpkg nor rpm is here; take supervisor_${VERSION}_linux_${arch}.tar.gz of $BASE_URL"
	fi

	file="supervisor_${VERSION}_linux_${arch}.${format}"
	expected=$(checksum_of "$arch" "$format")
	dir=$(mktemp -d)
	trap 'rm -rf "$dir"' EXIT
	say "downloading $file"
	fetch "${OPAMP_FLEET_DOWNLOAD_BASE:-$BASE_URL}/$file" "$dir/$file"
	actual=$(sha256_of "$dir/$file")
	if [ "$actual" != "$expected" ]; then
		rm -f "$dir/$file"
		die "$file does not match its checksum (expected $expected, got $actual); nothing was installed"
	fi

	case "$format" in
	deb)
		if command -v apt-get >/dev/null 2>&1; then
			apt-get install -y "$dir/$file"
		else
			dpkg -i "$dir/$file"
		fi
		;;
	rpm) rpm -U --replacepkgs "$dir/$file" ;;
	esac

	if [ -n "$endpoint" ]; then
		set -- service install --endpoint "$endpoint"
		if [ -n "$fleet_files" ]; then
			set -- "$@" --fleet-files "$fleet_files"
		fi
		if [ -n "$password_file" ]; then
			set -- "$@" --bootstrap-password-file "$password_file"
		fi
		if [ -n "$no_self_update" ]; then
			set -- "$@" --no-self-update
		fi
		opamp-fleet "$@"
		say "configured; start it with: systemctl start opamp-fleet"
	fi
}

main "$@"
