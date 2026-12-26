#!/bin/sh
# Install the verified OwlSpace CLI into the current user's standalone location.
set -eu

fail() { printf 'error: %s\n' "$*" >&2; exit 1; }
usage() {
    printf '%s\n' 'Usage: install.sh [--version X.Y.Z] [--no-daemon] [--source auto|cdn|github]' \
        '                  [--base-url URL] [--auto-upgrade] [--no-modify-path] [--force]' \
        '  --force  Install a standalone copy alongside a package-manager install.'
}

version=''
source=${OWLSPACE_INSTALL_SOURCE:-auto}
base_url=''
no_daemon=false
auto_upgrade=false
modify_path=true
force=false
while [ "$#" -gt 0 ]; do
    case "$1" in
        --version|--source|--base-url)
            [ "$#" -gt 1 ] && [ -n "$2" ] || fail "$1 requires a value"
            case "$1" in
                --version) version=${2#v}; [ -n "$version" ] || fail 'invalid release version' ;;
                --source) source=$2 ;;
                --base-url) base_url=$2 ;;
            esac
            shift ;;
        --no-daemon) no_daemon=true ;;
        --auto-upgrade) auto_upgrade=true ;;
        --no-modify-path) modify_path=false ;;
        --force) force=true ;;
        -h|--help) usage; exit 0 ;;
        *) fail "unknown option: $1" ;;
    esac
    shift
done

version_re='(0|[1-9][0-9]*)[.](0|[1-9][0-9]*)[.](0|[1-9][0-9]*)(-rc[.][1-9][0-9]*)?'
case "$version" in
    *[!0-9.rc-]*) fail 'invalid release version' ;;
    '') ;;
    *) printf '%s\n' "$version" | LC_ALL=C grep -Eq "^$version_re\$" || fail 'invalid release version' ;;
esac
case "$source" in auto|cdn|github) ;; *) fail 'source must be auto, cdn, or github' ;; esac
case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) fail 'OwlSpace does not publish a CLI for this CPU architecture' ;;
esac
case "$(uname -s)" in
    Linux) target=$arch-unknown-linux-musl ;;
    Darwin) target=$arch-apple-darwin ;;
    *) fail 'Use install.sh on Linux or macOS and install.ps1 on Windows' ;;
esac

case "${HOME:-}" in /*) ;; *) fail 'HOME must be an absolute directory' ;; esac
home=$(CDPATH='' cd -P -- "$HOME" && pwd) || fail 'Cannot resolve HOME'
bin_dir=$home/.local/bin
executable=$bin_dir/owlspace

# Follow package-manager shims without requiring a GNU-only realpath command.
resolved_path() (
    path=$1
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        parent=$(CDPATH='' cd -P -- "$(dirname -- "$path")" && pwd) || exit 1
        path=$parent/$(basename -- "$path")
        if [ ! -L "$path" ]; then printf '%s\n' "$path"; exit 0; fi
        link=$(readlink "$path") || exit 1
        case "$link" in /*) path=$link ;; *) path=$parent/$link ;; esac
    done
    exit 1
)

current=$(command -v owlspace || :)
if [ -n "$current" ] && [ "$force" = false ]; then
    resolved=$(resolved_path "$current" 2>/dev/null || printf '%s' "$current")
    for path in "$current" "$resolved"; do
        case "$path" in
            */Cellar/*|*/Caskroom/*|*/homebrew/*|*/Homebrew/*|/nix/store/*|/usr/bin/*|/bin/*|*/.cargo/bin/*)
                fail "Package-managed OwlSpace found at $current. Use its package manager or pass --force to install a separate standalone copy." ;;
        esac
    done
fi

shell_quote() {
    printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

install_conflict() {
    printf 'error: Kept the existing path at %s. Run owlspace upgrade to replace the executable safely:\n' "$executable" >&2
    {
        shell_quote "$executable"
        printf ' upgrade'
        if [ -n "$base_url" ]; then
            printf ' --base-url '; shell_quote "$base_url"
        elif [ "$source" != auto ]; then
            printf ' --source %s' "$source"
        fi
        printf '\n'
        if [ -n "$version" ]; then
            printf 'To install an older release with --version, first drain and uninstall the existing standalone install.\n'
        fi
    } >&2
    exit 1
}

existing_not_executable() {
    fail "Existing OwlSpace binary at $executable is not executable. Restore its execute permissions or use a filesystem that allows execution, then rerun the installer."
}

check_destination() {
    [ ! -L "$home/.local" ] && [ ! -L "$bin_dir" ] || fail "Refusing a symlinked install directory: $bin_dir"
    [ ! -L "$executable" ] || install_conflict
    if [ -e "$executable" ] && [ ! -f "$executable" ]; then
        fail "Not a regular executable path: $executable"
    fi
}
check_destination

cdn=https://dl.owlspace.app/cli
github=https://github.com/owlfoundry/owlspace/releases

protocol=https
installed_source=''
if [ -n "$base_url" ]; then
    case "$base_url" in
        *\?*|*\#*|*@*) fail 'Invalid release mirror URL' ;;
        https://?*) ;;
        http://*)
            authority=${base_url#http://}; authority=${authority%%/*}
            case "$authority" in
                localhost|localhost:*|127.0.0.1|127.0.0.1:*|'[::1]'|'[::1]:'*) protocol=http ;;
                *) fail 'HTTP release mirrors must be loopback addresses' ;;
            esac ;;
        *) fail 'Release mirrors must use HTTPS or explicit loopback HTTP' ;;
    esac
    base=${base_url%/}
elif [ "$source" = cdn ]; then
    base=$cdn
    installed_source=cdn
else
    base=$github
    installed_source=github
fi

# Everything, including the candidate executable, stays private until activation.
work=$(mktemp -d) || fail 'Cannot create download directory'
stage=''
cleanup() {
    rm -rf -- "$work"
    if [ -n "$stage" ]; then rm -rf -- "$stage"; fi
}
trap cleanup 0
trap 'exit 1' HUP INT TERM

download() {
    file=$1 limit=$2 directory=$3
    set --
    if [ "$protocol" = http ]; then set -- --noproxy '*'; fi
    url=$base/$directory/$file
    for hop in 0 1 2 3 4 5; do
        transfer=0
        # curl resolves a relative Location, but never follows it; check every hop first.
        response=$(curl --disable --fail --silent --show-error --globoff --proto "=$protocol" \
            --connect-timeout 8 --max-time 300 --speed-time 60 --speed-limit 1 --max-filesize "$limit" \
            "$@" --output "$work/$file" --write-out '%{http_code} %{redirect_url}' "$url") || transfer=$?
        status=${response%% *}
        case "$transfer:$status" in
            0:200)
                [ "$(wc -c < "$work/$file")" -le "$limit" ] || fail "$file exceeds the size limit"
                return 0 ;;
            0:301|0:302|0:303|0:307|0:308)
                [ "$installed_source" = github ] || fail "Unexpected redirect for $file from $base"
                [ "$hop" -lt 5 ] || fail 'Too many GitHub Releases redirects'
                url=${response#* }
                case "$url" in
                    https://github.com/owlfoundry/owlspace/releases/download/*|\
                    https://objects.githubusercontent.com/*|https://release-assets.githubusercontent.com/*) ;;
                    *) fail "Untrusted GitHub Releases redirect for $file" ;;
                esac ;;
            5:000|6:000|7:000|18:*|28:*|52:000|55:*|56:*|22:404|22:502|22:503|22:504) return 2 ;;
            *) fail "Could not download $file from $base (HTTP $status, curl $transfer)" ;;
        esac
    done
}

read_checksum() {
    # Derive the version from the release's canonical filename. No JSON parser
    # or language runtime is required on the installation host.
    LC_ALL=C awk -v suffix="-$target.tar.gz" -v version="$version" -v pattern="^$version_re\$" '
        {
            name = $2
            sub(/^\*/, "", name)
            if (index(name, "owlspace-") != 1 || substr(name, length(name) - length(suffix) + 1) != suffix) next
            candidate = substr(name, 10, length(name) - 9 - length(suffix))
            if (candidate !~ pattern || (version != "" && candidate != version)) next
            if (++count != 1 || NF != 2 || length($1) != 64 || $1 !~ /^[0-9a-fA-F]+$/) exit 1
            result = tolower($1) " " candidate " " name
        }
        END { if (count == 0) exit 2; if (count != 1) exit 1; print result }
    ' "$work/SHA256SUMS"
}

fetch_assets() {
    if [ "$installed_source" = github ]; then
        latest=latest/download
        tagged=download/v
    else
        latest=latest
        tagged=v
    fi
    sums_dir=$latest
    if [ -n "$version" ]; then sums_dir=$tagged$version; fi
    download SHA256SUMS 131072 "$sums_dir" || return $?
    record=$(read_checksum) || return $?
    IFS=' ' read -r expected resolved_version archive <<EOF
$record
EOF
    download "$archive" 134217728 "$tagged$resolved_version" || return $?
}

result=0
fetch_assets || result=$?
case "$result" in
    0) ;;
    2) fail "Release unavailable for $target at $base" ;;
    *) fail 'Invalid or ambiguous SHA256SUMS entry' ;;
esac

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        digest=$(sha256sum < "$1") || return 1
    elif command -v shasum >/dev/null 2>&1; then
        digest=$(shasum -a 256 < "$1") || return 1
    else
        fail 'sha256sum or shasum is required'
    fi
    printf '%s\n' "${digest%% *}"
}
actual=$(sha256_file "$work/$archive") || fail "Cannot hash $archive"
[ "$actual" = "$expected" ] || fail "SHA-256 mismatch for $archive; the existing installation was kept"

mkdir -p -- "$bin_dir"
stage=$(mktemp -d "$bin_dir/.owlspace-install.XXXXXX")
member=${archive%.tar.gz}/owlspace
# Extract only the named member to stdout, so archive paths cannot write files.
tar -tzf "$work/$archive" > "$work/entries" || fail 'Cannot list the release archive'
[ "$(grep -Fxc -- "$member" "$work/entries" || :)" = 1 ] || fail 'Expected one CLI executable in the release archive'
tar -xOzf "$work/$archive" "$member" > "$stage/owlspace" || fail 'Cannot extract the CLI executable'
check_destination
verified=$stage/owlspace
if [ -f "$executable" ]; then
    existing=$(sha256_file "$executable") || install_conflict
    candidate=$(sha256_file "$verified") || fail 'Cannot hash the verified CLI executable'
    [ "$existing" = "$candidate" ] || install_conflict
    if [ ! -x "$executable" ]; then chmod 0755 "$executable" || existing_not_executable; fi
    [ -x "$executable" ] || existing_not_executable
    verified=$executable
else
    chmod 0755 "$verified"
fi
actual_version=$("$verified" --version) || fail 'The verified CLI executable cannot run'
[ "$actual_version" = "owlspace $resolved_version" ] || fail 'The CLI executable did not report the requested version'
supports_policy=false
if "$verified" upgrade --help | grep -q -- '--configure'; then
    supports_policy=true
elif [ "$auto_upgrade" = true ] || [ -n "$base_url" ] || [ "$installed_source" = cdn ]; then
    fail 'This release cannot persist the requested update policy. Choose a release that supports upgrade --configure.'
elif [ "$no_daemon" = false ]; then
    fail 'This release defaults to automatic upgrades. Choose a newer release or pass --no-daemon for a CLI-only install.'
fi
if [ "$verified" = "$executable" ]; then
    printf 'Verified existing %s at %s\n' "$actual_version" "$executable"
else
    # Link into the same directory atomically, and never overwrite a new occupant.
    if ! ln -- "$stage/owlspace" "$bin_dir/"; then
        check_destination
        [ ! -e "$executable" ] || install_conflict
        fail "Cannot install at $executable"
    fi
    rm -- "$stage/owlspace"
    printf 'Installed %s at %s\n' "$actual_version" "$executable"
fi

if [ "$supports_policy" = true ]; then
    set -- upgrade --apply-install-defaults
    if [ -n "$installed_source" ]; then set -- "$@" --source "$installed_source"; fi
    if [ -n "$base_url" ]; then set -- "$@" --base-url "$base_url"; fi
    if [ "$auto_upgrade" = true ]; then set -- "$@" --auto-upgrade; fi
    "$executable" "$@" >/dev/null ||
        fail 'The binary is ready, but its update policy was not recorded. Run the installer again to retry.'
else
    "$executable" upgrade --record-installed-source github >/dev/null ||
        fail 'The binary is ready, but its release source was not recorded. Run the installer again to retry.'
fi

safe_profile_dir() (
    dir=$1
    while :; do
        case "$dir" in /|//) return 0 ;; /*) ;; *) return 1 ;; esac
        [ ! -L "$dir" ] || return 1
        if [ -e "$dir" ]; then
            [ -d "$dir" ] && [ -x "$dir" ] || return 1
        fi
        dir=$(dirname -- "$dir") || return 1
    done
)

profile_has_path() {
    if grep -Fxq -- "$path_line" "$1"; then return 0; fi
    if [ "${login_shell##*/}" = fish ]; then return 1; fi
    # Only recognize a standalone export in common forms. The appended fragment
    # handles all other forms by checking the actual PATH when the shell starts.
    path_ref='\$(PATH|\{PATH\})'
    bin_ref='\$(HOME|\{HOME\})/\.local/bin'
    entries="($bin_ref(:$path_ref)?|$path_ref:$bin_ref)"
    grep -Eq -- "^[[:blank:]]*export[[:blank:]]+PATH=\"$entries\"([[:blank:]]+#.*)?[[:blank:]]*$" "$1"
}

append_profile() (
    profile=$1
    parent=$(dirname -- "$profile") || return 0
    if ! safe_profile_dir "$parent"; then
        printf 'Skipped unsafe shell profile directory %s. Configure PATH manually.\n' "$parent" >&2
        return
    fi
    # Preserve managed symlinks and avoid writing to special files.
    if [ -L "$profile" ] || { [ -e "$profile" ] && [ ! -f "$profile" ]; }; then
        printf 'Skipped non-regular shell profile %s.\n' "$profile" >&2
        return
    fi
    marker='# Added by OwlSpace installer'
    if [ -f "$profile" ]; then
        if [ ! -r "$profile" ]; then
            printf 'Cannot read shell profile %s.\n' "$profile" >&2
            return
        fi
        if profile_has_path "$profile"; then return; fi
    elif [ "${2:-}" = create-parent ] && ! mkdir -p -- "$parent"; then
        printf 'Could not create shell profile directory %s. Configure PATH manually.\n' "$parent" >&2
        return
    fi
    if printf '\n%s\n%s\n' "$marker" "$path_line" >> "$profile"; then
        printf 'Added ~/.local/bin to %s.\n' "$profile"
    else
        printf 'Could not update shell profile %s.\n' "$profile" >&2
    fi
)

configure_path() {
    path_line='case ":${PATH-}:" in *":$HOME/.local/bin:"*) ;; *) export PATH="${PATH:+$PATH:}$HOME/.local/bin" ;; esac'
    hint='export PATH="${PATH:+$PATH:}$HOME/.local/bin"'
    case "${login_shell##*/}" in
        bash)
            login=$home/.profile
            for profile in "$home/.bash_profile" "$home/.bash_login"; do
                if [ -f "$profile" ] || [ -L "$profile" ]; then login=$profile; break; fi
            done
            append_profile "$home/.bashrc"
            append_profile "$login"
            ;;
        zsh)
            zsh_dir=${ZDOTDIR:-$home}
            if [ -f "$zsh_dir/.zshrc" ] || [ -L "$zsh_dir/.zshrc" ]; then
                append_profile "$zsh_dir/.zshrc"
            else
                append_profile "$zsh_dir/.zshenv"
            fi
            ;;
        fish)
            path_line='fish_add_path --path --append "$HOME/.local/bin"'
            hint=$path_line
            fish_dir=${XDG_CONFIG_HOME:-$home/.config}/fish
            append_profile "$fish_dir/config.fish" create-parent
            ;;
        sh|dash|'') append_profile "$home/.profile" ;;
        *) printf 'Add %s to PATH in your shell configuration.\n' "$bin_dir" >&2; return ;;
    esac
    printf 'To use owlspace in this terminal, run: %s\n' "$hint"
}

path_has_separator=false
# The profile fragment expands HOME, which may differ from the resolved install path.
case "$bin_dir$HOME" in *:*) path_has_separator=true ;; esac
if [ "$path_has_separator" = true ]; then
    printf "PATH was not modified because the install path contains the PATH separator ':'. Run: %s\n" \
        "$(shell_quote "$executable")" >&2
elif [ "$modify_path" = true ]; then
    case ":${PATH-}:" in
        *":$bin_dir:"*|*":$HOME/.local/bin:"*) ;;
        *) login_shell=${SHELL:-}; configure_path ;;
    esac
fi

hash -r
current=$(command -v owlspace || :)
if [ -z "$current" ]; then
    printf 'PATH resolves owlspace to nothing.' >&2
    if [ "$path_has_separator" = false ]; then
        printf ' Add %s to PATH or use %s.' "$bin_dir" "$executable" >&2
    fi
    printf '\n' >&2
elif [ "$(resolved_path "$current" 2>/dev/null || printf '%s' "$current")" != "$executable" ]; then
    printf 'PATH resolves owlspace to %s, shadowing %s.' "$current" "$executable" >&2
    if [ "$path_has_separator" = false ]; then
        printf ' Put %s first on PATH or use the installed path.' "$bin_dir" >&2
    fi
    printf '\n' >&2
else
    printf 'PATH resolves owlspace to %s.\n' "$current"
fi

if [ "$no_daemon" = true ]; then
    printf '%s\n' 'User daemon registration skipped (--no-daemon).'
elif "$executable" daemon install; then
    printf '%s\n' 'User daemon registered and started.'
else
    printf 'The installed binary is ready; the user daemon did not start.\n' >&2
    printf 'Retry: "%s" daemon install\nForeground: "%s" daemon\n' "$executable" "$executable" >&2
fi
