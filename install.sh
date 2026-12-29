#!/bin/sh
# Installs the newest MyGS on Linux, or updates it:
#   curl -fsSL https://install.mygamestation.app | sh
# With "sh -s -- --yes" in place of "sh" it asks nothing. It says what it will do first, and checks every download.
set -eu

links=https://get.mygamestation.app/info
# The package repository, and the SHA-256 of the key that signs it. Without one there is no repository yet.
repo=https://repo.mygamestation.app
key=a59175d9a833a1b5034ea21c1254b24884c5829b7942302efffba51ee9a23933
work=
# "installed", or "updated" once a MyGS is found here.
done=installed

say() { printf '%s\n' "$*"; }
fail() {
	printf 'MyGS was not %s. %s\n' "$done" "$*" >&2
	exit 1
}
fetch() {
	if command -v curl >/dev/null; then curl -fsSL --proto '=https' --retry 3 "$1"; else wget -qO- --https-only "$1"; fi
}
download() {
	if command -v curl >/dev/null && [ -t 2 ]; then
		curl -fL --proto '=https' --retry 3 --progress-bar "$1"
	else
		fetch "$1"
	fi
}
# The answers come from the terminal: the script itself may be on standard input.
terminal() { (: </dev/tty) 2>/dev/null; }
as_root() {
	if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi
}
ask_root() { if terminal; then as_root "$@" </dev/tty; else as_root "$@"; fi; }
# True when version $1 is $2 or newer.
at_least() { [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -n 1)" = "$2" ]; }

# Which file fits: a package where there is one for the system, else the tar for this user alone.
choose() {
	ID='' ID_LIKE='' VERSION_ID='' PRETTY_NAME=Linux
	[ ! -r /etc/os-release ] || . /etc/os-release
	system=linux
	# These systems do not take packages the usual way.
	if [ -e /run/ostree-booted ] || [ "$ID" = steamos ]; then return; fi
	case " $ID $ID_LIKE " in
		*' arch '*) ! command -v pacman >/dev/null || system=arch ;;
		*' fedora '*) ! command -v dnf >/dev/null || system=fedora ;;
		*' ubuntu '* | *' debian '*) ! command -v apt-get >/dev/null || system=ubuntu ;;
	esac
}

# The version that is installed the way this script installs, or nothing.
current() {
	case $system in
		arch) pacman -Q mygs 2>/dev/null | sed 's/^mygs //; s/-[^-]*$//' ;;
		fedora) ! rpm -q mygs >/dev/null 2>&1 || rpm -q --qf '%{VERSION}' mygs ;;
		ubuntu) dpkg-query -W -f='${db:Status-Status} ${Version}' mygs 2>/dev/null | sed -n 's/^installed //p' | sed 's/-[^-]*$//' ;;
		linux) sed -n '1s/-.*//p' "$HOME/.local/opt/mygs-desktop/BUILD_ID" 2>/dev/null ;;
	esac || :
}

multilib() { pacman-conf --repo multilib >/dev/null 2>&1; }

# The 32-bit driver of each graphics card, so pacman does not have to guess one.
drivers() {
	for vendor in /sys/bus/pci/devices/*/class; do
		case $(cat "$vendor" 2>/dev/null) in 0x03*) cat "${vendor%class}vendor" ;; esac
	done | sort -u | while read -r vendor; do
		case $vendor in
			0x10de) ! pacman -Qq nvidia-utils >/dev/null 2>&1 || echo lib32-nvidia-utils ;;
			0x1002) echo lib32-vulkan-radeon ;;
			0x8086) echo lib32-vulkan-intel ;;
		esac
	done
	echo lib32-mesa
}

# Whether this system could get MyGS with its own updates, but does not yet.
no_repository() {
	[ -n "$key" ] || return 1
	case $system in
		arch) ! pacman-conf --repo mygs >/dev/null 2>&1 ;;
		fedora) [ ! -e /etc/yum.repos.d/mygs.repo ] ;;
		ubuntu) [ ! -e /etc/apt/sources.list.d/mygs.sources ] ;;
		linux) return 1 ;;
	esac
}
put() { as_root mkdir -p "${1%/*}" && as_root tee "$1" >/dev/null && as_root chmod 644 "$1"; }
add_repository() {
	fetch "$repo/mygs.asc" >"$work/mygs.asc" && printf '%s  %s\n' "$key" "$work/mygs.asc" | sha256sum -c --quiet >/dev/null 2>&1 || return 1
	case $system in
		arch)
			signer=$(gpg --homedir "$work" --show-keys --with-colons "$work/mygs.asc" 2>/dev/null | awk -F: '/^fpr/ { print $10; exit }')
			[ -n "$signer" ] && as_root pacman-key --add "$work/mygs.asc" >/dev/null 2>&1 &&
				as_root pacman-key --lsign-key "$signer" >/dev/null 2>&1 || return 1
			printf '\n[mygs]\nSigLevel = Required\nServer = %s/arch/$arch\n' "$repo" | as_root tee -a /etc/pacman.conf >/dev/null
			;;
		fedora)
			put /etc/pki/rpm-gpg/RPM-GPG-KEY-mygs <"$work/mygs.asc" && put /etc/yum.repos.d/mygs.repo <<-END
				[mygs]
				name=MyGS
				baseurl=$repo/fedora/x86_64
				enabled=1
				gpgcheck=1
				repo_gpgcheck=1
				gpgkey=file:///etc/pki/rpm-gpg/RPM-GPG-KEY-mygs
				metadata_expire=6h
			END
			;;
		ubuntu)
			put /etc/apt/keyrings/mygs.asc <"$work/mygs.asc" && put /etc/apt/sources.list.d/mygs.sources <<-END
				Types: deb
				URIs: $repo/ubuntu
				Suites: ./
				Architectures: amd64
				Signed-By: /etc/apt/keyrings/mygs.asc
			END
			;;
	esac
}
repository() {
	if add_repository; then
		say 'New versions of MyGS now come with the updates of your system.'
	else
		say 'The MyGS repository was not added. MyGS itself is fine and still updates from the app.'
	fi
}
workplace() {
	work=$(mktemp -d "${TMPDIR:-/var/tmp}/mygs-install.XXXXXXXX")
	trap 'rm -rf "$work"' EXIT
	trap 'exit 1' HUP INT TERM
	# apt reads the package as its own user.
	chmod 755 "$work"
}

firewall() {
	if command -v firewall-cmd >/dev/null && systemctl -q is-active firewalld 2>/dev/null; then
		echo firewalld
	elif command -v ufw >/dev/null && systemctl -q is-active ufw 2>/dev/null; then
		echo ufw
	fi
}

plan() {
	if [ -n "$old" ]; then
		say "MyGS $old is installed. This updates it to $version on $PRETTY_NAME. It will:"
	else
		say "This installs MyGS $version on $PRETTY_NAME. It will:"
	fi
	say "  - download $file from GitHub and check it"
	case $system in
		arch)
			multilib || say '  - turn on the [multilib] repository in /etc/pacman.conf (32-bit libraries for games)'
			if [ -n "$old" ]; then
				say '  - install the package with pacman; the rest of the system stays as it is'
			else
				say '  - update your whole system, as Arch asks for before new packages come in, then install MyGS with pacman'
			fi
			;;
		fedora) say '  - install it with dnf, with the libraries it needs' ;;
		ubuntu) say '  - turn on 32-bit packages, and install it with apt, with the libraries it needs' ;;
		linux) say "  - install it for your user only, in ~/.local/opt/mygs-desktop" ;;
	esac
	! no_repository || say '  - add the MyGS repository, so MyGS updates together with your system'
	[ "$system" = linux ] || [ -z "$wall" ] || say '  - let your other devices reach MyGS through the firewall (UDP 48189 and 48190)'
	[ "$system" = linux ] || [ "$(id -u)" = 0 ] || say 'It asks for your password for the system changes.'
}

agreed() {
	[ -z "$yes" ] || return 0
	terminal || fail 'There is no terminal to ask on. To go on without questions, use: curl -fsSL https://install.mygamestation.app | sh -s -- --yes'
	printf 'Go on? [Y/n] ' >/dev/tty
	read -r answer </dev/tty || answer=n
	case $answer in '' | [Yy] | [Yy][Ee][Ss]) ;; *) fail 'You chose not to go on.' ;; esac
}

install_arch() {
	if ! multilib; then
		as_root cp -n /etc/pacman.conf /etc/pacman.conf.before-mygs
		if grep -q '^#\[multilib\]' /etc/pacman.conf; then
			as_root sed -i '/^#\[multilib\]/,/^#Include/ s/^#//' /etc/pacman.conf
		else
			printf '\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n' | as_root tee -a /etc/pacman.conf >/dev/null
		fi
		multilib || fail 'Turn on [multilib] in /etc/pacman.conf yourself, then run this again.'
	fi
	# Arch wants the whole system on one level before something new comes in. A newer MyGS alone brings nothing new.
	# shellcheck disable=SC2046 # one word per driver
	[ -n "$old" ] || ask_root pacman -Syu --needed ${yes:+--noconfirm} $(drivers)
	ask_root pacman -U ${yes:+--noconfirm} "$work/$file" ||
		fail 'If pacman could not get a package, update your system with "sudo pacman -Syu" and run this again.'
}
install_fedora() { ask_root dnf install ${yes:+-y} "$work/$file"; }
install_ubuntu() {
	as_root dpkg --add-architecture i386
	as_root apt-get update
	ask_root apt-get install ${yes:+-y} "$work/$file"
}
install_linux() {
	command -v zstd >/dev/null || fail 'Install zstd first, then run this again.'
	mkdir "$work/tree"
	tar --zstd -xf "$work/$file" -C "$work/tree" || fail "The download could not be unpacked. Update zstd, then run this again."
	"$work/tree/mygs-$version/install.sh" || fail 'Do what the message above says, then run this again.'
}
open_firewall() {
	case $wall in
		firewalld) as_root firewall-cmd --quiet --reload && as_root firewall-cmd --quiet --permanent --add-service=mygs && as_root firewall-cmd --quiet --reload ;;
		ufw) as_root ufw allow 48189:48190/udp comment MyGS >/dev/null ;;
	esac || say 'The firewall was not changed. Allow UDP 48189 and 48190 yourself to reach MyGS from other devices.'
}

main() {
	yes=
	case ${1:-} in
		'') ;;
		--yes) yes=1 ;;
		*) fail 'The only option is --yes.' ;;
	esac
	[ "$(uname -s)" = Linux ] || fail 'This installer is for Linux.'
	[ "$(uname -m)" = x86_64 ] || fail 'MyGS needs a 64-bit Intel or AMD processor.'
	grep -qw avx2 /proc/cpuinfo || fail 'MyGS needs a processor with AVX2.'
	command -v curl >/dev/null || command -v wget >/dev/null || fail 'Install curl first.'
	glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | cut -d' ' -f2)
	[ -n "$glibc" ] && at_least "$glibc" 2.43 || fail "It needs glibc 2.43 or newer, as in Fedora 44, Ubuntu 26.04 or a current Arch. This system has ${glibc:-another library}. The Flatpak works on older systems: https://github.com/my-game-station/mygs/blob/main/docs/install/flatpak.md"
	choose
	[ "$system" = linux ] || [ "$(id -u)" = 0 ] || command -v sudo >/dev/null || system=linux
	# Whoever has MyGS from the tar gets the newer tar, not a second MyGS beside it.
	if [ -z "$(current)" ] && [ -d "$HOME/.local/opt/mygs-desktop" ]; then system=linux; fi
	[ "$system" != linux ] || [ "$(id -u)" != 0 ] || fail 'Run this as your own user, not as root.'
	reply=$(fetch "$links/$system") || fail 'The newest version could not be looked up. Try again later.'
	read -r version url sum <<-END
		$reply
	END
	file=${url##*/}
	case $url in https://github.com/my-game-station/mygs/releases/download/v"$version"/"$file") ;; *) fail 'The download address is not one of ours.' ;; esac
	old=$(current)
	if [ -n "$old" ]; then
		if at_least "$old" "$version"; then
			say "MyGS $old is installed, and that is the newest version."
			if no_repository; then
				say 'This adds the MyGS repository, so MyGS updates together with your system.'
				agreed
				workplace
				repository
			fi
			exit 0
		fi
		done=updated
	fi
	wall=$(firewall)
	plan
	agreed

	workplace
	say "Downloading $file"
	download "$url" >"$work/$file" || fail 'The download did not finish. Try again.'
	printf '%s  %s\n' "$sum" "$work/$file" | sha256sum -c --quiet >/dev/null 2>&1 || fail 'The download is damaged. Try again.'
	"install_$system"
	[ "$system" = linux ] || [ -z "$wall" ] || open_firewall
	! no_repository || repository
	if [ -z "$old" ]; then
		say "MyGS $version is installed. Open MyGS from the menu."
	elif pgrep -x mygs >/dev/null 2>&1; then
		say "MyGS is updated to $version. Quit it from its tray icon and open it again to use the new version."
	else
		say "MyGS is updated to $version."
	fi
}

# Last, so a download cut short runs nothing.
main "$@"
