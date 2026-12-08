#!/bin/sh
# Installs the OpAMP Fleet Client @VERSION@ on a Linux host from this release's .deb or .rpm
# (CLT-install-script-and-winget). The release run wrote the version and the SHA-256 of the four
# Linux packages into this copy; nothing is installed that does not match them.
#
#   curl -fsSL https://github.com/<repository>/releases/latest/download/install.sh | sudo sh
#   curl -fsSL .../install.sh | sudo sh -s -- --endpoint wss://<server>:4320/v1/opamp \
#       --fleet-files /root/fleet [--bootstrap-password-file <file>] [--no-self-update] \
#       [--proxy http://<host>:<port> [--no-proxy <list>] \
#        [--proxy-username <name> --proxy-password-file <file>]]
#
# Without --endpoint it installs the package and leaves the service registered and stopped, as
# the package does. With --endpoint it then runs `opamp-fleet service install` with the options
# given, which writes the configuration and enrols the host. It starts no service.
#
# --proxy fetches the package through that HTTP proxy, by CONNECT, and is passed on with its
# companions (CLT-proxy-tunnel-in-fleet-transport §10). A credential goes to a proxy on a loopback
# IP literal alone, read from the password file, never from a command line; it takes curl, since
# wget takes the password on its command line. Without --proxy the fetch is as it always was.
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
		  --proxy <URL>                      fetch through this HTTP proxy, http://<host>:<port>,
		                                     and pass it on with --endpoint
		  --no-proxy <list>                  passed on to it; needs --proxy; this script's own
		                                     fetch ignores it
		  --proxy-username <name>            Basic to a proxy on a loopback IP literal, for the
		  --proxy-password-file <file>       fetch and passed on; together, and need --proxy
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

# Whether <text> is an IPv4 literal of four decimal octets, each 0 to 255 without a leading zero:
# the one form of an address the Client takes, so 127.1 and 2130706433 are none.
ipv4_literal() {
	case "$1" in
	'' | *[!0-9.]* | .* | *. | *..*) return 1 ;;
	esac
	old_ifs=$IFS
	IFS=.
	# shellcheck disable=SC2086 # split at the dots, on digits alone
	set -- $1
	IFS=$old_ifs
	[ $# -eq 4 ] || return 1
	for octet; do
		case "$octet" in
		0) ;;
		0* | ????*) return 1 ;;
		esac
		[ "$octet" -le 255 ] || return 1
	done
	return 0
}

# Whether <url> is a proxy URL the Client takes: exactly http://<host>:<port> and an optional /,
# the host an IPv4 literal, an IPv6 literal in brackets, or a name of letters, digits, '-' and '.',
# and the port 1 to 65535. User information, a path, a query and a fragment are refused. Sets
# proxy_host to the host as written, brackets included.
proxy_url() {
	rest=${1#http://}
	[ "$rest" != "$1" ] || return 1
	rest=${rest%/}
	case "$rest" in
	'['*)
		inner=${rest#?}
		address=${inner%%]*}
		after=${inner#"$address"}
		case "$after" in
		']:'*) port=${after#??} ;;
		*) return 1 ;;
		esac
		case "$address" in
		'' | *[!0-9A-Fa-f:.]*) return 1 ;;
		*:*:*) ;;
		*) return 1 ;;
		esac
		proxy_host="[$address]"
		;;
	*)
		case "$rest" in
		*[!A-Za-z0-9.:-]*) return 1 ;;
		esac
		proxy_host=${rest%:*}
		port=${rest##*:}
		[ "$proxy_host" != "$rest" ] || return 1
		case "$proxy_host" in
		'' | *:* | .* | *. | *..* | -* | *-) return 1 ;;
		*[!0-9.]*) ;;
		*) ipv4_literal "$proxy_host" || return 1 ;;
		esac
		;;
	esac
	case "$port" in
	'' | 0* | *[!0-9]* | ??????*) return 1 ;;
	esac
	[ "$port" -le 65535 ]
}

# Whether the proxy URL <url>, which proxy_url took, names a loopback IP literal: 127.0.0.0/8 or
# [::1], the one kind of proxy a credential is sent to (CLT-proxy-tunnel-in-fleet-transport §7).
on_loopback() {
	proxy_url "$1" || return 1
	case "$proxy_host" in
	'[::1]') return 0 ;;
	127.*) ipv4_literal "$proxy_host" ;;
	*) return 1 ;;
	esac
}

# <text> for a double-quoted value of a curl configuration, with each \ and " escaped. Built in
# the shell alone, so no process is started with the text on its command line.
config_quoted() {
	rest=$1
	quoted=''
	while [ -n "$rest" ]; do
		next=${rest%"${rest#?}"}
		rest=${rest#?}
		case "$next" in
		\\ | '"') quoted="$quoted\\$next" ;;
		*) quoted="$quoted$next" ;;
		esac
	done
	printf '%s' "$quoted"
}

# Downloads <url> to <file>, over HTTPS alone, and through the proxy where one is given. The
# Basic credential reaches curl as its configuration on stdin, never as an argument.
fetch() {
	if command -v curl >/dev/null 2>&1; then
		if [ -n "$proxy_password" ]; then
			printf 'proxy-user = "%s:%s"\n' "$(config_quoted "$proxy_username")" \
				"$(config_quoted "$proxy_password")" |
				curl -fsSL --proto '=https' --proxy "$proxy" --noproxy '' -K - -o "$2" "$1"
		elif [ -n "$proxy" ]; then
			curl -fsSL --proto '=https' --proxy "$proxy" --noproxy '' -o "$2" "$1"
		else
			curl -fsSL --proto '=https' -o "$2" "$1"
		fi
	elif command -v wget >/dev/null 2>&1; then
		if [ -n "$proxy" ]; then
			wget -q --https-only -e use_proxy=on -e "https_proxy=$proxy" -e no_proxy= \
				-O "$2" "$1"
		else
			wget -q --https-only -O "$2" "$1"
		fi
	else
		die "neither curl nor wget is here to download $1"
	fi
}

main() {
	endpoint=''
	fleet_files=''
	password_file=''
	no_self_update=''
	proxy=''
	no_proxy=''
	proxy_username=''
	proxy_password_file=''
	proxy_password=''
	while [ $# -gt 0 ]; do
		case "$1" in
		--endpoint | --fleet-files | --bootstrap-password-file | --proxy | --no-proxy | \
			--proxy-username | --proxy-password-file)
			[ $# -ge 2 ] || die "$1 needs a value"
			case "$1" in
			--endpoint) endpoint=$2 ;;
			--fleet-files) fleet_files=$2 ;;
			--bootstrap-password-file) password_file=$2 ;;
			--proxy) proxy=$2 ;;
			--no-proxy) no_proxy=$2 ;;
			--proxy-username) proxy_username=$2 ;;
			--proxy-password-file) proxy_password_file=$2 ;;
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
	# The proxy serves the fetch with or without --endpoint, and is refused before anything is
	# downloaded where it cannot (CLT-proxy-tunnel-in-fleet-transport §10).
	if [ -z "$proxy" ] && [ -n "$no_proxy$proxy_username$proxy_password_file" ]; then
		die "--no-proxy, --proxy-username and --proxy-password-file need --proxy"
	fi
	if [ -n "$proxy_username$proxy_password_file" ]; then
		if [ -z "$proxy_username" ] || [ -z "$proxy_password_file" ]; then
			die "--proxy-username and --proxy-password-file go together"
		fi
		on_loopback "$proxy" ||
			die "a proxy credential is sent only to a proxy on a loopback IP literal (127.0.0.0/8 or [::1]), as the Client sends one; reach $proxy through a relay on this host, such as Cntlm or Px"
		command -v curl >/dev/null 2>&1 ||
			die "--proxy-username needs curl: wget takes the proxy password on its command line"
		if ! [ -f "$proxy_password_file" ] || ! [ -r "$proxy_password_file" ]; then
			die "--proxy-password-file names no file to read: $proxy_password_file"
		fi
		proxy_password=''
		IFS= read -r proxy_password <"$proxy_password_file" || true
		proxy_password=${proxy_password%"$(printf '\r')"}
		# A byte order mark an editor wrote is no part of the password, as the Client reads it.
		proxy_password=${proxy_password#"$(printf '\357\273\277')"}
		[ -n "$proxy_password" ] ||
			die "--proxy-password-file $proxy_password_file: its first line is empty"
	fi
	# After the credential's own rule, which a URL of another form fails too, naming the loopback.
	if [ -n "$proxy" ] && ! proxy_url "$proxy"; then
		die "--proxy takes http://<host>:<port>, the host a name, an IPv4 address or a bracketed IPv6 address, not $proxy"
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
		if [ -n "$proxy" ]; then
			set -- "$@" --proxy "$proxy"
		fi
		if [ -n "$no_proxy" ]; then
			set -- "$@" --no-proxy "$no_proxy"
		fi
		if [ -n "$proxy_username" ]; then
			set -- "$@" --proxy-username "$proxy_username" \
				--proxy-password-file "$proxy_password_file"
		fi
		opamp-fleet "$@"
		say "configured; start it with: systemctl start opamp-fleet"
	fi
}

main "$@"
